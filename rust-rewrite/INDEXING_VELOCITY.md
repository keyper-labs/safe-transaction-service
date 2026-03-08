# Indexing Velocity — Sonic Mainnet

## Chain Info
| Property | Value |
|----------|-------|
| Chain | Sonic Mainnet (chain ID 146) |
| RPC (current) | QuikNode dedicated (`winter-warmhearted-aura.sonic-mainnet.quiknode.pro`) |
| RPC (previous) | `https://rpc.soniclabs.com` (public, Runs 1–6) |
| Mode | L2 (event-based, `ETH_L2_NETWORK=true`) |
| Reorg buffer | 200 blocks (`ETH_REORG_BLOCKS=200`) |
| Chain head (at start) | ~64,568,512 |

## Current Configuration (per-indexer batch sizes)
| Indexer | Batch Size | Max | Cron Interval |
|---------|-----------|-----|---------------|
| Proxy Factory | 200,000 blocks | — | 5 seconds |
| Safe Events | 3,000 blocks (adaptive) | 10,000 | 5 seconds |
| ERC20 Events | 5,000 blocks (adaptive) | 10,000 | 5 seconds |
| Processing | — | — | 10 seconds |
| Cleanup | — | — | hourly |

## Indexer Positions (2026-03-08 01:40 UTC — Run 9, multisig indexing enabled)

| Indexer | Block Position | Chain Head | Progress | Remaining |
|---------|---------------|------------|----------|-----------|
| Proxy Factory | **64,660,000+** | ~64,660,000 | **100%** | **CAUGHT UP** |
| Safe Events | ~22,435,000 | ~64,660,000 | ~34.7% | ~42,225,000 |
| ERC20 Events (type 0) | ~8,558,000 | ~64,660,000 | ~13.2% | ~56,102,000 |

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

### Run 7 velocities (QuikNode RPC — before timeout fix)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | ∞ (adaptive) | ~0.3s | — | At chain head |
| Safe Events | 3,000 → 10,000 (adaptive) | 12s (first cycle) | **~810 blk/s** | 10k/12s first cycle, then hung at 15k (no timeout) |
| ERC20 Events | 5,000 → 10,000 (capped) | 5–30s | **~400 blk/s** | Ramped to 10k quickly, stable 10k/22s avg |

### Run 8 velocities (QuikNode + 120s timeout + chunk=500 + concurrency=5)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | ∞ (adaptive) | ~0.2s | — | At chain head |
| Safe Events | 3,000 → 10,000 (adaptive) | 3.9–37.7s (avg ~15s) | **~550–685 blk/s** | Ramped 3k→6k→9k→10k (capped). Stable at 10k, one 37.7s outlier |
| ERC20 Events | 10,000 (capped) | 21–27s (avg ~25s) | **~400 blk/s** | Consistent cycles, no hangs |

### Run 9 velocities (multisig indexing enabled)

| Indexer | Batch | Cycle Time | Throughput | Notes |
|---------|-------|-----------|------------|-------|
| Proxy Factory | ∞ (adaptive) | ~0.2s | — | At chain head |
| Safe Events | ~5,695 (adaptive) | 23–35s | **~200–250 blk/s** | Slower due to MultisigTransaction + confirmation inserts per execTransaction |
| ERC20 Events | 10,000 (capped) | 24–30s (avg ~25s) | **~400 blk/s** | Unchanged, consistent |

### ETA to Full Sync (updated 01:40 UTC — Run 9)

| Indexer | Blocks Remaining | Velocity (blk/s) | ETA |
|---------|-----------------|-------------------|-----|
| Proxy Factory | 0 | — | **DONE** |
| Safe Events | ~42,225,000 | ~225 | **~52 hours** |
| ERC20 Events | ~56,102,000 | ~400 | **~39 hours** |

**Analysis — Run 8 (timeout fix working)**:
- **120s request timeout resolved the infinite hang problem**. All cycles complete, no more silent stalls.
- **Stale Redis locks** blocked ERC20 and safe events on startup — needed manual `DEL` to clear. Lock TTL was ~15 min, survived container restart because Redis volume was added.
- Safe events adaptive limit was persisted at 15k (from Run 7b hang) — reset to 3k manually in Redis.
- Safe events ramped smoothly 3k→6k→9k→10k (capped at max), avg ~15s/cycle = ~600 blk/s.
- One safe events outlier at 37.7s (147 logs) — likely dense block range. Still completed (timeout = 120s).
- ERC20 stable at 10k/25s = ~400 blk/s — same as Run 7, confirming QuikNode is reliable.
- **Key fix**: `reqwest::Client::builder().timeout(120s)` prevents infinite hangs from RPC.
- **Key fix**: Reduced safe events chunk size 500 + concurrency 5 keeps per-request payload manageable.

