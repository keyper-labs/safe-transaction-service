# Indexing Velocity — Sonic Mainnet

## Chain Info
| Property | Value |
|----------|-------|
| Chain | Sonic Mainnet (chain ID 146) |
| RPC | `https://rpc.soniclabs.com` |
| Mode | L2 (event-based, `ETH_L2_NETWORK=true`) |
| Reorg buffer | 200 blocks (`ETH_REORG_BLOCKS=200`) |
| Chain head (at start) | ~64,568,512 |

## Current Configuration (per-indexer batch sizes)
| Indexer | Batch Size | Cron Interval |
|---------|-----------|---------------|
| Proxy Factory | 200,000 blocks | 5 seconds |
| Safe Events | 50,000 blocks | 5 seconds |
| ERC20 Events | 5,000 blocks | 5 seconds |
| Processing | — | 10 seconds |
| Cleanup | — | hourly |

## Indexer Positions (2026-03-07 02:16 UTC, ~130 min into Run 3)

| Indexer | Block Position | Chain Head | Progress | Remaining |
|---------|---------------|------------|----------|-----------|
| Proxy Factory | **64,575,747** | 64,575,747 | **100%** | **CAUGHT UP** |
| Safe Events | 6,870,163 | 64,575,747 | 10.6% | 57,705,584 |
| ERC20 Events (type 0) | 1,995,258 | 64,575,747 | 3.1% | 62,580,489 |

## Observed Velocities

### Run 1 velocities (uniform 50k batch — before fix)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | 50k | ~5s | ~10,000 blk/s | Fast, underutilized |
| Safe Events | 50k | 15–80s | ~1,000–3,300 blk/s | Slowed as log density grew |
| ERC20 Events | 50k | 20s–**7 min** | ~417 blk/s | **Bottleneck**: 111k logs per batch |

### Run 2 velocities (per-indexer batch sizes — after fix)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | 200k | ~5–10s | **~19,000 blk/s** | 11M→26M in 13 min |
| Safe Events | 50k | 40–95s | **~640 blk/s** | 1.9M→2.4M in 13 min, 200-600 logs/batch |
| ERC20 Events | 5k | 20–90s | **~210 blk/s** | 930k→1.1M in 13 min, consistent cycles |

### Run 3 velocities (batch RPC + DB-first lookups for ERC20)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | 200k | ~5–10s | **~19,000 blk/s** | **CAUGHT UP** in ~45 min (36.9M→64.6M) |
| Safe Events | 50k | 35–90s | **~395 blk/s** | 3.9M→5.4M in 62 min, 250-470 logs/batch |
| ERC20 Events | 5k | 25–40s | **~44 blk/s** | 1.6M→1.8M in 62 min, batch insert <1s |

### Run 4 velocities (Phase 8.5 complete — caches + adaptive limits + concurrent logs)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | ∞ (adaptive) | ~0.2s | — | At chain head, limit=u64::MAX |
| Safe Events | ~11,280 (adaptive↓) | 20–25s | **~490 blk/s** | Limit shrinking (> 10s penalty); 12M→16M in 85 min |
| ERC20 Events | ~1,715 (adaptive↓) | 8–18s | **~170 blk/s** | Stabilized in 5-10s zone; 3.3M→4.0M in 85 min |

### Run 6 velocities (tuned thresholds + ERC20 max cap at 10k)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | ∞ (adaptive) | ~0.2s | — | At chain head |
| Safe Events | 25,000 (adaptive↓ from 50k) | 24–61s | **~610 blk/s** | First cycle 50k/135s (halved), then stable at 25k |
| ERC20 Events | 10,000 (capped) | 10–33s | **~385 blk/s** | Ramped 5k→7.5k→10k (cap), stable in sweet spot |

### ETA to Full Sync (updated 17:29 UTC — Run 6, 9 min in)

| Indexer | Blocks Remaining | Velocity (blk/s) | ETA |
|---------|-----------------|-------------------|-----|
| Proxy Factory | 0 | — | **DONE** |
| Safe Events | 44,949,234 | ~610 | **~20.5 hours** |
| ERC20 Events | 59,778,980 | ~385 | **~43 hours** |

**Analysis**: Tuned thresholds + ERC20 max cap restored healthy throughput:
- Safe events: 25k/41s avg = ~610 blk/s (vs Run 4's 490, Run 3's ~925 at 50k fixed)
- ERC20: 10k/26s avg = ~385 blk/s (vs Run 4's 170, Run 3's ~250 at 5k fixed)
- ERC20 cap at 10k prevents the Sonic RPC hang that killed Run 5 when batch grew to 25k
- Safe events still slower than Run 3 (610 vs 925) because adaptive halved 50k→25k on the first 135s cycle
- One 61s safe events cycle triggered another shrink to 18.75k — may need to raise the >60s threshold

