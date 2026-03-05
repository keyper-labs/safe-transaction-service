use std::time::Duration;

use redis::AsyncCommands;

/// A distributed lock backed by Redis `SET key value NX PX ttl`.
///
/// Mirrors Python's `only_one_running_task` context manager which uses
/// `redis.lock(name, blocking=False, timeout=...)` to ensure at most one
/// worker executes a given job at a time.
///
/// Key format: `locks:tasks:{name}` (matches Python's `get_task_lock_name`).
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

    /// Attempts to acquire the lock.
    ///
    /// Returns `true` if the lock was acquired (key did not exist),
    /// `false` if it was already held by another instance.
    pub async fn try_acquire(&self) -> bool {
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
            .arg(self.ttl_ms())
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
    /// The lock is released after `f` completes (or on error).
    pub async fn run_exclusive<F, Fut, T>(&self, f: F) -> Option<T>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        if !self.try_acquire().await {
            return None;
        }
        let result = f().await;
        self.release().await;
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_client() -> redis::Client {
        let url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6380".to_string());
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
}