**Analysis — Run 8b (multisig indexing)**:
- MultisigTransaction + MultisigConfirmation now indexed from on-chain `execTransaction` events.
- For each `execTransaction`, the tx_processor: (1) looks up Safe version from master copy, (2) builds `SafeTx` from decoded args, (3) computes EIP-712 `safe_tx_hash`, (4) upserts `MultisigTransaction`, (5) parses signatures → `MultisigConfirmation` rows.
- Safe events throughput dropped ~2.5x (600→225 blk/s) due to extra DB work per execTransaction.
- ERC20 throughput unaffected (still ~400 blk/s).
- ~77% of decoded txs are `execTransaction` (17.6k) or `execTransactionFromModule` (29.7k). Only `execTransaction` creates multisig rows (matches Python behavior — `execTransactionFromModule` is skipped).
- Docker layer cache bug: `COPY . .` triggered rebuild but cargo incremental compilation reused stale artifacts. `--no-cache` required.

**Key finding — Safe Events RPC scaling problem**:
The safe events indexer passes **all 6,548 Safe addresses** to `eth_getLogs` (via `get_logs_chunked`).
As more Safes are discovered, each indexer cycle generates larger RPC requests.
This is the fundamental bottleneck — both public and paid RPCs struggle with it.
Possible solutions:
1. Reduce chunk size further (200 or 100 addresses per call)
2. Add sequential fallback: if concurrent chunks fail, try one-at-a-time
3. Filter server-side by topic only (not address), then client-side filter by Safe address
4. Use WebSocket subscriptions instead of polling `eth_getLogs`

**Next optimizations to consider**:
1. ~~Tune adaptive limit thresholds~~ ✅ Done (Run 5)
2. ~~Use a faster/dedicated RPC node~~ ✅ Done (Run 7, QuikNode)
3. ~~Fix safe events RPC scaling~~ ✅ Done (Run 8 — timeout + chunk 500 + concurrency 5)
4. ~~Add Redis volume for persistence~~ ✅ Done (Run 7b)
5. Apply batch RPC to Safe Events indexer (same 8.5A pattern for block/tx lookups)
6. **Graceful lock cleanup on shutdown** — currently locks can survive container restarts (TTL ~15 min)

## Data Indexed So Far (01:40 UTC, 2026-03-08)

| Entity | Count |
|--------|-------|
| Safe contracts discovered | 6,548 |
| Ethereum transactions | 188,183 |
| Internal transactions | 132,412 |
| Internal transactions decoded | 50,811 |
| **Multisig transactions** | **13,488** |
| **Multisig confirmations** | **23,248** |
| ERC20 transfers | 139,580 |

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
| 2026-03-07 | Switched RPC to QuikNode dedicated endpoint | Eliminated Sonic public RPC rate-limit hangs; ERC20 now stable |
| 2026-03-07 | Lowered safe events batch 50k→3k, max cap 10k | Prevents RPC hang with 6.5k addresses × large block range |
| 2026-03-07 | Added Redis volume for persistence | Adaptive limits survive container restarts |
| 2026-03-07 | Added 120s request timeout to `RpcClient` | Prevents infinite hangs when RPC doesn't respond |
| 2026-03-07 | Safe events chunk size 1000→500, concurrency 20→5 | Smaller per-request payload, less RPC pressure |
| 2026-03-07 | Cleared stale Redis locks on startup (`DEL locks:tasks:*`) | Unblocked ERC20+reorg jobs after container restart |
| 2026-03-07 | Reset safe events adaptive limit from 15k→3k in Redis | Prevented immediate hang from persisted high limit |
| 2026-03-08 | Enabled MultisigTransaction + MultisigConfirmation indexing | `insert_multisig_tx()` in tx_processor for `execTransaction` events |
| 2026-03-08 | Reprocessed 17,612 `execTransaction` decoded txs | Backfilled 13,488 multisig txs + 23,248 confirmations |

## Potential Optimizations (Not Yet Applied)
1. **Parallel batch workers**: Spawn multiple indexer instances scanning non-overlapping block ranges
2. **ERC20 skip-ahead**: Skip block ranges with zero known Safes (requires pre-scan)
3. **Batch RPC for Safe Events indexer**: Same pattern as ERC20 8.5A (DB-first + batch RPC)
4. **Topic-only filtering**: Don't pass addresses to `eth_getLogs`, filter client-side instead (avoids address scaling problem)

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
- **Stopped for**: Switch to QuikNode dedicated RPC

### Run 7 — 2026-03-07 21:20 UTC (QuikNode RPC, first attempt)
- **Config**: QuikNode RPC + safe events 10k batch (redis-saved limit lost, no volume)
- **Start positions**: proxy=CAUGHT UP, safe=20.49M, erc20=5.35M
- **Changes**:
  - Switched `ETHEREUM_NODE_URL` to QuikNode dedicated endpoint
  - docker-compose.yml: `ETH_EVENTS_BLOCK_PROCESS_LIMIT=10000`
- **Result**: Safe events first cycle 10k/12s = **810 blk/s** — fast! But second cycle (15k, adaptive growth) **hung for 37+ minutes**
- ERC20 healthy at 10k/22s = ~400 blk/s throughout
- **Root cause**: `eth_getLogs` with 6,548 addresses hangs on both public and paid RPCs when batch too large
- No request timeout in `reqwest::Client` → infinite hang (no error, no timeout, silent stall)
- Redis had no volume → adaptive limits lost on restart, defaulted back to 10k/50k
- **Stopped at 21:29 UTC** (9 min) — safe events hung, ERC20 at 5.44M