**Recommendation**: Raise the "slow" threshold from 10s to 30-60s, or set higher `block_process_limit_max` floors. The caches (8.5B) and concurrent fetching (8.5D) are working, but the aggressive batch shrinking (8.5C) is counterproductive for these indexers.

**Next optimizations to consider**:
1. **Tune adaptive limit thresholds**: Raise the > 10s penalty threshold to 30-60s so batches stay larger
2. Apply batch RPC to Safe Events indexer (same 8.5A pattern)
3. Use a faster/dedicated RPC node — the public Sonic RPC is the bottleneck

## Data Indexed So Far (14:22 UTC)

| Entity | Count |
|--------|-------|
| Safe contracts discovered | 6,544 |
| Ethereum transactions | 31,959 |
| Internal transactions | 25,448 |
| Internal decoded | 11,178 |
| ERC20 transfers | 3,528 |

## Tuning History

| Date | Change | Impact |
|------|--------|--------|
| 2026-03-06 | batch 2,000 → 10,000 | ~5x faster proxy factory |
| 2026-03-06 | batch 10,000 → 50,000 | ~5x faster all indexers |
| 2026-03-06 | cron 60s → 15s → 5s | Reduced idle time between batches |
| 2026-03-06 | Per-indexer batch sizes: ERC20 50k→5k, proxy 50k→200k | ERC20: avoid 111k log spikes; proxy: 4x faster |
| 2026-03-07 | Phase 8.5A: Batch RPC + DB-first lookups for ERC20 indexer | Expected ~30-60x speedup on RPC-bound cycles |
| 2026-03-07 | Bug 10 fix: `SELECT FOR UPDATE` re-check in safe events handler | Prevents duplicate block range processing |
| 2026-03-07 | Phase 8.5B: SafeAddressCache, BlockTimestampCache, ProcessedLogCache | Eliminate redundant DB/RPC queries |
| 2026-03-07 | Phase 8.5C: Adaptive block limits with Redis persistence | Auto-tune batch sizes based on cycle time |
| 2026-03-07 | Phase 8.5D: `get_logs_chunked()` with 20-worker Semaphore concurrency | Parallel log fetching for large address sets |
| 2026-03-07 | Tuned `adjust_limit` thresholds: sweet spot 15-60s (was 5-10s) | Restored Run 3 throughput; safe events ~900 blk/s |
| 2026-03-07 | Added `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000` | Caps ERC20 adaptive growth, prevents Sonic RPC hang on >25k block batches |

## Potential Optimizations (Not Yet Applied)
1. **Parallel batch workers**: Spawn multiple indexer instances scanning non-overlapping block ranges
2. **ERC20 skip-ahead**: Skip block ranges with zero known Safes (requires pre-scan)
3. **Dedicated RPC**: Self-hosted node eliminates rate limits
4. **Batch RPC for Safe Events indexer**: Same pattern as ERC20 8.5A (DB-first + batch RPC)

---

## Progress Log

### Run 1 — 2026-03-06 23:13 UTC (clean DB, Sonic Mainnet)
- **Config**: 50k uniform batch, 5s cron
- **Start block**: 0 (all indexers)
- **Duration**: ~20 min (23:13–23:34 UTC)
- **Final positions**: proxy=11.0M, safe=1.9M, erc20=930k
- **Data**: 743 Safes, 4,432 txs, 4,183 internal txs, 330 ERC20 transfers
- **ERC20 bottleneck confirmed**: cycle times degraded from 20s to 5+ min as log density grew
- **Stopped for**: image rebuild with per-indexer batch sizes (ERC20 50k→5k, proxy 50k→200k)

### Run 2 — 2026-03-06 23:35 UTC (continue from Run 1, new images)
- **Config**: per-indexer batches (proxy=200k, safe=50k, erc20=5k), 5s cron
- **Start positions**: proxy=11.0M, safe=1.9M, erc20=930k
- After 13 min: proxy=26.1M (40.5%), safe=2.4M (3.7%), erc20=1.1M (1.7%)
- 1,552 Safes, 8,529 txs, 7,176 internal txs, 911 ERC20 transfers
- ERC20 fix confirmed: consistent 20-90s cycles, no more 7-min spikes
- Proxy factory 4x faster: ~19k blk/s vs ~5.8k blk/s before
- New bottleneck: Safe Events (~27h ETA) and ERC20 (~84h ETA) — both limited by per-log RPC calls
- **Final positions (00:05 UTC)**: proxy=36.9M (57%), safe=3.9M (6.1%), erc20=1.6M (2.4%)
- **Data**: 4,714 Safes, 18,367 txs, 1,941 ERC20 transfers
- **Stopped for**: Phase 8.5A — Batch RPC + DB-first lookups

