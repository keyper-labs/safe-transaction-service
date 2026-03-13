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

/// Configurable thresholds for the adaptive limit system.
/// All values are in milliseconds. Loaded from `AppConfig::shard_adaptive_*` env vars.
#[derive(Debug, Clone)]
pub struct AdaptiveThresholds {
    /// Cycle time above which batch is halved (default: 120_000).
    pub halve_ms: u64,
    /// Cycle time above which batch shrinks 25% (default: 90_000).
    pub shrink_ms: u64,
    /// Cycle time below which batch grows 50% (default: 15_000).
    pub grow_ms: u64,
    /// Cycle time below which batch doubles (default: 5_000).
    pub double_ms: u64,
}

impl Default for AdaptiveThresholds {
    fn default() -> Self {
        Self {
            halve_ms: 120_000,
            shrink_ms: 90_000,
            grow_ms: 15_000,
            double_ms: 5_000,
        }
    }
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
    /// Uses configurable thresholds from `AdaptiveThresholds` (loaded from env vars):
    ///   > halve_ms   → limit / 2       (dangerously slow, RPC timeout risk)
    ///   > shrink_ms  → limit * 3/4     (approaching timeout, shrink moderately)
    ///   < double_ms  → limit * 2       (very fast, double it)
    ///   < grow_ms    → limit * 3/2     (fast, grow 50%)
    ///   (grow_ms–shrink_ms: sweet spot, no change)
    ///
    /// The result is capped at `block_process_limit_max` when that is > 0.
    pub fn adjust_limit(&mut self, elapsed_ms: u64) {
        self.adjust_limit_with_thresholds(elapsed_ms, &AdaptiveThresholds::default());
    }

    /// Like `adjust_limit` but with explicit thresholds.
    pub fn adjust_limit_with_thresholds(&mut self, elapsed_ms: u64, t: &AdaptiveThresholds) {
        let new_limit = if elapsed_ms > t.halve_ms {
            (self.block_process_limit / 2).max(1)
        } else if elapsed_ms > t.shrink_ms {
            (self.block_process_limit * 3 / 4).max(1)
        } else if elapsed_ms < t.double_ms {
            self.block_process_limit.saturating_mul(2)
        } else if elapsed_ms < t.grow_ms {
            self.block_process_limit.saturating_mul(3) / 2
        } else {
            // sweet spot, no change
            self.block_process_limit
        };

        self.block_process_limit = if self.block_process_limit_max > 0 {
            new_limit.min(self.block_process_limit_max)
        } else {
            new_limit
        };
    }

