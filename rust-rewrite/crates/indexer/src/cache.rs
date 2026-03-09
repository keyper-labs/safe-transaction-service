use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use tokio::sync::RwLock;
use tracing::debug;

use crate::errors::IndexerError;

// ── SafeAddressCache ────────────────────────────────────────────────────────

/// Caches known Safe addresses from `history_safecontract`.
/// On first load: fetches ALL addresses.
/// On subsequent loads: only fetches new addresses since `last_checked`.
#[derive(Clone)]
pub struct SafeAddressCache {
    inner: Arc<RwLock<SafeAddressCacheInner>>,
}

struct SafeAddressCacheInner {
    addresses: HashSet<Vec<u8>>,
    last_checked: Option<DateTime<Utc>>,
}

impl SafeAddressCache {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(SafeAddressCacheInner {
                addresses: HashSet::new(),
                last_checked: None,
            })),
        }
    }

    /// Get a snapshot of known addresses, refreshing from DB if needed.
    /// On first call: `SELECT address FROM history_safecontract`
    /// On subsequent calls: `SELECT address FROM history_safecontract WHERE created >= $1`
    pub async fn get_addresses(
        &self,
        pool: &sqlx::PgPool,
    ) -> Result<HashSet<Vec<u8>>, IndexerError> {
        let needs_full_load = {
            let inner = self.inner.read().await;
            inner.last_checked.is_none()
        };

        let mut inner = self.inner.write().await;

        if needs_full_load {
            let all: Vec<Vec<u8>> =
                sqlx::query_scalar("SELECT address FROM history_safecontract")
                    .fetch_all(pool)
                    .await
                    .map_err(|e| {
                        IndexerError::Database(common::errors::AppError::Database(e))
                    })?;
            let count = all.len();
            inner.addresses = all.into_iter().collect();
            inner.last_checked = Some(Utc::now());
            debug!(
                count,
                "SafeAddressCache: full load from history_safecontract"
            );
        } else {
            let since = inner.last_checked.unwrap();
            let new_addrs: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT address FROM history_safecontract WHERE modified >= $1",
            )
            .bind(since)
            .fetch_all(pool)
            .await
            .map_err(|e| {
                IndexerError::Database(common::errors::AppError::Database(e))
            })?;
            if !new_addrs.is_empty() {
                debug!(
                    new = new_addrs.len(),
                    total = inner.addresses.len() + new_addrs.len(),
                    "SafeAddressCache: incremental refresh"
                );
                for addr in new_addrs {
                    inner.addresses.insert(addr);
                }
            }
            inner.last_checked = Some(Utc::now());
        }

        Ok(inner.addresses.clone())
    }

    /// Get hex-formatted addresses for RPC calls (used by Safe Events indexer).
    pub async fn get_hex_addresses(
        &self,
        pool: &sqlx::PgPool,
    ) -> Result<Vec<String>, IndexerError> {
        let addrs = self.get_addresses(pool).await?;
        Ok(addrs
            .iter()
            .map(|a| format!("0x{}", hex::encode(a)))
            .collect())
    }
}

impl Default for SafeAddressCache {
    fn default() -> Self {
        Self::new()
    }
}

// ── BlockTimestampCache ─────────────────────────────────────────────────────

/// Bounded cache for block timestamps. Immutable once set.
#[derive(Clone)]
pub struct BlockTimestampCache {
    inner: Arc<RwLock<HashMap<u64, DateTime<Utc>>>>,
    max_size: usize,
}

impl BlockTimestampCache {
    pub fn new(max_size: usize) -> Self {
        Self {
            inner: Arc::new(RwLock::new(HashMap::new())),
            max_size,
        }
    }

    pub async fn get(&self, block_num: u64) -> Option<DateTime<Utc>> {
        let inner = self.inner.read().await;
        inner.get(&block_num).copied()
    }

    pub async fn insert(&self, block_num: u64, ts: DateTime<Utc>) {
        let mut inner = self.inner.write().await;
        if inner.len() >= self.max_size {
            // Evict the oldest half (by block number).
            let mut keys: Vec<u64> = inner.keys().copied().collect();
            keys.sort_unstable();
            let to_remove = keys.len() / 2;
            for &k in &keys[..to_remove] {
                inner.remove(&k);
            }
            debug!(
                evicted = to_remove,
                remaining = inner.len(),
                "BlockTimestampCache: evicted oldest entries"
            );
        }
        inner.insert(block_num, ts);
    }
}