### Run 3 — 2026-03-07 00:06 UTC (continue from Run 2, batch RPC images)
- **Config**: same batch sizes + Phase 8.5A (batch RPC + DB-first lookups for ERC20)
- **Start positions**: proxy=36.9M, safe=3.9M, erc20=1.6M
- **Changes**: `call_raw_batch()`, `get_blocks_batch()`, `get_transactions_batch()` in provider.rs; `find_known_blocks()`, `find_known_tx_hashes()` in erc20.rs; removed sequential `upsert_block()` / `upsert_tx()`
- **Result**: Batch RPC confirmed working — insert phase dropped from 20-90s to **<1s**
- ERC20 cycle: ~26s total (25s `eth_getLogs` RPC + <1s batch insert+DB)
- Bottleneck shifted from sequential RPC calls → `eth_getLogs` response size (~10k logs per 5k blocks)
- Could increase ERC20 batch to 10-20k since insert phase is no longer the bottleneck
- **Proxy factory CAUGHT UP at ~00:55 UTC** (~45 min from 36.9M to 64.6M)
- Safe Events: 3.9M→5.4M in 62 min (~395 blk/s) — ETA ~42 hours
- ERC20: 1.6M→1.8M in 62 min (~44 blk/s) — ETA ~16 days (eth_getLogs is the bottleneck now)
- Occasional Sonic RPC transport errors (~4 min gaps), recovered cleanly
- 6,544 Safes discovered, 25,427 txs, 2,534 ERC20 transfers
- **Bug 10 discovered**: Safe events was double-scanning every block range (~01:08–02:00 UTC). Halved effective throughput.
- Double-scanning stopped naturally at ~02:00 UTC. Defensive fix applied (SELECT FOR UPDATE re-check).
- **Updated velocities (02:16 UTC)**: Safe Events ~925 blk/s (ETA ~17h), ERC20 ~192 blk/s (ETA ~3.8 days)
- **Positions (02:16 UTC)**: safe=6.87M (10.6%), erc20=1.995M (3.1%), proxy=CAUGHT UP
- **Data (02:16 UTC)**: 6,544 Safes, 31,959 txs, 25,448 internal txs, 3,528 ERC20 transfers
- **Final positions (13:04 UTC)**: safe=12.02M (18.6%), erc20=3.31M (5.1%), proxy=CAUGHT UP
- **Data (13:04 UTC)**: 6,546 Safes, 96,742 txs, 65,839 internal txs, 48,971 ERC20 transfers
- **Duration**: ~13 hours (00:06–13:04 UTC)
- **Stopped for**: Phase 8.5B/C/D — caches, adaptive limits, concurrent log fetching

### Run 4 — 2026-03-07 13:05 UTC (continue from Run 3, Phase 8.5 complete)
- **Config**: Phase 8.5 complete (8.5A batch RPC + 8.5B caches + 8.5C adaptive limits + 8.5D concurrent log fetching)
- **Start positions**: proxy=CAUGHT UP, safe=12.02M, erc20=3.31M
- **Changes**:
  - 8.5B: SafeAddressCache, BlockTimestampCache, ProcessedLogCache
  - 8.5C: Adaptive block limits with Redis persistence + timing instrumentation
  - 8.5D: `get_logs_chunked()` with Semaphore-bounded concurrency (20 workers, 1000 addr/chunk)
- **Expected impact**: ~130 sequential RPCs → 2-3 batch RPCs per cycle, auto-tuning batch sizes, concurrent log fetching for large address sets. ERC20 ~210→~1500-2000 blk/s
- **Result**: Adaptive limits shrank batches too aggressively (safe 50k→5k, ERC20 5k→1.7k). Throughput **regressed** vs Run 3 fixed batches:
  - Safe events: ~490 blk/s (vs Run 3 ~925 blk/s) — 2x regression
  - ERC20: ~170 blk/s (vs Run 3 ~250 blk/s) — 1.5x regression
- **Root cause**: `adjust_limit` "slow" threshold at 10s was too aggressive for blockchain indexing. Per-cycle overhead is better amortized with larger batches and 15-60s cycles.
- **Final positions (14:30 UTC)**: safe=17.23M (26.7%), erc20=4.37M (6.8%), proxy=CAUGHT UP
- **Data (14:30 UTC)**: 6,546 Safes, 123,909 txs, 80,619 internal txs, 80,723 ERC20 transfers
- **Duration**: ~1.5 hours (13:05–14:30 UTC)
- **Stopped for**: Tune adaptive limit thresholds (sweet spot 15-60s instead of 5-10s)