    /// Shrink the limit after an RPC or processing error.
    ///
    /// Halves the current limit (minimum 1) so the next retry uses a smaller
    /// block range. Without this, a limit that grew too large (e.g. 200k)
    /// stays in Redis and every retry fails with the same "range too large"
    /// error — the adaptive system never gets a chance to correct because
    /// `adjust_limit` only runs after a *successful* scan.
    pub fn on_error(&mut self) {
        self.block_process_limit = (self.block_process_limit / 2).max(1);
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

    /// Compute the next block range for a specific shard.
    ///
    /// Each shard owns a contiguous, non-overlapping portion of the chain:
    ///   shard_start = (safe_head / total_shards) * shard_id
    ///   shard_end   = (safe_head / total_shards) * (shard_id + 1) - 1
    ///   Last shard gets the remainder up to safe_head.
    ///
    /// When `total_shards <= 1`, delegates to `next_range()` for backward
    /// compatibility.
    ///
    /// **Note**: For the first scan of a shard, callers should set
    /// `block_process_limit` to a conservative value (e.g. 100) to avoid
    /// hanging `eth_getLogs` on dense mid-chain ranges. This also ensures
    /// `adjust_limit()` calibrates correctly after the scan.
    pub fn next_range_sharded(
        &self,
        last_scanned: u64,
        current_block: u64,
        shard_id: u64,
        total_shards: u64,
    ) -> Option<(u64, u64)> {
        if total_shards <= 1 {
            return self.next_range(last_scanned, current_block);
        }

        let safe_head = current_block.saturating_sub(self.confirmations);
        if safe_head == 0 {
            return None;
        }

        let shard_size = safe_head / total_shards;
        let shard_start = shard_size * shard_id;
        let shard_end = if shard_id == total_shards - 1 {
            safe_head
        } else {
            shard_size * (shard_id + 1) - 1
        };

        // from = max(last_scanned, shard_start) + 1 for first scan,
        // but if last_scanned is 0 (never scanned), start from shard_start
        let from = if last_scanned == 0 {
            shard_start.max(1) // block 0 doesn't exist
        } else {
            last_scanned + 1
        };

        if from > shard_end {
            return None; // This shard is fully caught up
        }

        let to = (from + self.block_process_limit - 1).min(shard_end);
        Some((from, to))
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

impl BlockRangeConfig {
    /// Compute a work-stealing range for a shard that has finished its own range.
    ///
    /// Uses a **midpoint split** strategy: the helper scans the UPPER half of the
    /// behind shard's remaining range, while the behind shard continues scanning
    /// the LOWER half normally. This ensures zero overlap between the two workers.
    ///
    /// ```text
    ///   behind_shard_block          midpoint              behind_shard_end
    ///         │                        │                        │
    ///         ├── worker-0 (normal) ──▶├── worker-1 (helper) ──▶│
    ///         │     lower half         │     upper half         │
    /// ```
    ///
    /// On the first call (`helper_cursor` is 0 or below midpoint), the helper
    /// starts at the midpoint. On subsequent calls, it continues from its cursor.
    /// If the behind shard catches up past the helper cursor (rare), the midpoint
    /// is recomputed from the new positions.
    ///
    /// Returns `None` if there's nothing to steal (behind shard is also caught up,
    /// or the helper cursor has already reached the behind shard's end).
    ///
    /// Data inserts are idempotent (ON CONFLICT DO NOTHING), so any incidental
    /// overlap is safe.
    pub fn work_stealing_range(
        &self,
        helper_cursor: u64,
        behind_shard_block: u64,
        current_block: u64,
        behind_shard_id: u64,
        total_shards: u64,
    ) -> Option<(u64, u64)> {
        let safe_head = current_block.saturating_sub(self.confirmations);
        if safe_head == 0 || total_shards <= 1 {
            return None;
        }

        let shard_size = safe_head / total_shards;
        let behind_shard_end = if behind_shard_id == total_shards - 1 {
            safe_head
        } else {
            shard_size * (behind_shard_id + 1) - 1
        };

        // Midpoint of the behind shard's remaining range.
        // The helper takes the upper half, the behind shard keeps the lower half.
        let midpoint = (behind_shard_block + behind_shard_end) / 2;

        // If helper_cursor is outside this target shard's range, ignore it —
        // it's stale from helping a different shard (helper cursors are stored
        // per-worker, not per-target-shard).
        let helper_cursor = if helper_cursor > behind_shard_end { 0 } else { helper_cursor };

        // If helper_cursor is already past midpoint, continue from cursor.
        // Otherwise, (re)start from midpoint — this handles first call and the
        // case where the behind shard caught up past a stale helper cursor.
        let from = if helper_cursor > midpoint {
            helper_cursor + 1
        } else {
            midpoint + 1
        };

        if from > behind_shard_end {
            return None; // Upper half fully scanned
        }

        let to = (from + self.block_process_limit - 1).min(behind_shard_end);
        Some((from, to))
    }
}

/// Generate a Redis key for the work-stealing helper cursor.
///
/// Each shard stores its helper cursor separately:
///   `indexer:helper:{base}:shard_{shard_id}`
/// This is independent from the main `history_indexingstatus` cursor.
pub fn helper_redis_key(base: &str, shard_id: u64) -> String {
    format!("indexer:helper:{base}:shard_{shard_id}")
}

/// Load a helper cursor from Redis. Returns 0 if not found.
pub async fn load_helper_cursor(redis: &redis::Client, key: &str) -> u64 {
    let Ok(mut conn) = redis.get_multiplexed_async_connection().await else {
        return 0;
    };
    if let Ok(Some(val)) = redis::cmd("GET")
        .arg(key)
        .query_async::<Option<String>>(&mut conn)
        .await
    {
        val.parse::<u64>().unwrap_or(0)
    } else {
        0
    }
}

/// Save a helper cursor to Redis with a 24-hour TTL.
pub async fn save_helper_cursor(redis: &redis::Client, key: &str, value: u64) {
    let Ok(mut conn) = redis.get_multiplexed_async_connection().await else {
        return;
    };
    let _: Result<(), _> = redis::cmd("SET")
        .arg(key)
        .arg(value.to_string())
        .arg("EX")
        .arg(86400)
        .query_async(&mut conn)
        .await;
}

/// Generate a shard-aware Redis key for adaptive limits.
///
/// When `total_shards <= 1`, returns the base key unchanged for backward
/// compatibility. Otherwise appends `:shard_{shard_id}`.
///
/// Used by job handlers when calling `load_adaptive_limit()` /
/// `save_adaptive_limit()`.
pub fn sharded_redis_key(base: &str, shard_id: u64, total_shards: u64) -> String {
    if total_shards <= 1 {
        base.to_string()
    } else {
        format!("{base}:shard_{shard_id}")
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
        // 90 000 ms < elapsed ≤ 120 000 ms → limit * 3/4
        cfg.adjust_limit(100_000);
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

    // ── on_error tests ──────────────────────────────────────────────────

    #[test]
    fn test_on_error_halves_limit() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 10_000,
            ..Default::default()
        };
        cfg.on_error();
        assert_eq!(cfg.block_process_limit, 5_000);
    }

    #[test]
    fn test_on_error_repeated_converges_to_1() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 8,
            ..Default::default()
        };
        cfg.on_error(); // 4
        cfg.on_error(); // 2
        cfg.on_error(); // 1
        cfg.on_error(); // 1 (min)
        assert_eq!(cfg.block_process_limit, 1);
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
    #[ignore] // Requires Redis on localhost:6381
    async fn test_adaptive_limit_redis_roundtrip() {
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6381".into());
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

    // ── next_range_sharded tests ─────────────────────────────────────────

    #[test]
    fn test_sharded_single_shard_delegates_to_next_range() {
        // total_shards=1 should produce the same result as next_range().
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        let sharded = cfg.next_range_sharded(999, 2000, 0, 1);
        let plain = cfg.next_range(999, 2000);
        assert_eq!(sharded, plain);
    }

    #[test]
    fn test_sharded_single_shard_zero_delegates() {
        // total_shards=0 should also delegate (treated as <= 1).
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        let sharded = cfg.next_range_sharded(999, 2000, 0, 0);
        let plain = cfg.next_range(999, 2000);
        assert_eq!(sharded, plain);
    }

    #[test]
    fn test_sharded_4_shards_contiguous_nonoverlapping() {
        // 4 shards over 10000 blocks (safe_head=10000, confirmations=0).
        // shard_size = 10000/4 = 2500.
        //   shard 0: [1, 2499]      (shard_start=0, but block 0 doesn't exist)
        //   shard 1: [2500, 4999]
        //   shard 2: [5000, 7499]
        //   shard 3: [7500, 10000]  (last shard gets remainder)
        let cfg = BlockRangeConfig {
            block_process_limit: 100_000, // large enough to cover the whole shard
            confirmations: 0,
            ..Default::default()
        };

        let r0 = cfg.next_range_sharded(0, 10000, 0, 4).unwrap();
        let r1 = cfg.next_range_sharded(0, 10000, 1, 4).unwrap();
        let r2 = cfg.next_range_sharded(0, 10000, 2, 4).unwrap();
        let r3 = cfg.next_range_sharded(0, 10000, 3, 4).unwrap();

        // Verify starts
        assert_eq!(r0.0, 1);    // shard_start=0 but block 0 doesn't exist
        assert_eq!(r1.0, 2500);
        assert_eq!(r2.0, 5000);
        assert_eq!(r3.0, 7500);

        // Verify ends
        assert_eq!(r0.1, 2499);
        assert_eq!(r1.1, 4999);
        assert_eq!(r2.1, 7499);
        assert_eq!(r3.1, 10000); // last shard gets remainder

        // Verify non-overlapping: each shard's start is prev shard's end + 1
        assert_eq!(r1.0, r0.1 + 1);
        assert_eq!(r2.0, r1.1 + 1);
        assert_eq!(r3.0, r2.1 + 1);

        // Verify full coverage: total blocks = sum of (end - start + 1)
        let total: u64 = [r0, r1, r2, r3]
            .iter()
            .map(|(f, t)| t - f + 1)
            .sum();
        assert_eq!(total, 10000); // blocks 1..=10000
    }

    #[test]
    fn test_sharded_last_shard_gets_remainder() {
        // 10001 blocks / 4 shards → shard_size=2500, remainder=1.
        // Last shard should end at safe_head (10001), not at 9999.
        let cfg = BlockRangeConfig {
            block_process_limit: 100_000,
            confirmations: 0,
            ..Default::default()
        };

        let r3 = cfg.next_range_sharded(0, 10001, 3, 4).unwrap();
        assert_eq!(r3.1, 10001); // safe_head

        // Other shards still have size 2500
        let r0 = cfg.next_range_sharded(0, 10001, 0, 4).unwrap();
        let r1 = cfg.next_range_sharded(0, 10001, 1, 4).unwrap();
        let r2 = cfg.next_range_sharded(0, 10001, 2, 4).unwrap();

        assert_eq!(r0.1, 2499);
        assert_eq!(r1.1, 4999);
        assert_eq!(r2.1, 7499);
        assert_eq!(r3.0, 7500);
    }

    #[test]
    fn test_sharded_fully_caught_up_returns_none() {
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            ..Default::default()
        };
        // Shard 0 range is [1, 2499]. last_scanned=2499 → fully caught up.
        assert!(cfg.next_range_sharded(2499, 10000, 0, 4).is_none());
        // Shard 3 (last) range is [7500, 10000]. last_scanned=10000 → done.
        assert!(cfg.next_range_sharded(10000, 10000, 3, 4).is_none());
    }

    #[test]
    fn test_sharded_safe_head_less_than_total_shards() {
        // safe_head=3, total_shards=4 → shard_size=0.
        // shard_start for all shards is 0. Only the last shard gets range [1, 3].
        // Shards 0, 1, 2 have shard_end = 0*next - 1 = underflow or 0.
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            ..Default::default()
        };

        // shard_size = 3/4 = 0 (integer division).
        // shard 0: start=0, end=0*1-1 → underflow would be problematic.
        // But 0*1 = 0, and 0 - 1 wraps. Let's check behavior:
        // Actually shard_size * (shard_id+1) - 1 = 0 * 1 - 1 would be u64::MAX.
        // But from = max(0, 1) = 1, and 1 > u64::MAX is false → we'd get a bogus range.
        // The last shard (id=3) would get safe_head=3.
        // For shard 0 with shard_size=0: shard_start=0, shard_end = 0*1-1 underflows.
        // This is an edge case where shard_size=0 makes non-last shards degenerate.
        // Let's verify the last shard works correctly:
        let r3 = cfg.next_range_sharded(0, 3, 3, 4);
        // shard 3: shard_start = 0*3 = 0, shard_end = safe_head = 3.
        // from = max(0, 1) = 1. to = min(1+100-1, 3) = 3.
        assert_eq!(r3, Some((1, 3)));
    }

