/// Configuration and logic for adaptive block-range scanning.
///
/// Mirrors Python's `EthereumIndexer` adaptive limit adjustment.
#[derive(Debug, Clone)]
pub struct BlockRangeConfig {
    /// Current scan window (mutated by `adjust_limit`).
    pub block_process_limit: u64,
    /// Upper cap; 0 means unlimited.
    pub block_process_limit_max: u64,
    /// Blocks to leave behind the chain head (reorg safety).
    pub confirmations: u64,
    /// Subtract this from `to_block` when we are close to the head.
    pub blocks_to_reindex_again: u64,
    /// Block distance considered "almost synced" (used externally for
    /// deciding whether to sleep between scans). Default 20.
    pub updated_blocks_behind: u64,
}

impl Default for BlockRangeConfig {
    fn default() -> Self {
        Self {
            block_process_limit: 2000,
            block_process_limit_max: 0,
            confirmations: 0,
            blocks_to_reindex_again: 0,
            updated_blocks_behind: 20,
        }
    }
}

impl BlockRangeConfig {
    /// Adjust the scan limit based on how long the last scan took (in ms).
    ///
    /// Tuned for blockchain indexing where per-cycle overhead (RPC setup, DB
    /// queries) is significant. Larger batches with 15-60s cycles give the
    /// best throughput — empirically ~1,000 blk/s for safe events (50k/50s)
    /// vs ~490 blk/s with the original Python thresholds (11k/23s).
    ///
    /// Sweet spot: 15–60s cycles.
    ///   > 120 000 ms → limit = limit / 2          (dangerously slow, RPC timeout risk)
    ///   > 60 000 ms  → limit = limit * 3/4        (too slow, shrink moderately)
    ///   < 5 000 ms   → limit = limit * 2          (very fast, double it)
    ///   < 15 000 ms  → limit = limit * 3/2        (fast, grow 50%)
    ///   (15 000–60 000 ms: sweet spot, no change)
    ///
    /// The result is capped at `block_process_limit_max` when that is > 0.
    pub fn adjust_limit(&mut self, elapsed_ms: u64) {
        let new_limit = if elapsed_ms > 120_000 {
            (self.block_process_limit / 2).max(1)
        } else if elapsed_ms > 60_000 {
            (self.block_process_limit * 3 / 4).max(1)
        } else if elapsed_ms < 5_000 {
            self.block_process_limit.saturating_mul(2)
        } else if elapsed_ms < 15_000 {
            self.block_process_limit.saturating_mul(3) / 2
        } else {
            // 15 000–60 000 ms: sweet spot, no change
            self.block_process_limit
        };

        self.block_process_limit = if self.block_process_limit_max > 0 {
            new_limit.min(self.block_process_limit_max)
        } else {
            new_limit
        };
    }

    /// Load the adaptive limit from Redis. If found, overrides `block_process_limit`.
    /// On any error (Redis down, key missing, parse failure), silently keeps the default.
    pub async fn load_adaptive_limit(&mut self, redis: &redis::Client, key: &str) {
        let Ok(mut conn) = redis.get_multiplexed_async_connection().await else {
            return;
        };
        let redis_key = format!("indexer:adaptive_limit:{key}");
        if let Ok(Some(val)) = redis::cmd("GET")
            .arg(&redis_key)
            .query_async::<Option<String>>(&mut conn)
            .await
        {
            if let Ok(limit) = val.parse::<u64>() {
                if limit > 0 {
                    self.block_process_limit = limit;
                }
            }
        }
    }

    /// Save the current adaptive limit to Redis with a 24-hour TTL.
    /// Silently ignores errors (Redis down, etc.).
    pub async fn save_adaptive_limit(&self, redis: &redis::Client, key: &str) {
        let Ok(mut conn) = redis.get_multiplexed_async_connection().await else {
            return;
        };
        let redis_key = format!("indexer:adaptive_limit:{key}");
        let _: Result<(), _> = redis::cmd("SET")
            .arg(&redis_key)
            .arg(self.block_process_limit.to_string())
            .arg("EX")
            .arg(86400)
            .query_async(&mut conn)
            .await;
    }