impl Default for BlockTimestampCache {
    fn default() -> Self {
        Self::new(10_000)
    }
}

// ── ProcessedLogCache ───────────────────────────────────────────────────────

/// Bounded set of processed (tx_hash, log_index) pairs.
/// Prevents re-processing the same Transfer event across cycles.
#[derive(Clone)]
pub struct ProcessedLogCache {
    inner: Arc<RwLock<HashSet<(Vec<u8>, i32)>>>,
    max_size: usize,
}

impl ProcessedLogCache {
    pub fn new(max_size: usize) -> Self {
        Self {
            inner: Arc::new(RwLock::new(HashSet::new())),
            max_size,
        }
    }

    pub async fn contains(&self, tx_hash: &[u8], log_index: i32) -> bool {
        let inner = self.inner.read().await;
        inner.contains(&(tx_hash.to_vec(), log_index))
    }

    pub async fn insert(&self, tx_hash: Vec<u8>, log_index: i32) {
        let mut inner = self.inner.write().await;
        if inner.len() >= self.max_size {
            // Simple approach: clear entire set when full.
            debug!(
                size = inner.len(),
                "ProcessedLogCache: clearing (reached max_size)"
            );
            inner.clear();
        }
        inner.insert((tx_hash, log_index));
    }
}

impl Default for ProcessedLogCache {
    fn default() -> Self {
        Self::new(40_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn safe_address_cache_starts_empty() {
        let cache = SafeAddressCache::new();
        let inner = cache.inner.read().await;
        assert!(inner.addresses.is_empty());
        assert!(inner.last_checked.is_none());
    }

    #[tokio::test]
    async fn block_timestamp_cache_get_returns_none_for_unknown() {
        let cache = BlockTimestampCache::new(100);
        assert!(cache.get(42).await.is_none());
    }

    #[tokio::test]
    async fn block_timestamp_cache_insert_and_get() {
        let cache = BlockTimestampCache::new(100);
        let ts = Utc::now();
        cache.insert(100, ts).await;
        let got = cache.get(100).await;
        assert_eq!(got, Some(ts));
    }

    #[tokio::test]
    async fn block_timestamp_cache_evicts_oldest_half_when_full() {
        let cache = BlockTimestampCache::new(4);
        let ts = Utc::now();
        // Fill to capacity
        for i in 0..4 {
            cache.insert(i, ts).await;
        }
        // This insert triggers eviction of oldest 2 entries (blocks 0, 1)
        cache.insert(10, ts).await;
        assert!(cache.get(0).await.is_none());
        assert!(cache.get(1).await.is_none());
        // Blocks 2, 3, 10 should still be present
        assert!(cache.get(2).await.is_some());
        assert!(cache.get(3).await.is_some());
        assert!(cache.get(10).await.is_some());
    }

    #[tokio::test]
    async fn processed_log_cache_contains_and_insert() {
        let cache = ProcessedLogCache::new(100);
        let tx_hash = vec![0xAA; 32];
        assert!(!cache.contains(&tx_hash, 0).await);
        cache.insert(tx_hash.clone(), 0).await;
        assert!(cache.contains(&tx_hash, 0).await);
        // Different log_index should not match
        assert!(!cache.contains(&tx_hash, 1).await);
    }

    #[tokio::test]
    async fn processed_log_cache_clears_when_full() {
        let cache = ProcessedLogCache::new(3);
        for i in 0..3 {
            cache.insert(vec![i as u8; 32], 0).await;
        }
        // This insert triggers a clear, then inserts the new entry
        cache.insert(vec![0xFF; 32], 0).await;
        // Old entries should be gone
        assert!(!cache.contains(&vec![0x00; 32], 0).await);
        assert!(!cache.contains(&vec![0x01; 32], 0).await);
        assert!(!cache.contains(&vec![0x02; 32], 0).await);
        // New entry should be present
        assert!(cache.contains(&vec![0xFF; 32], 0).await);
    }

    #[tokio::test]
    async fn safe_address_cache_default_is_empty() {
        let cache = SafeAddressCache::default();
        let inner = cache.inner.read().await;
        assert!(inner.addresses.is_empty());
    }

    #[tokio::test]
    async fn block_timestamp_cache_default_size() {
        let cache = BlockTimestampCache::default();
        assert_eq!(cache.max_size, 10_000);
    }

    #[tokio::test]
    async fn processed_log_cache_default_size() {
        let cache = ProcessedLogCache::default();
        assert_eq!(cache.max_size, 40_000);
    }
}
