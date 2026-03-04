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
    /// Python logic:
    ///   > 30 000 ms  → limit = max(limit / 2, 1)
    ///   > 10 000 ms  → limit = max(limit − 20, 1)
    ///   < 2 000 ms   → limit = limit * 2
    ///   < 5 000 ms   → limit = limit + 20
    ///   (2 000–10 000 ms: unchanged)
    ///
    /// The result is capped at `block_process_limit_max` when that is > 0.
    pub fn adjust_limit(&mut self, elapsed_ms: u64) {
        let new_limit = if elapsed_ms > 30_000 {
            (self.block_process_limit / 2).max(1)
        } else if elapsed_ms > 10_000 {
            self.block_process_limit.saturating_sub(20).max(1)
        } else if elapsed_ms < 2_000 {
            self.block_process_limit.saturating_mul(2)
        } else if elapsed_ms < 5_000 {
            self.block_process_limit + 20
        } else {
            // 5 000–10 000 ms: no change
            self.block_process_limit
        };

        self.block_process_limit = if self.block_process_limit_max > 0 {
            new_limit.min(self.block_process_limit_max)
        } else {
            new_limit
        };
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

        // When we are close to the head, rewind slightly to re-index the
        // last few blocks in case of short reorgs.
        let to = if self.blocks_to_reindex_again > 0 && to >= safe_head {
            to.saturating_sub(self.blocks_to_reindex_again)
        } else {
            to
        };

        // Guard: rewind must not push `to` before `from`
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
    fn test_adaptive_limit_increases_on_fast_scan() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // elapsed < 2 000 ms → limit doubles
        cfg.adjust_limit(1000);
        assert_eq!(cfg.block_process_limit, 200);
    }

    #[test]
    fn test_adaptive_limit_decreases_on_slow_scan() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // elapsed > 30 000 ms → limit halves
        cfg.adjust_limit(35_000);
        assert_eq!(cfg.block_process_limit, 50);
    }

    #[test]
    fn test_adaptive_limit_moderately_fast() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // 2 000 ms ≤ elapsed < 5 000 ms → limit += 20
        cfg.adjust_limit(3_000);
        assert_eq!(cfg.block_process_limit, 120);
    }

    #[test]
    fn test_adaptive_limit_moderately_slow() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            ..Default::default()
        };
        // 10 000 ms < elapsed ≤ 30 000 ms → limit -= 20
        cfg.adjust_limit(20_000);
        assert_eq!(cfg.block_process_limit, 80);
    }

    #[test]
    fn test_adaptive_limit_capped_by_max() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 100,
            block_process_limit_max: 150,
            ..Default::default()
        };
        // elapsed < 2 000 ms → wants 200, but capped at 150
        cfg.adjust_limit(500);
        assert_eq!(cfg.block_process_limit, 150);
    }

    #[test]
    fn test_adaptive_limit_no_change_in_middle_range() {
        let mut cfg = BlockRangeConfig {
            block_process_limit: 500,
            ..Default::default()
        };
        // 5 000–10 000 ms: no change
        cfg.adjust_limit(7_500);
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
}