    /// Compute `(from_block, to_block)` for the next scan pass.
    ///
    /// Returns `None` when already up-to-date
    /// (i.e. `last_scanned_block + 1 > current_block − confirmations`).
    ///
    /// `to_block` is capped at `current_block − confirmations` and
    /// optionally backed up by `blocks_to_reindex_again` when close to the head.
    pub fn next_range(
        &self,
        last_scanned_block: u64,
        current_block: u64,
    ) -> Option<(u64, u64)> {
        let safe_head = current_block.saturating_sub(self.confirmations);
        let from = last_scanned_block + 1;

        if from > safe_head {
            return None;
        }

        let raw_to = from.saturating_add(self.block_process_limit).saturating_sub(1);
        let to = raw_to.min(safe_head);

        // When we are close to the head, rewind `from` to re-scan previously
        // indexed blocks and catch events missed due to short reorgs.
        //
        // Mirrors Python: `from_block = max(from_block - blocks_to_reindex, 0)`
        // where `blocks_to_reindex = min(limit - window_size, blocks_to_reindex_again)`.
        let from = if self.blocks_to_reindex_again > 0 && to >= safe_head {
            let window_size = to.saturating_sub(from) + 1;
            let unused = self.block_process_limit.saturating_sub(window_size);
            let reindex = unused.min(self.blocks_to_reindex_again);
            from.saturating_sub(reindex)
        } else {
            from
        };

        // Guard: should not happen given the logic above, but be defensive.
        if to < from {
            return None;
        }

        Some((from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── adjust_limit tests ────────────────────────────────────────────────

    #[test]
    fn test_adaptive_limit_doubles_on_very_fast_scan() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // elapsed < 5 000 ms → limit doubles
        cfg.adjust_limit(1000);
        assert_eq!(cfg.block_process_limit, 200);
    }

    #[test]
    fn test_adaptive_limit_halves_on_dangerously_slow_scan() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // elapsed > 120 000 ms → limit halves
        cfg.adjust_limit(130_000);
        assert_eq!(cfg.block_process_limit, 50);
    }

    #[test]
    fn test_adaptive_limit_grows_50pct_on_fast_scan() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // 5 000 ms ≤ elapsed < 15 000 ms → limit * 3/2
        cfg.adjust_limit(10_000);
        assert_eq!(cfg.block_process_limit, 150);
    }

