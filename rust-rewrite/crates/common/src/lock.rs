use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;

use redis::AsyncCommands;
use tokio::sync::Mutex;

/// Short TTL used for heartbeat-based lock renewal (seconds).
/// If the heartbeat stops (process crash), the lock auto-expires after this.
const HEARTBEAT_TTL_SECS: u64 = 30;

/// How often the heartbeat renews the lock (seconds). Must be < HEARTBEAT_TTL_SECS.
const HEARTBEAT_INTERVAL_SECS: u64 = 10;

// ── Global lock registry for graceful shutdown ──────────────────────────────

static LOCK_REGISTRY: OnceLock<LockRegistry> = OnceLock::new();

/// Initialize the global lock registry. Call once at worker startup.
pub fn init_lock_registry(client: redis::Client) {
    let _ = LOCK_REGISTRY.set(LockRegistry {
        client,
        held_keys: std::sync::Arc::new(Mutex::new(HashSet::new())),
    });
}

/// Get a reference to the global lock registry (if initialized).
pub fn lock_registry() -> Option<&'static LockRegistry> {
    LOCK_REGISTRY.get()
}

/// Tracks all currently-held lock keys so they can be released on shutdown.
pub struct LockRegistry {
    client: redis::Client,
    held_keys: std::sync::Arc<Mutex<HashSet<String>>>,
}

impl LockRegistry {
    async fn register(&self, key: String) {
        self.held_keys.lock().await.insert(key);
    }

    async fn unregister(&self, key: &str) {
        self.held_keys.lock().await.remove(key);
    }

    /// Release all currently-held locks. Call during graceful shutdown
    /// to unblock other workers immediately instead of waiting for TTL expiry.
    pub async fn release_all(&self) {
        let keys: Vec<String> = {
            let mut held = self.held_keys.lock().await;
            held.drain().collect()
        };
        if keys.is_empty() {
            return;
        }

        let conn = self.client.get_multiplexed_async_connection().await;
        let mut conn = match conn {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, "LockRegistry: failed to connect to Redis for shutdown cleanup");
                return;
            }
        };

        for key in &keys {
            let _: Result<(), _> = conn.del(key).await;
        }
        tracing::info!(count = keys.len(), "LockRegistry: released all locks during shutdown");
    }
}

// ── Distributed lock ────────────────────────────────────────────────────────

/// A distributed lock backed by Redis `SET key value NX PX ttl`.
///
/// Mirrors Python's `only_one_running_task` context manager which uses
/// `redis.lock(name, blocking=False, timeout=...)` to ensure at most one
/// worker executes a given job at a time.
///
/// Key format: `locks:tasks:{name}` (matches Python's `get_task_lock_name`).
///
/// ## Heartbeat pattern
///
/// `run_exclusive` uses a short TTL (30s) with a background heartbeat that
/// renews the lock every 10s. If the process crashes, the heartbeat stops and
/// the lock auto-expires in ≤30s — much faster than the original 900s TTL.
pub struct DistributedLock {
    client: redis::Client,
    key: String,
    ttl: Duration,
}

impl DistributedLock {
    /// Create a new distributed lock.
    ///
    /// - `client`: a Redis client (cheap to clone, connections are created on demand).
    /// - `name`: logical lock name (e.g. `"index_safe_events"`). Will be prefixed
    ///   with `locks:tasks:` to match the Python convention.
    /// - `ttl`: maximum time the lock is held before Redis auto-expires it.
    ///   Used by `try_acquire()` for manual lock management. `run_exclusive()`
    ///   uses a short heartbeat TTL internally instead.
    pub fn new(client: redis::Client, name: impl Into<String>, ttl: Duration) -> Self {
        let name = name.into();
        Self {
            client,
            key: format!("locks:tasks:{name}"),
            ttl,
        }
    }

    /// Returns the full Redis key used for this lock.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Returns the TTL as milliseconds (for Redis `PX` argument).
    pub fn ttl_ms(&self) -> u64 {
        self.ttl.as_millis() as u64
    }

    /// Attempts to acquire the lock using the configured TTL.
    ///
    /// Returns `true` if the lock was acquired (key did not exist),
    /// `false` if it was already held by another instance.
    pub async fn try_acquire(&self) -> bool {
        self.try_acquire_with_ttl_ms(self.ttl_ms()).await
    }