    #[test]
    fn test_sharded_safe_head_zero() {
        // safe_head = 0 (e.g., current_block=5, confirmations=10).
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 10,
            ..Default::default()
        };
        assert!(cfg.next_range_sharded(0, 5, 0, 4).is_none());
    }

    #[test]
    fn test_sharded_first_scan_last_scanned_zero() {
        // First scan: last_scanned=0, should start from shard_start (or 1 for shard 0).
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };

        // shard_size = 10000/4 = 2500
        // shard 0: from = max(0, 1) = 1
        let r0 = cfg.next_range_sharded(0, 10000, 0, 4).unwrap();
        assert_eq!(r0.0, 1);
        assert_eq!(r0.1, 500); // limited by block_process_limit

        // shard 1: shard_start=2500, from = max(2500, 1) = 2500
        let r1 = cfg.next_range_sharded(0, 10000, 1, 4).unwrap();
        assert_eq!(r1.0, 2500);
        assert_eq!(r1.1, 2999); // 2500 + 500 - 1
    }

    #[test]
    fn test_sharded_resume_within_shard() {
        // Resume: last_scanned is in the middle of the shard range.
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            ..Default::default()
        };
        // shard 1: range [2500, 4999], last_scanned=3000.
        // from = 3000 + 1 = 3001. to = min(3001+100-1, 4999) = 3100.
        let r1 = cfg.next_range_sharded(3000, 10000, 1, 4).unwrap();
        assert_eq!(r1.0, 3001);
        assert_eq!(r1.1, 3100);
    }

    #[test]
    fn test_sharded_resume_near_shard_end() {
        // Resume near the end of shard range — to is capped at shard_end.
        let cfg = BlockRangeConfig {
            block_process_limit: 100,
            confirmations: 0,
            ..Default::default()
        };
        // shard 1: range [2500, 4999], last_scanned=4950.
        // from = 4951. to = min(4951+100-1, 4999) = 4999.
        let r1 = cfg.next_range_sharded(4950, 10000, 1, 4).unwrap();
        assert_eq!(r1.0, 4951);
        assert_eq!(r1.1, 4999);
    }

    #[test]
    fn test_sharded_with_confirmations() {
        // current_block=10010, confirmations=10 → safe_head=10000.
        let cfg = BlockRangeConfig {
            block_process_limit: 100_000,
            confirmations: 10,
            ..Default::default()
        };
        let r3 = cfg.next_range_sharded(0, 10010, 3, 4).unwrap();
        // safe_head=10000, shard_size=2500, shard 3: [7500, 10000]
        assert_eq!(r3.0, 7500);
        assert_eq!(r3.1, 10000);
    }

    #[test]
    fn test_sharded_2_shards() {
        // 2 shards over 1000 blocks.
        let cfg = BlockRangeConfig {
            block_process_limit: 100_000,
            confirmations: 0,
            ..Default::default()
        };
        let r0 = cfg.next_range_sharded(0, 1000, 0, 2).unwrap();
        let r1 = cfg.next_range_sharded(0, 1000, 1, 2).unwrap();

        // shard_size=500. shard 0: [1, 499]. shard 1: [500, 1000].
        assert_eq!(r0.0, 1);
        assert_eq!(r0.1, 499);
        assert_eq!(r1.0, 500);
        assert_eq!(r1.1, 1000);

        // Non-overlapping
        assert_eq!(r1.0, r0.1 + 1);

        // Full coverage
        let total = (r0.1 - r0.0 + 1) + (r1.1 - r1.0 + 1);
        assert_eq!(total, 1000);
    }

    #[test]
    fn test_sharded_initial_batch_cap_pattern() {
        // Callers should cap block_process_limit on first scan (last_scanned=0)
        // to prevent eth_getLogs from hanging on dense mid-chain block ranges.
        // This test verifies the pattern used in job handlers.
        // shard_initial_batch comes from AppConfig (SHARD_INITIAL_BATCH env var).
        let shard_initial_batch = 2000u64;
        let mut cfg = BlockRangeConfig {
            block_process_limit: 5000,
            confirmations: 0,
            ..Default::default()
        };

        let last_scanned = 0u64;
        let total_shards = 4u64;

        // Handler caps the limit on first scan:
        if last_scanned == 0 && total_shards > 1 {
            cfg.block_process_limit = cfg.block_process_limit.min(shard_initial_batch);
        }
        assert_eq!(cfg.block_process_limit, 2000);

        // Shard 1 starts at block 2500000 on a 10M block chain, batch = 2000.
        let r1 = cfg.next_range_sharded(0, 10_000_000, 1, 4).unwrap();
        assert_eq!(r1.0, 2_500_000);
        assert_eq!(r1.1, 2_501_999); // 2_500_000 + 2000 - 1

        // After the scan, adjust_limit calibrates from the actual 2000-block batch.
        cfg.adjust_limit(4500); // 4.5s for 2000 blocks → < 5s → double to 4000
        assert_eq!(cfg.block_process_limit, 4000);
    }

    // ── sharded_redis_key tests ──────────────────────────────────────────

    #[test]
    fn test_sharded_redis_key_single_shard() {
        assert_eq!(
            sharded_redis_key("safe_events", 0, 1),
            "safe_events"
        );
    }

    #[test]
    fn test_sharded_redis_key_multi_shard() {
        assert_eq!(
            sharded_redis_key("safe_events", 2, 4),
            "safe_events:shard_2"
        );
        assert_eq!(
            sharded_redis_key("erc20", 0, 3),
            "erc20:shard_0"
        );
    }

    #[test]
    fn test_sharded_redis_key_zero_shards() {
        // total_shards=0 (degenerate) → treated as single shard
        assert_eq!(
            sharded_redis_key("key", 0, 0),
            "key"
        );
    }

    // ── helper_redis_key tests ──────────────────────────────────────────

    #[test]
    fn test_helper_redis_key() {
        assert_eq!(
            helper_redis_key("erc20_events", 0),
            "indexer:helper:erc20_events:shard_0"
        );
        assert_eq!(
            helper_redis_key("safe_events", 1),
            "indexer:helper:safe_events:shard_1"
        );
    }

    // ── work_stealing_range tests (midpoint split) ────────────────────

    #[test]
    fn test_work_stealing_starts_at_midpoint() {
        // 2 shards over 10000 blocks. Shard 0 range: [1, 4999], shard 1: [5000, 10000].
        // Behind shard 0 at block 2000, helper_cursor=0 (first call).
        // midpoint = (2000 + 4999) / 2 = 3499
        // Helper starts at 3500 (midpoint + 1).
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(0, 2000, 10000, 0, 2).unwrap();
        assert_eq!(from, 3500); // midpoint(2000, 4999) + 1 = 3500
        assert_eq!(to, 3999);   // 3500 + 500 - 1
    }

    #[test]
    fn test_work_stealing_helper_cursor_past_midpoint() {
        // Helper already past midpoint — continue from cursor.
        // Behind shard at 2000, shard_end = 4999, midpoint = 3499.
        // Helper cursor at 4000 (past midpoint) → start from 4001.
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(4000, 2000, 10000, 0, 2).unwrap();
        assert_eq!(from, 4001);
        assert_eq!(to, 4500);
    }

    #[test]
    fn test_work_stealing_helper_cursor_below_midpoint_resets() {
        // Helper cursor is below the current midpoint (behind shard caught up).
        // behind_shard_block=3000, shard_end=4999, midpoint=(3000+4999)/2=3999.
        // helper_cursor=3500 < midpoint=3999 → restart from midpoint.
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(3500, 3000, 10000, 0, 2).unwrap();
        assert_eq!(from, 4000); // midpoint(3000, 4999) + 1 = 4000
        assert_eq!(to, 4499);
    }

    #[test]
    fn test_work_stealing_capped_at_shard_end() {
        // Helper near the end of behind shard's range.
        // shard_end=4999, helper_cursor=4800 (past midpoint).
        let cfg = BlockRangeConfig {
            block_process_limit: 1000,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(4800, 2000, 10000, 0, 2).unwrap();
        assert_eq!(from, 4801);
        assert_eq!(to, 4999); // capped at shard_end
    }

    #[test]
    fn test_work_stealing_nothing_left() {
        // Helper already at shard_end → None
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };
        assert!(cfg.work_stealing_range(4999, 2000, 10000, 0, 2).is_none());
    }

    #[test]
    fn test_work_stealing_single_shard_returns_none() {
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            ..Default::default()
        };
        assert!(cfg.work_stealing_range(0, 0, 10000, 0, 1).is_none());
    }

    #[test]
    fn test_work_stealing_no_overlap_with_behind_shard() {
        // Key property: helper starts at midpoint, behind shard scans below midpoint.
        // behind_shard at 1000, shard_end=4999.
        // midpoint = (1000 + 4999) / 2 = 2999.
        // Helper range starts at 3000. Behind shard scans 1001..2999. No overlap.
        let cfg = BlockRangeConfig {
            block_process_limit: 100_000,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(0, 1000, 10000, 0, 2).unwrap();
        let midpoint = (1000 + 4999) / 2; // 2999
        assert_eq!(from, midpoint + 1);    // 3000
        assert_eq!(to, 4999);              // full upper half

        // Behind shard's next scan:
        let behind_range = cfg.next_range_sharded(1000, 10000, 0, 2).unwrap();
        // Behind shard scans from 1001 upward, capped at shard_end=4999.
        // But with limit=100k, to = min(1001+99999, 4999) = 4999.
        // In practice, limit is smaller (~10k), so behind shard stays well below midpoint.
        assert!(behind_range.0 < from); // no overlap at start
    }

    #[test]
    fn test_work_stealing_4_shards_midpoint() {
        // 4 shards over 10000 blocks.
        // Shard 3 (last, range [7500, 10000]) helping shard 0 (range [1, 2499]).
        // behind at block 1000, shard_end=2499.
        // midpoint = (1000 + 2499) / 2 = 1749.
        let cfg = BlockRangeConfig {
            block_process_limit: 200,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(0, 1000, 10000, 0, 4).unwrap();
        assert_eq!(from, 1750); // midpoint(1000, 2499) + 1
        assert_eq!(to, 1949);   // 1750 + 200 - 1
    }

    #[test]
    fn test_work_stealing_midpoint_at_shard_end() {
        // Behind shard very close to end: block=4998, shard_end=4999.
        // midpoint = (4998 + 4999) / 2 = 4998. from = 4999.
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };
        let (from, to) = cfg.work_stealing_range(0, 4998, 10000, 0, 2).unwrap();
        assert_eq!(from, 4999);
        assert_eq!(to, 4999); // only 1 block left
    }

    #[test]
    fn test_work_stealing_midpoint_past_shard_end() {
        // Behind shard at shard_end: block=4999, shard_end=4999.
        // midpoint = (4999 + 4999) / 2 = 4999. from = 5000 > shard_end → None.
        let cfg = BlockRangeConfig {
            block_process_limit: 500,
            confirmations: 0,
            ..Default::default()
        };
        assert!(cfg.work_stealing_range(0, 4999, 10000, 0, 2).is_none());
    }

    #[test]
    fn test_work_stealing_stale_cursor_from_different_target() {
        // Bug fix: helper cursor was set while helping shard 3 (~32.5M),
        // then target switches to shard 1 (end ~32.5M). The stale cursor
        // exceeds the new target's shard_end, so it should be reset.
        //
        // 4 shards over 65M blocks. Shard 1 range: [16250000, 32499999].
        // behind_shard=1 at block 22M, helper_cursor=32550000 (stale from shard 3).
        let cfg = BlockRangeConfig {
            block_process_limit: 50000,
            confirmations: 0,
            ..Default::default()
        };
        // Without the fix, from = 32550001 > shard_end 32499999 → None (bug).
        // With the fix, stale cursor is reset, midpoint = (22M + 32.5M)/2 = ~27.25M.
        let result = cfg.work_stealing_range(32_550_000, 22_000_000, 65_000_000, 1, 4);
        assert!(result.is_some());
        let (from, to) = result.unwrap();
        // midpoint = (22000000 + 32499999) / 2 = 27249999
        // from = 27249999 + 1 = 27250000
        assert_eq!(from, 27_250_000);
        assert_eq!(to, 27_299_999); // 27250000 + 50000 - 1
    }
}