    #[test]
    fn test_adaptive_limit_shrinks_25pct_on_slow_scan() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // 60 000 ms < elapsed ≤ 120 000 ms → limit * 3/4
        cfg.adjust_limit(90_000);
        assert_eq!(cfg.block_process_limit, 75);
    }

    #[test]
    fn test_adaptive_limit_capped_by_max() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            block_process_limit_max: 150,
            ..Default::default()
        };
        // elapsed < 5 000 ms → wants 200, but capped at 150
        cfg.adjust_limit(500);
        assert_eq!(cfg.block_process_limit, 150);
    }

    #[test]
    fn test_adaptive_limit_no_change_in_sweet_spot() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 500,
            ..Default::default()
        };
        // 15 000–60 000 ms: sweet spot, no change
        cfg.adjust_limit(30_000);
        assert_eq!(cfg.block_process_limit, 500);
    }

    // ── next_range tests ──────────────────────────────────────────────────

    #[test]
    fn test_next_range_basic() {
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // last scanned = 999, current = 2000
        let (from, to) = cfg.next_range(999, 2000).unwrap();
        assert_eq!(from, 1000);
        assert_eq!(to, 1099);
    }

    #[test]
    fn test_next_range_already_synced() {
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            ..Default::default()
        };
        // last scanned = current → nothing to do
        assert!(cfg.next_range(2000, 2000).is_none());
        // last scanned > current (shouldn't happen, but be safe)
        assert!(cfg.next_range(2001, 2000).is_none());
    }

    #[test]
    fn test_next_range_caps_at_safe_head() {
        let cfg = BlockRangeConfig {
            block_process_limit: 10_000,
            confirmations: 10,
            ..Default::default()
        };
        // current = 1000, safe_head = 990
        // from = 1, to should not exceed 990
        let (from, to) = cfg.next_range(0, 1000).unwrap();
        assert_eq!(from, 1);
        assert_eq!(to, 990);
    }

    #[test]
    fn test_next_range_with_confirmations() {
        let cfg = BlockRangeConfig {
            block_process_limit: 50,
            confirmations: 5,
            ..Default::default()
        };
        // current = 100, safe_head = 95, from = 1 → to = min(50, 95) = 50
        let (from, to) = cfg.next_range(0, 100).unwrap();
        assert_eq!(from, 1);
        assert_eq!(to, 50);
    }

    #[test]
    fn test_next_range_returns_none_when_past_confirmations() {
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 20,
            ..Default::default()
        };
        // current = 100, safe_head = 80, last scanned = 80 → None
        assert!(cfg.next_range(80, 100).is_none());
    }

    #[test]
    fn test_next_range_rewinds_from_block_when_at_head() {
        // Mirrors Python's `from_block = max(from_block - blocks_to_reindex, 0)`.
        // limit=100, at head → partial window of 41 blocks → unused=59.
        // blocks_to_reindex_again=10, so from is backed up by min(59, 10) = 10.
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            blocks_to_reindex_again: 10,
            ..Default::default()
        };
        // last=949, current=990 → raw from=950, raw to=1049, capped to=990 (safe_head)
        // window_size = 990-950+1 = 41, unused = 100-41 = 59
        // reindex = min(59, 10) = 10 → new from = 950-10 = 940
        let (from, to) = cfg.next_range(949, 990).unwrap();
        assert_eq!(from, 940);
        assert_eq!(to, 990);
    }

    #[test]
    fn test_next_range_no_rewind_when_not_at_head() {
        // blocks_to_reindex_again is set but we are NOT at the head → no rewind.
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            blocks_to_reindex_again: 10,
            ..Default::default()
        };
        // last=0, current=2000 → from=1, to=100 (full window, not at safe_head=2000)
        let (from, to) = cfg.next_range(0, 2000).unwrap();
        assert_eq!(from, 1);
        assert_eq!(to, 100);
    }

    // ── Ported from Python test_auto_adjust_block_limit ──────────────────

    /// Step-by-step progression with max cap.  Verifies:
    /// 1. limit=1, very fast scan → doubles to 2
    /// 2. limit=2, very fast scan → doubles to 4
    /// 3. limit=4, very fast scan → doubles to 8, but capped at max=5
    /// 4. limit=5, very fast scan → doubles to 10, but capped at max=5
    #[test]
    fn test_auto_adjust_block_limit_progression() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 1,
            block_process_limit_max: 5,
            ..Default::default()
        };

        // Very fast scan: elapsed < 5000ms → limit doubles (1 → 2)
        cfg.adjust_limit(0);
        assert_eq!(cfg.block_process_limit, 2);

        // Very fast scan again: limit doubles (2 → 4)
        cfg.adjust_limit(0);
        assert_eq!(cfg.block_process_limit, 4);

        // Very fast scan again: limit wants 8, capped at 5
        cfg.adjust_limit(0);
        assert_eq!(cfg.block_process_limit, 5);

        // Very fast scan again: limit wants 10, still capped at 5
        cfg.adjust_limit(0);
        assert_eq!(cfg.block_process_limit, 5);
    }

    /// Verify min floor of 1 on dangerously slow scan.
    #[test]
    fn test_auto_adjust_block_limit_min_floor() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 1,
            ..Default::default()
        };
        // Dangerously slow scan → limit halves: 1/2 = 0, but floor is 1
        cfg.adjust_limit(130_000);
        assert_eq!(cfg.block_process_limit, 1);
    }

    // ── Redis persistence tests ──────────────────────────────────────────

    #[tokio::test]
    async fn test_load_adaptive_limit_no_redis_uses_default() {
        // Connect to a port where nothing is listening — should silently fall back.
        let client = redis::Client::open("redis://127.0.0.1:19999").unwrap();
        let mut cfg = BlockRangeConfig {
            block_process_limit: 500,
            ..Default::default()
        };
        cfg.load_adaptive_limit(&client, "nonexistent").await;
        assert_eq!(cfg.block_process_limit, 500);
    }

    #[tokio::test]
    async fn test_save_adaptive_limit_no_redis_is_silent() {
        let client = redis::Client::open("redis://127.0.0.1:19999").unwrap();
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            ..Default::default()
        };
        // Should not panic or error.
        cfg.save_adaptive_limit(&client, "nonexistent").await;
    }

    #[tokio::test]
    #[ignore] // Requires Redis on localhost:6380
    async fn test_adaptive_limit_redis_roundtrip() {
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6380".into());
        let client = redis::Client::open(redis_url).unwrap();

        let key = "test_roundtrip";

        // Save a limit
        let cfg = BlockRangeConfig {
            block_process_limit: 1234,
            ..Default::default()
        };
        cfg.save_adaptive_limit(&client, key).await;

        // Load it back into a fresh config with a different default
        let mut cfg2 = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        cfg2.load_adaptive_limit(&client, key).await;
        assert_eq!(cfg2.block_process_limit, 1234);

        // Clean up
        if let Ok(mut conn) = client.get_multiplexed_async_connection().await {
            let _: Result<(), _> = redis::cmd("DEL")
                .arg(format!("indexer:adaptive_limit:{key}"))
                .query_async(&mut conn)
                .await;
        }
    }
}