### Run 5 — 2026-03-07 14:30 UTC (continue from Run 4, tuned adaptive thresholds)
- **Config**: Phase 8.5 + tuned `adjust_limit` thresholds
- **Start positions**: proxy=CAUGHT UP, safe=17.23M, erc20=4.37M
- **Changes**: `block_range.rs` thresholds widened for blockchain indexing:
  - `> 120s → halve` (was > 30s): only shrink on RPC timeout risk
  - `> 60s → shrink 25%` (was > 10s → shrink by 20): much less aggressive
  - `15-60s → no change` (was 5-10s): wider sweet spot matching Run 3 peak throughput
  - `5-15s → grow 50%` (was 2-5s → grow by 20): faster ramp-up with proportional steps
  - `< 5s → double` (was < 2s): faster ramp-up
- **docker-compose.yml**: explicit `ETH_EVENTS_BLOCK_PROCESS_LIMIT=50000`, `ETH_ERC20_BLOCK_PROCESS_LIMIT=5000`, `ETH_PROXY_BLOCK_PROCESS_LIMIT=200000`
- **Expected impact**: Batches should stay near 50k/5k instead of shrinking, restoring Run 3 throughput (~925/~250 blk/s) while benefiting from 8.5B/C/D caches and concurrency
- **Observation**: Safe events stabilized at ~31k blocks/35s = **~900 blk/s** — matching Run 3 peak with caches
- **ERC20 hung**: Adaptive limit grew ERC20 batch to 25k blocks (was 5k start). At 25k blocks `eth_getLogs` returns ~80k Transfer events — Sonic public RPC hangs indefinitely (no error, silent stall for 15+ min)
- **Fix applied**: Added `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX` config var (default 10,000) to cap ERC20 adaptive growth. Also wired `block_process_limit_max` in ERC20 handler to use this separate var instead of the shared `eth_events_block_process_limit_max`
- **docker-compose.yml updated**: `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000`
- **Requires image rebuild** before next run
- **Final positions**: safe=19.42M (30.1%), erc20=4.70M (7.3%), proxy=CAUGHT UP
- **Data**: 6,546 Safes, ~140k txs, ~93k internal txs, ~94k ERC20 transfers
- **Stopped for**: Image rebuild with `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX`

### Run 6 — 2026-03-07 17:20 UTC (continue from Run 5, ERC20 max cap)
- **Config**: Phase 8.5 + tuned thresholds + `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000`
- **Start positions**: proxy=CAUGHT UP, safe=19.42M, erc20=4.70M
- **Changes**:
  - Added `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX` config var (separate from safe events max)
  - ERC20 handler in `indexing.rs` now uses `eth_erc20_block_process_limit_max` (was using shared `eth_events_block_process_limit_max`)
  - docker-compose.yml: `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000`
- **Result**: Both indexers healthy and stable
  - Safe events: 50k first cycle (135s → halved to 25k), then 25k/24-56s avg ~41s = ~610 blk/s
  - ERC20: ramped 5k→7.5k→10k (cap), then 10k/10-33s avg ~26s = ~385 blk/s
  - One safe events cycle hit 61s → limit shrank to 18.75k (>60s threshold)
- **Positions (17:29 UTC, 9 min in)**: safe=19.67M (30.4%), erc20=4.84M (7.5%), proxy=CAUGHT UP
- **Data (17:29 UTC)**: 6,546 Safes, 142,155 txs, 93,983 internal txs, 96,021 ERC20 transfers
- **ETA**: safe ~20.5h, erc20 ~43h (optimistic — see RPC hangs below)
- **RPC hangs discovered (21:10 UTC, 3h50m in)**:
  - Sonic public RPC intermittently hangs for **30–64 minutes**: gaps at 17:39→18:04 (24m), 18:04→19:08 (64m), 19:08→20:03 (55m), 20:08→20:26 (18m), 20:27→20:55 (28m)
  - 67 safe events cycles × ~30s avg = ~33 min of real work in 234 min total — **86% time lost to RPC hangs**
  - Per-cycle throughput is healthy: 15k blocks/20s = ~750 blk/s when active
  - Effective throughput: 890k blocks / 234 min = **~63 blk/s** (dragged down by hangs)
  - Safe events adaptive limit shrank 25k→18.7k→15k→10k→5.2k during slow RPC cycles, then recovering
  - Root cause: Sonic public RPC (`rpc.soniclabs.com`) rate-limits or drops connections under sustained load
  - **Fix**: Dedicated/self-hosted Sonic RPC node is required for production indexing
- **Updated positions (21:14 UTC)**: safe=20.33M (31.5%), erc20=5.28M (8.2%), proxy=CAUGHT UP
- **Data (21:14 UTC)**: 6,548 Safes, 157,126 txs, 100,930 internal txs, 114,388 ERC20 transfers
- **Revised ETAs**: At effective ~63/~42 blk/s: safe ~**8 days**, erc20 ~**16 days** (with RPC hangs)