    /// Acquire the lock with a specific TTL (in milliseconds).
    async fn try_acquire_with_ttl_ms(&self, ttl_ms: u64) -> bool {
        let conn = self.client.get_multiplexed_async_connection().await;
        let mut conn = match conn {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, key = %self.key, "DistributedLock: failed to connect to Redis");
                return false;
            }
        };

        // SET key "1" NX PX ttl_ms  — atomic set-if-not-exists with expiry.
        let result: Option<String> = redis::cmd("SET")
            .arg(&self.key)
            .arg("1")
            .arg("NX")
            .arg("PX")
            .arg(ttl_ms)
            .query_async(&mut conn)
            .await
            .unwrap_or(None);

        // Redis returns "OK" if the key was set, nil (None) if it already existed.
        result.is_some()
    }

    /// Releases the lock by deleting the key.
    pub async fn release(&self) {
        let conn = self.client.get_multiplexed_async_connection().await;
        let mut conn = match conn {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, key = %self.key, "DistributedLock: failed to connect to Redis for release");
                return;
            }
        };

        let _: Result<(), _> = conn.del(&self.key).await;
    }

    /// Runs `f` only if the lock can be acquired. Returns `None` if the lock
    /// was already held by another worker.
    ///
    /// Uses a heartbeat pattern: acquires with a short TTL (30s) and spawns a
    /// background task that renews the lock every 10s via `SET key value XX PX`.
    /// If the process dies, the heartbeat stops and the lock auto-expires in ≤30s.
    ///
    /// The lock is released after `f` completes (or on error). On graceful
    /// shutdown, the global [`LockRegistry`] releases all held locks immediately.
    pub async fn run_exclusive<F, Fut, T>(&self, f: F) -> Option<T>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let heartbeat_ttl_ms = HEARTBEAT_TTL_SECS * 1000;

        // Acquire with the short heartbeat TTL.
        if !self.try_acquire_with_ttl_ms(heartbeat_ttl_ms).await {
            return None;
        }

        // Register with the global lock registry for shutdown cleanup.
        let registry = lock_registry();
        if let Some(reg) = registry {
            reg.register(self.key.clone()).await;
        }

        // Spawn heartbeat renewal task.
        let hb_client = self.client.clone();
        let hb_key = self.key.clone();
        let heartbeat_handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(HEARTBEAT_INTERVAL_SECS));
            interval.tick().await; // skip first immediate tick
            loop {
                interval.tick().await;
                let conn = hb_client.get_multiplexed_async_connection().await;
                let mut conn = match conn {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(error = %e, key = %hb_key, "lock heartbeat: Redis connect failed");
                        continue;
                    }
                };
                // SET key "1" XX PX ttl — renew only if key still exists.
                let result: Option<String> = redis::cmd("SET")
                    .arg(&hb_key)
                    .arg("1")
                    .arg("XX")
                    .arg("PX")
                    .arg(heartbeat_ttl_ms)
                    .query_async(&mut conn)
                    .await
                    .unwrap_or(None);
                if result.is_none() {
                    tracing::warn!(key = %hb_key, "lock heartbeat: key disappeared, stopping renewal");
                    break;
                }
            }
        });

        let result = f().await;

        // Stop heartbeat + release lock.
        heartbeat_handle.abort();
        self.release().await;

        // Unregister from the lock registry.
        if let Some(reg) = registry {
            reg.unregister(&self.key).await;
        }

        Some(result)
    }
}