### Run 7b — 2026-03-07 22:08 UTC (QuikNode + safe events limit lowered)
- **Config**: QuikNode + `ETH_EVENTS_BLOCK_PROCESS_LIMIT=3000`, `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX=10000`
- **Start positions**: proxy=CAUGHT UP, safe=20.49M, erc20=5.47M
- **Changes**: Lower safe events default batch to 3k, cap at 10k
- **Result**: Safe events first cycle (3k) completed, then adaptive grew to ~15k and **hung again** (same issue)
- ERC20 continued healthy
- **Root cause confirmed**: issue is address count (6,548), not block count. Even 3k blocks × 13 chunks of 500 addresses still overwhelms QuikNode when sent concurrently
- **Stopped for**: Code fix — add 120s request timeout + reduce chunk size 1000→500 + reduce concurrency 20→5
- **Code changes applied** (requires image rebuild):
  - `provider.rs`: `reqwest::Client::builder().timeout(120s)` — prevents infinite hangs
  - `safe_events.rs`: chunk size 1000→500, max concurrent 20→5 — reduces RPC pressure
  - `docker-compose.yml`: Redis volume added for adaptive limit persistence

### Run 8 — 2026-03-07 22:31 UTC (QuikNode + timeout fix + reduced concurrency)
- **Config**: QuikNode + 120s request timeout + chunk=500 + concurrency=5 + `ETH_EVENTS_BLOCK_PROCESS_LIMIT=3000` (max 10k)
- **Start positions**: proxy=CAUGHT UP, safe=20.50M, erc20=6.12M
- **Changes**:
  - `provider.rs`: `reqwest::Client::builder().timeout(Duration::from_secs(120))`
  - `safe_events.rs`: chunk size 1000→500, max concurrent 20→5
  - Redis volume added for adaptive limit persistence
- **Startup issue**: Safe events and ERC20 indexers were **silently blocked by stale Redis locks** (`locks:tasks:index_erc20_events`, `locks:tasks:check_reorgs`) from previous container. Only proxy factory and processing ran for ~4 minutes.
  - Fix: `redis-cli DEL locks:tasks:index_erc20_events locks:tasks:check_reorgs`
  - Safe events adaptive limit was persisted at 15k (from Run 7b hang) — reset to 3k: `redis-cli SET indexer:adaptive_limit:safe_events 3000 EX 86400`
- **Result**: Both indexers now running smoothly, **no more infinite hangs**
  - Safe events: ramped 3k(3.9s)→6k(9.4s)→9k(13.3s)→10k(15.0s, capped). Avg ~15s/cycle = **~600 blk/s**
  - One outlier at 37.7s (147 logs in dense range) — still completed fine with 120s timeout
  - ERC20: stable at 10k/25s = **~400 blk/s**
- **Positions (22:38 UTC, 7 min in)**: safe=20.56M (31.8%), erc20=6.16M (9.5%), proxy=CAUGHT UP
- **ETA**: safe ~20h, erc20 ~41h
- **Key learnings**:
  1. **120s request timeout is essential** — prevents infinite RPC hangs
  2. **Redis locks survive container restarts** — need graceful cleanup on shutdown or shorter TTLs
  3. **Adaptive limits persisted at bad values** — need to cap at `block_process_limit_max` on load

### Run 8b — 2026-03-08 01:36 UTC (multisig indexing enabled)
- **Config**: Same as Run 8 + MultisigTransaction/MultisigConfirmation insert in tx_processor
- **Start positions**: proxy=CAUGHT UP, safe=22.39M, erc20=8.48M
- **Changes**:
  - `tx_processor.rs`: `insert_multisig_tx()` — on `execTransaction`, builds `SafeTx`, computes EIP-712 `safe_tx_hash`, inserts `MultisigTransaction` (upsert on hash) + `MultisigConfirmation` rows from parsed signatures
  - Previous image was missing this code (Docker layer cache served stale `cargo build`; fixed with `--no-cache`)
- **Backfill**: Reset 17,612 already-processed `execTransaction` rows (`UPDATE ... SET processed = false`), reprocessed in ~15s
  - Created 13,488 MultisigTransaction rows + 23,248 MultisigConfirmation rows
  - Difference (17,612 vs 13,488) due to upsert deduplication on `safe_tx_hash`
- **Impact on velocity**: Safe events throughput dropped from ~600 blk/s to ~225 blk/s due to additional DB inserts per `execTransaction` (multisig tx + confirmations + version lookup)
- **Positions (01:40 UTC)**: safe=22.43M (34.7%), erc20=8.56M (13.2%), proxy=CAUGHT UP
- **Data (01:40 UTC)**: 6,548 Safes, 188,183 txs, 132,412 internal txs, 50,811 decoded txs, 13,488 multisig txs, 23,248 confirmations, 139,580 ERC20 transfers
- **ETA**: safe ~52h, erc20 ~39h
- **Key finding**: Docker build cache can serve stale `cargo build` layers even when source files change — use `docker compose build --no-cache` after significant code changes
