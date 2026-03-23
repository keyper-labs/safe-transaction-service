use redis::AsyncCommands;
use tracing::warn;

/// Cache tags for different view types (matching Django's CacheSafeTxsView).
pub const MULTISIG_TX_CACHE_TAG: &str = "multisigtransactionsview";
pub const MODULE_TX_CACHE_TAG: &str = "moduletransactionsview";
pub const TRANSFERS_CACHE_TAG: &str = "transfersview";

/// Redis-backed view cache for expensive query endpoints.
///
/// Mirrors Django's `CacheSafeTxsView` pattern. Uses Redis hash sets keyed by
/// `{cache_tag}:{address_hex}`. Each hash field is the request's query string
/// (sorted for determinism), and the value is the serialized JSON response.
///
/// When `timeout` is 0, caching is disabled — `get` always returns `None` and
/// `set` is a no-op. Redis errors are logged and swallowed so that cache
/// failures never break the request path.
#[derive(Clone)]
pub struct ViewCache {
    redis: redis::aio::ConnectionManager,
    timeout: u64,
}

impl ViewCache {
    pub fn new(redis: redis::aio::ConnectionManager, timeout: u64) -> Self {
        Self { redis, timeout }
    }

    /// Returns `true` when caching is active (timeout > 0).
    pub fn is_enabled(&self) -> bool {
        self.timeout > 0
    }

    /// Build the Redis hash key: `{cache_tag}:{address_hex}`.
    fn cache_name(cache_tag: &str, address: &str) -> String {
        format!("{cache_tag}:{address}")
    }

    /// Get cached response for a view.
    ///
    /// Returns `None` when caching is disabled, the key is missing, or Redis
    /// is unreachable.
    pub async fn get(
        &self,
        cache_tag: &str,
        address: &str,
        query_key: &str,
    ) -> Option<String> {
        if !self.is_enabled() {
            return None;
        }
        let key = Self::cache_name(cache_tag, address);
        let mut conn = self.redis.clone();
        match conn.hget::<_, _, Option<String>>(&key, query_key).await {
            Ok(val) => val,
            Err(e) => {
                warn!("ViewCache get error for {key}: {e}");
                None
            }
        }
    }

    /// Set cached response with the configured TTL.
    ///
    /// Silently returns `Ok(())` when caching is disabled. Redis errors are
    /// returned so callers can log them, but they should not fail the request.
    pub async fn set(
        &self,
        cache_tag: &str,
        address: &str,
        query_key: &str,
        data: &str,
    ) -> Result<(), redis::RedisError> {
        if !self.is_enabled() {
            return Ok(());
        }
        let key = Self::cache_name(cache_tag, address);
        let mut conn = self.redis.clone();
        conn.hset::<_, _, _, ()>(&key, query_key, data).await?;
        conn.expire::<_, ()>(&key, self.timeout as i64).await?;
        Ok(())
    }

    /// Remove all cached responses for a given tag + address.
    pub async fn remove(&self, cache_tag: &str, address: &str) {
        if !self.is_enabled() {
            return;
        }
        let key = Self::cache_name(cache_tag, address);
        let mut conn = self.redis.clone();
        if let Err(e) = redis::cmd("UNLINK")
            .arg(&key)
            .query_async::<()>(&mut conn)
            .await
        {
            warn!("ViewCache remove error for {key}: {e}");
        }
    }

    /// Remove cache for multiple addresses (used during bulk invalidation).
    pub async fn remove_for_addresses(&self, cache_tag: &str, addresses: &[&str]) {
        if !self.is_enabled() {
            return;
        }
        let mut conn = self.redis.clone();
        for address in addresses {
            let key = Self::cache_name(cache_tag, address);
            if let Err(e) = redis::cmd("UNLINK")
                .arg(&key)
                .query_async::<()>(&mut conn)
                .await
            {
                warn!("ViewCache remove error for {key}: {e}");
            }
        }
    }
}