/// Generate a shard-aware lock name. When `total_shards <= 1`, returns the
/// base name unchanged for backward compatibility.
///
/// # Examples
///
/// ```
/// # use common::lock::sharded_lock_name;
/// assert_eq!(sharded_lock_name("index_safe_events", 0, 1), "index_safe_events");
/// assert_eq!(sharded_lock_name("index_safe_events", 2, 4), "index_safe_events:shard_2");
/// ```
pub fn sharded_lock_name(base: &str, shard_id: u64, total_shards: u64) -> String {
    if total_shards <= 1 {
        base.to_string()
    } else {
        format!("{base}:shard_{shard_id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_client() -> redis::Client {
        let url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6381".to_string());
        redis::Client::open(url).expect("valid redis URL")
    }

    #[test]
    fn lock_key_format_is_correct() {
        let client = test_client();
        let lock = DistributedLock::new(client, "index_safe_events", Duration::from_secs(300));
        assert_eq!(lock.key(), "locks:tasks:index_safe_events");
    }

    #[test]
    fn lock_ttl_converts_to_ms() {
        let client = test_client();
        let lock = DistributedLock::new(client, "check_reorgs", Duration::from_secs(300));
        assert_eq!(lock.ttl_ms(), 300_000);

        let lock2 = DistributedLock::new(
            test_client(),
            "short_lock",
            Duration::from_millis(1500),
        );
        assert_eq!(lock2.ttl_ms(), 1500);
    }

    #[tokio::test]
    #[ignore = "requires Redis"]
    async fn test_acquire_and_release() {
        let client = test_client();
        let lock = DistributedLock::new(client, "test_acquire_release", Duration::from_secs(30));

        // Clean up from previous runs.
        lock.release().await;

        assert!(lock.try_acquire().await, "first acquire should succeed");
        lock.release().await;

        // After release, we should be able to acquire again.
        assert!(
            lock.try_acquire().await,
            "acquire after release should succeed"
        );
        lock.release().await;
    }

    #[tokio::test]
    #[ignore = "requires Redis"]
    async fn test_double_acquire_returns_false() {
        let client = test_client();
        let lock = DistributedLock::new(
            client,
            "test_double_acquire",
            Duration::from_secs(30),
        );

        // Clean up from previous runs.
        lock.release().await;

        assert!(lock.try_acquire().await, "first acquire should succeed");
        assert!(
            !lock.try_acquire().await,
            "second acquire should fail (lock already held)"
        );

        // Clean up.
        lock.release().await;
    }

    #[tokio::test]
    #[ignore = "requires Redis"]
    async fn test_run_exclusive_runs_when_free() {
        let client = test_client();
        let lock = DistributedLock::new(
            client,
            "test_run_exclusive_free",
            Duration::from_secs(30),
        );

        // Clean up from previous runs.
        lock.release().await;

        let result = lock.run_exclusive(|| async { 42 }).await;
        assert_eq!(result, Some(42));
    }

    #[tokio::test]
    #[ignore = "requires Redis"]
    async fn test_run_exclusive_skips_when_locked() {
        let client = test_client();
        let lock = DistributedLock::new(
            client.clone(),
            "test_run_exclusive_locked",
            Duration::from_secs(30),
        );

        // Clean up from previous runs.
        lock.release().await;

        // Acquire externally to simulate another worker holding the lock.
        let blocker = DistributedLock::new(
            client,
            "test_run_exclusive_locked",
            Duration::from_secs(30),
        );
        assert!(blocker.try_acquire().await);

        let result = lock.run_exclusive(|| async { 42 }).await;
        assert_eq!(result, None, "should skip because lock is held");

        // Clean up.
        blocker.release().await;
    }

    // ── sharded_lock_name tests ──────────────────────────────────────────

    #[test]
    fn test_sharded_lock_name_single_shard() {
        // total_shards=1 → returns base name unchanged
        assert_eq!(
            sharded_lock_name("index_safe_events", 0, 1),
            "index_safe_events"
        );
    }

    #[test]
    fn test_sharded_lock_name_zero_shards() {
        // total_shards=0 (degenerate) → treated as single shard
        assert_eq!(
            sharded_lock_name("index_safe_events", 0, 0),
            "index_safe_events"
        );
    }

    #[test]
    fn test_sharded_lock_name_multi_shard() {
        assert_eq!(
            sharded_lock_name("index_safe_events", 2, 4),
            "index_safe_events:shard_2"
        );
        assert_eq!(
            sharded_lock_name("index_erc20_events", 0, 4),
            "index_erc20_events:shard_0"
        );
        assert_eq!(
            sharded_lock_name("index_internal_txs", 3, 4),
            "index_internal_txs:shard_3"
        );
    }

    #[test]
    fn test_sharded_lock_name_used_with_distributed_lock() {
        // Verify the generated name works correctly with DistributedLock.
        let client = test_client();
        let name = sharded_lock_name("index_safe_events", 1, 4);
        let lock = DistributedLock::new(client, &name, Duration::from_secs(300));
        assert_eq!(lock.key(), "locks:tasks:index_safe_events:shard_1");
    }
}