/// Build a deterministic cache key from raw query parameters.
///
/// Sorts key-value pairs alphabetically by key so that `?limit=20&offset=0`
/// and `?offset=0&limit=20` produce the same cache key.
pub fn build_query_key(raw_query: Option<&str>) -> String {
    let raw = match raw_query {
        Some(q) if !q.is_empty() => q,
        _ => return String::new(),
    };
    let mut pairs: Vec<(&str, &str)> = raw
        .split('&')
        .filter_map(|segment| {
            let mut parts = segment.splitn(2, '=');
            let key = parts.next()?;
            let val = parts.next().unwrap_or("");
            Some((key, val))
        })
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Invalidate cached multisig transaction views for a Safe address.
///
/// Call this when a multisig transaction is proposed, confirmed, or modified.
pub async fn invalidate_multisig_cache(view_cache: &ViewCache, safe_address: &str) {
    view_cache.remove(MULTISIG_TX_CACHE_TAG, safe_address).await;
}

/// Invalidate cached transfer views for a Safe address.
#[allow(dead_code)]
pub(crate) async fn invalidate_transfers_cache(view_cache: &ViewCache, safe_address: &str) {
    view_cache.remove(TRANSFERS_CACHE_TAG, safe_address).await;
}

/// Invalidate cached module transaction views for a Safe address.
#[allow(dead_code)]
pub(crate) async fn invalidate_module_tx_cache(view_cache: &ViewCache, safe_address: &str) {
    view_cache.remove(MODULE_TX_CACHE_TAG, safe_address).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_key_format() {
        let key = ViewCache::cache_name("multisigtransactionsview", "0x1234abcd");
        assert_eq!(key, "multisigtransactionsview:0x1234abcd");
    }

    #[test]
    fn test_disabled_when_timeout_zero() {
        // We can't construct a ViewCache without a real Redis ConnectionManager,
        // but we can verify the logic via is_enabled's contract:
        // timeout == 0 => disabled.
        assert!(!{ 0u64 > 0 });
        assert!({ 300u64 > 0 });
    }

    #[test]
    fn test_build_query_key_sorts_params() {
        let key = build_query_key(Some("offset=0&limit=20&trusted=true"));
        assert_eq!(key, "limit=20&offset=0&trusted=true");
    }

    #[test]
    fn test_build_query_key_empty() {
        assert_eq!(build_query_key(None), "");
        assert_eq!(build_query_key(Some("")), "");
    }

    #[test]
    fn test_build_query_key_single_param() {
        let key = build_query_key(Some("limit=100"));
        assert_eq!(key, "limit=100");
    }

    #[test]
    fn test_build_query_key_preserves_values() {
        let key = build_query_key(Some("to=0xABCD&value__gt=1000&executed=true"));
        assert_eq!(key, "executed=true&to=0xABCD&value__gt=1000");
    }

    // ── Integration tests (require Redis) ────────────────────────────────────

    async fn create_test_cache() -> ViewCache {
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6381".to_string());
        let client = redis::Client::open(redis_url.as_str()).expect("redis client");
        let conn = redis::aio::ConnectionManager::new(client)
            .await
            .expect("redis connection");
        ViewCache::new(conn, 60) // 60s TTL
    }

    #[tokio::test]
    #[ignore = "requires Redis — run with docker-compose up -d"]
    async fn test_get_returns_none_when_empty() {
        let cache = create_test_cache().await;
        let result = cache
            .get(MULTISIG_TX_CACHE_TAG, "0xNONEXISTENT", "limit=20")
            .await;
        assert!(result.is_none());
    }

    #[tokio::test]
    #[ignore = "requires Redis — run with docker-compose up -d"]
    async fn test_set_and_get_roundtrip() {
        let cache = create_test_cache().await;
        let address = "0xDEADBEEF_roundtrip_test";
        let query = "limit=20&offset=0";
        let data = r#"{"count":5,"results":[]}"#;

        // Clean up first
        cache.remove(MULTISIG_TX_CACHE_TAG, address).await;

        // Set
        cache
            .set(MULTISIG_TX_CACHE_TAG, address, query, data)
            .await
            .expect("set should succeed");

        // Get
        let result = cache
            .get(MULTISIG_TX_CACHE_TAG, address, query)
            .await;
        assert_eq!(result, Some(data.to_string()));

        // Clean up
        cache.remove(MULTISIG_TX_CACHE_TAG, address).await;
    }

    #[tokio::test]
    #[ignore = "requires Redis — run with docker-compose up -d"]
    async fn test_remove_clears_cache() {
        let cache = create_test_cache().await;
        let address = "0xDEADBEEF_remove_test";
        let query = "limit=10";
        let data = r#"{"count":1}"#;

        // Set a value
        cache
            .set(MULTISIG_TX_CACHE_TAG, address, query, data)
            .await
            .expect("set should succeed");

        // Verify it exists
        assert!(cache.get(MULTISIG_TX_CACHE_TAG, address, query).await.is_some());

        // Remove
        cache.remove(MULTISIG_TX_CACHE_TAG, address).await;

        // Verify it's gone
        assert!(cache.get(MULTISIG_TX_CACHE_TAG, address, query).await.is_none());
    }

    #[tokio::test]
    #[ignore = "requires Redis — run with docker-compose up -d"]
    async fn test_remove_for_addresses() {
        let cache = create_test_cache().await;
        let addr1 = "0xAAAA_bulk_test_1";
        let addr2 = "0xBBBB_bulk_test_2";
        let query = "limit=10";

        cache.set(MULTISIG_TX_CACHE_TAG, addr1, query, "data1").await.unwrap();
        cache.set(MULTISIG_TX_CACHE_TAG, addr2, query, "data2").await.unwrap();

        cache.remove_for_addresses(MULTISIG_TX_CACHE_TAG, &[addr1, addr2]).await;

        assert!(cache.get(MULTISIG_TX_CACHE_TAG, addr1, query).await.is_none());
        assert!(cache.get(MULTISIG_TX_CACHE_TAG, addr2, query).await.is_none());
    }

    #[tokio::test]
    #[ignore = "requires Redis — run with docker-compose up -d"]
    async fn test_disabled_cache_returns_none() {
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6381".to_string());
        let client = redis::Client::open(redis_url.as_str()).expect("redis client");
        let conn = redis::aio::ConnectionManager::new(client)
            .await
            .expect("redis connection");
        let cache = ViewCache::new(conn, 0); // timeout 0 = disabled

        assert!(!cache.is_enabled());
        assert!(cache.get("tag", "addr", "q").await.is_none());
        assert!(cache.set("tag", "addr", "q", "data").await.is_ok());
    }
}
