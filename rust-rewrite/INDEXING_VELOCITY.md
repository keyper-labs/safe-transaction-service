# Indexing Velocity — Sonic Mainnet

## Chain Info
| Property | Value |
|----------|-------|
| Chain | Sonic Mainnet (chain ID 146) |
| Mode | L2 (event-based, `ETH_L2_NETWORK=true`) |
| Reorg buffer | 200 blocks (`ETH_REORG_BLOCKS=200`) |
| Chain head (at start) | ~64,753,124 |

## RPC Endpoints (Run 11 — multi-endpoint round-robin)
| # | Provider | URL | `eth_getLogs` Range Limit | Notes |
|---|----------|-----|--------------------------|-------|
| 0 | QuikNode (dedicated) | `winter-warmhearted-aura.sonic-mainnet.quiknode.pro` | **10,000 blocks** | Also 50 req/s rate limit |
| 1 | Sentio (public) | `rpc.sentio.xyz/sonic-mainnet` | **No limit observed** | Replaced dRPC in v0.1.4 |
| 2 | Sonic Labs (public) | `rpc.soniclabs.com` | **No limit observed** | |
| 3 | Chainstack (public) | `sonic-mainnet.core.chainstack.com` | **10,000 blocks** | |

Requests are distributed across all 4 endpoints via atomic round-robin counter. Each `eth_getLogs` or `trace_filter` call goes to the next URL in rotation.

### RPC Endpoint History
| Date | Change | Reason |
|------|--------|--------|
| 03-09 | Added QuikNode + dRPC + Sonic Labs | Initial multi-RPC setup |
| 03-09 | Added Chainstack as 4th endpoint | More redundancy |
| 03-10 | **Replaced dRPC with Sentio** | dRPC free tier rejects batch requests >3 items, caused ~25% ERC20 skip rate |

### RPC `eth_getLogs` Range Limits
QuikNode and Chainstack enforce a **hard 10,000-block range limit** on `eth_getLogs` calls. Requests exceeding this range are rejected with:
- QuikNode: `{"code":-32614,"message":"eth_getLogs is limited to a 10,000 range"}`
- Chainstack: `{"code":-32602,"message":"Block range limit exceeded"}`

This constrains `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX` to 10,000 when these endpoints are in the rotation. The adaptive system correctly handles rejections (halves the limit and retries), but the constant grow→reject→halve oscillation wastes ~50% of cycles when the limit exceeds 10k.

**Future Improvement: Block-Range Chunking** (see below)

## Sharding Configuration (Phase 10, current: Run 10c)
| Property | Value |
|----------|-------|
| Total shards | **2** (reduced from 4 — public RPCs can't handle 16 concurrent queries) |
| Workers | 2 (`worker-0`, `worker-1`) |
| Shard assignment | `WORKER_SHARD_ID` env var (0–1) |
| Block range per shard | `chain_head / total_shards` (~32.4M blocks each) |
| Execution model | **Dedicated `tokio::spawn` loops** per indexer (not apalis cron) |
| Initial batch cap | `SHARD_INITIAL_BATCH=5000` (env-configurable) |
| Adaptive limits | Configurable via `SHARD_ADAPTIVE_*_MS` env vars; persisted to Redis |

### DB Schema Change for Sharding
Only `history_indexingstatus` was modified (migration `20240107_sharding.sql`):
- Added `shard_id INTEGER NOT NULL DEFAULT 0` column
- Primary key changed from `(indexing_type)` to composite unique `(indexing_type, shard_id)`
- Each shard maintains its own block cursor per indexing type
- **No other tables changed** — all shards insert into the same data tables with existing unique indexes for dedup

## Current Configuration (per-indexer batch sizes)
| Indexer | Batch Size | Max | Cron Interval |
|---------|-----------|-----|---------------|
| Proxy Factory | 200,000 blocks (adaptive) | — | 5 seconds |
| Safe Events | 3,000 blocks (adaptive) | 10,000 | 5 seconds |
| ERC20 Events | 5,000 blocks (adaptive) | 10,000 | 5 seconds |
| Processing | — | — | 10 seconds |
| Cleanup | — | — | hourly |

---

## Run 10 — 2026-03-09 (sharded parallel indexing, iterative tuning)

### Run 10a — 15:06 UTC (4 shards, 3 RPCs, initial attempt)
- **Config**: 4 shards, 3 RPC endpoints, `SHARD_INITIAL_BATCH=100`
- **Problem**: Adaptive limits grew too slowly (100→1707 blocks). Shards 0/1/3 monopolized by proxy factory. ERC20 at dense blocks did ~51 blk/s per shard.
- **Root cause**: Initial batch of 100 was too conservative; adaptive sweet spot (15-60s) prevented growth.

### Run 10b — 15:35 UTC (raised batch, configurable thresholds)
- **Config**: 4 shards, `SHARD_INITIAL_BATCH=5000`, adaptive thresholds as env vars
- **Result**: Safe events exploded to **4,750 blk/s aggregate** (21x Run 9). But ERC20 was completely starved — apalis cron serialized handlers, and safe_events monopolized all workers.
- **Root cause**: Apalis cron workers are cooperative, not preemptive. Fast safe_events cycles (5-10s each) never yield to ERC20.

### Run 10c — 16:02 UTC (tokio::spawn, 2 shards, staggered starts)
**Key architectural change**: Moved 3 core indexers from apalis cron to dedicated `tokio::spawn` loops. Each indexer runs in its own tokio task, guaranteeing true parallel execution.

- **Config**: 2 shards (reduced — 3 public RPCs can't handle 4×3=12 concurrent queries), `ETH_ERC20_BLOCK_PROCESS_LIMIT=200`, staggered starts (0s/2s/4s)
- **Execution model**: `spawn_indexing_tasks()` creates independent tokio tasks for safe_events, erc20, proxy_factory. Apalis monitors only non-indexing jobs (cleanup, tokens, reorg checks).
- **Result**: **Both safe_events AND erc20 running in parallel on both shards.**

### Observed Velocities — Run 10c (2-shard, tokio::spawn)

| Indexer | Shard 0 (sparse) | Shard 1 (dense, 32M+) | Aggregate | vs Run 9 |
|---------|-----------------|----------------------|-----------|----------|
| Safe Events | 1,500 blk/s | 750 blk/s | **2,250 blk/s** | **10x** |
| ERC20 Events | 1,416 blk/s | 48 blk/s | **1,465 blk/s** | **3.7x** |
| **Combined** | — | — | **3,715 blk/s** | — |

### ETA Estimates (Run 10c, 2 shards)

| Indexer | Total Blocks | Aggregate Velocity | ETA |
|---------|-------------|-------------------|-----|
| Safe Events | ~64.7M | ~2,250 blk/s | **~8 hours** |
| ERC20 Events | ~64.7M | ~1,465 blk/s | **~12 hours** |

### Key Findings — Run 10

1. **Apalis cron serializes handlers**: When safe_events runs every 5s and takes 5-10s, ERC20 never gets a turn. Fix: dedicated `tokio::spawn` loops.
2. **Public RPCs limit concurrent queries**: 4 shards × 3 indexers = 12 concurrent `eth_getLogs` overwhelms 3 public endpoints. Fix: reduce to 2 shards (6 concurrent queries).
3. **dRPC free tier has hard limits**: `"Request timeout on the free tier"` and `"ranges over 10000 blocks are not supported on freetier"`. SonicLabs also limits to 10k block ranges.
4. **Dense blocks need small ERC20 batches**: At block 32M+, even 200-block batches take 8-14s due to Transfer event volume. Adaptive limits grow appropriately.
5. **Staggered starts prevent RPC stampede**: 2s offset between indexer starts avoids all handlers hitting RPC simultaneously.

---

## Historical Runs (Runs 1–9, single-worker)

### Velocity Summary Across All Runs

| Run | Date | RPC | Workers | Proxy Factory | Safe Events | ERC20 Events |
|-----|------|-----|---------|--------------|-------------|--------------|
| 1 | 03-06 23:13 | Sonic public | 1 | ~10k blk/s | ~1k–3.3k blk/s | ~417 blk/s |
| 2 | 03-06 23:35 | Sonic public | 1 | ~19k blk/s | ~640 blk/s | ~210 blk/s |
| 3 | 03-07 00:06 | Sonic public | 1 | ~19k blk/s | ~395 blk/s | ~44 blk/s |
| 4 | 03-07 13:05 | Sonic public | 1 | CAUGHT UP | ~490 blk/s | ~170 blk/s |
| 5 | 03-07 14:30 | Sonic public | 1 | CAUGHT UP | ~900 blk/s | — (hung) |
| 6 | 03-07 17:20 | Sonic public | 1 | CAUGHT UP | ~610 blk/s | ~385 blk/s |
| 7 | 03-07 21:20 | QuikNode | 1 | CAUGHT UP | ~810 blk/s (then hung) | ~400 blk/s |
| 8 | 03-07 22:31 | QuikNode | 1 | CAUGHT UP | ~600 blk/s | ~400 blk/s |
| 9 | 03-08 01:36 | QuikNode | 1 | CAUGHT UP | ~225 blk/s | ~400 blk/s |
| **10** | **03-09 15:06** | **3 RPCs** | **4** | **~120k blk/s** | **TBD** | **~51 blk/s/shard** |

### Run 1 — 2026-03-06 23:13 UTC (clean DB, Sonic Mainnet)
- **Config**: 50k uniform batch, 5s cron, single worker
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
- **Final positions (00:05 UTC)**: proxy=36.9M (57%), safe=3.9M (6.1%), erc20=1.6M (2.4%)
- **Stopped for**: Phase 8.5A — Batch RPC + DB-first lookups

### Run 3 — 2026-03-07 00:06 UTC (continue from Run 2, batch RPC images)
- **Config**: same batch sizes + Phase 8.5A (batch RPC + DB-first lookups for ERC20)
- **Start positions**: proxy=36.9M, safe=3.9M, erc20=1.6M
- **Result**: Batch RPC confirmed working — insert phase dropped from 20-90s to **<1s**
- **Proxy factory CAUGHT UP at ~00:55 UTC** (~45 min from 36.9M to 64.6M)
- **Final positions (13:04 UTC)**: safe=12.02M (18.6%), erc20=3.31M (5.1%), proxy=CAUGHT UP
- **Duration**: ~13 hours (00:06–13:04 UTC)
- **Stopped for**: Phase 8.5B/C/D — caches, adaptive limits, concurrent log fetching

### Run 4 — 2026-03-07 13:05 UTC (Phase 8.5 complete)
- **Config**: Phase 8.5 complete (caches + adaptive limits + concurrent log fetching)
- **Start positions**: proxy=CAUGHT UP, safe=12.02M, erc20=3.31M
- **Result**: Adaptive limits shrank batches too aggressively — throughput regressed vs Run 3
- **Final positions (14:30 UTC)**: safe=17.23M (26.7%), erc20=4.37M (6.8%)
- **Stopped for**: Tune adaptive limit thresholds (sweet spot 15-60s instead of 5-10s)

### Run 5 — 2026-03-07 14:30 UTC (tuned adaptive thresholds)
- **Config**: Phase 8.5 + widened adaptive thresholds
- **ERC20 hung**: Adaptive limit grew batch to 25k → Sonic public RPC hung indefinitely
- **Fix**: Added `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000` config cap
- **Stopped for**: Image rebuild with ERC20 max cap

### Run 6 — 2026-03-07 17:20 UTC (ERC20 max cap)
- **Config**: Phase 8.5 + tuned thresholds + `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000`
- **Result**: Both indexers stable; safe ~610 blk/s, ERC20 ~385 blk/s
- **RPC hangs discovered**: Sonic public RPC intermittently hung for 30-64 min — 86% time lost
- **Stopped for**: Switch to QuikNode dedicated RPC

### Run 7 — 2026-03-07 21:20 UTC (QuikNode RPC, first attempt)
- **Config**: QuikNode RPC + safe events 10k batch
- **Result**: First cycle fast (810 blk/s), second cycle hung at 15k batch (no request timeout)
- **Root cause**: No request timeout in reqwest → infinite hang
- **Stopped for**: Add 120s timeout + reduce chunk size/concurrency

### Run 8 — 2026-03-07 22:31 UTC (QuikNode + timeout fix)
- **Config**: QuikNode + 120s timeout + chunk=500 + concurrency=5
- **Result**: **No more infinite hangs**. Safe events ~600 blk/s, ERC20 ~400 blk/s
- **Key fixes**: 120s request timeout, smaller chunks, Redis volume for persistence
- **Stale Redis locks** blocked indexers on startup — needed manual `DEL`

### Run 9 — 2026-03-08 01:36 UTC (multisig indexing enabled)
- **Config**: Same as Run 8 + MultisigTransaction/Confirmation insert
- **Result**: Safe events dropped to ~225 blk/s (extra DB work per execTransaction)
- **Data**: 6,548 Safes, 188k txs, 13,488 multisig txs, 23,248 confirmations
- **ETA at stop**: safe ~52h, erc20 ~39h

---

## Tuning History

| Date | Change | Impact |
|------|--------|--------|
| 03-06 | batch 2k → 50k | ~5x faster proxy factory |
| 03-06 | Per-indexer batches: ERC20 50k→5k, proxy 50k→200k | ERC20: avoid log spikes; proxy: 4x faster |
| 03-07 | Phase 8.5A: Batch RPC + DB-first lookups for ERC20 | Insert phase 20-90s → <1s |
| 03-07 | Phase 8.5B: SafeAddressCache, BlockTimestampCache, ProcessedLogCache | Eliminate redundant queries |
| 03-07 | Phase 8.5C: Adaptive block limits with Redis persistence | Auto-tune batch sizes |
| 03-07 | Phase 8.5D: `get_logs_chunked()` with 20-worker concurrency | Parallel log fetching |
| 03-07 | Tuned `adjust_limit` thresholds: sweet spot 15-60s | Restored Run 3 throughput |
| 03-07 | `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX=10000` | Caps ERC20 adaptive growth |
| 03-07 | Switched to QuikNode dedicated RPC | Eliminated public RPC rate-limit hangs |
| 03-07 | 120s request timeout in RpcClient | Prevents infinite RPC hangs |
| 03-07 | Safe events chunk 1000→500, concurrency 20→5 | Reduced RPC pressure |
| 03-08 | MultisigTransaction indexing enabled | 13,488 multisig txs + 23,248 confirmations |
| **03-09** | **Phase 10: 4-shard parallel indexing** | **4 workers scanning disjoint block ranges** |
| **03-09** | **SHARD_INITIAL_BATCH=100** | **Prevents eth_getLogs hang on dense mid-chain blocks** |
| **03-09** | **3-endpoint RPC round-robin** | **Distributes RPC load across QuikNode + dRPC + Sonic Labs** |
| **03-10** | **v0.1.4: Heartbeat locks + LockRegistry** | **Locks expire in ≤30s on crash (was 900s). Graceful shutdown releases all locks.** |
| **03-10** | **Replaced dRPC with Sentio** | **dRPC rejected batch requests >3 items, causing ~25% ERC20 skip rate** |
| **03-10** | **ERC20 FK guard (`available_tx_hashes`)** | **Zero FK violations — was dropping ~60% of inserts** |
| **03-10** | **Raised max to 50k (no-limit RPCs only)** | **Safe Events 1.5x faster. ERC20 stable at 10k.** |
| **03-10** | **Memory limit 1Gi → 2Gi** | **Fixed OOMKilled at dense ERC20 regions (~block 20M)** |
| **03-10** | **v0.1.5: Global lock for `check_reorgs`** | **Fixed 52 deadlocks — was using shard-specific lock on global tables (BUG-1)** |
| **03-10** | **v0.1.6: Work-stealing for idle shards** | **When a shard finishes, it helps the behind shard — eliminates 50% idle waste (BUG-5)** |
| **03-10** | **v0.1.9: Switch to jemalloc allocator** | **Worker-1 RSS 1,436 MB → ~400-500 MB expected. Fixes glibc malloc arena fragmentation (BUG-6)** |

## Key Lessons Learned

1. **Dense mid-chain blocks kill cold starts**: A 5000-block `eth_getLogs` at block 16M on Sonic hangs indefinitely. Starting at 100 blocks and letting adaptive limits grow is essential.
2. **Request timeouts are non-negotiable**: Without a 120s timeout, RPC calls hang forever with no error.
3. **Redis locks survive container restarts**: Fixed in v0.1.4 with heartbeat pattern (30s TTL + 10s renewal) and graceful shutdown cleanup via `LockRegistry`. Previously: 900s static TTL left stale locks for 15 minutes after container kills.
4. **Adaptive limits must calibrate from actual batch size**: If config says 5000 but you scan 100, `adjust_limit()` must use 100 as the base. Otherwise it jumps to 10,000 on the second scan and hangs.
5. **Public RPCs rate-limit under sustained load**: Sonic Labs RPC lost 86% of time to hangs in Run 6.
6. **Multi-RPC round-robin is simple and effective**: Comma-separated URLs, atomic counter, zero coordination overhead.
7. **dRPC free tier rejects batches >3 items**: Caused ~25% of ERC20 inserts to be skipped (entire sub-batches of 40 tx hashes rejected). Replaced with Sentio in v0.1.4.
8. **RPC `eth_getLogs` range limits vary by provider**: QuikNode and Chainstack enforce 10k-block max; Sentio and Sonic Labs have no observed limit. The `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX` must be set to match the strictest RPC in the rotation.
9. **Safe Events are sparse, ERC20 Events are dense**: Safe events process 10k blocks in 2-5s (mostly in the "DOUBLE" zone); ERC20 takes 20-40s for the same range. Different indexers have fundamentally different throughput profiles.
10. **`check_reorgs` deadlocks when multiple workers run concurrently**: See "Known Bugs" section below for root cause and fix.
11. **Replica count must match `TOTAL_SHARDS`**: Workers with shard IDs outside the valid range [0, TOTAL_SHARDS-1] create stale DB rows and waste resources. Always keep StatefulSet replicas == TOTAL_SHARDS.
12. **OOMKilled at 1Gi with dense ERC20 regions**: Worker-0 hit 1Gi memory limit around block 20M due to large ERC20 Transfer log batches. Fixed by increasing to 2Gi.
13. **Static shard boundaries cause imbalance**: Equal block-count split ≠ equal work. Early blocks are much denser with ERC20 events, so shard 0 takes 2-3x longer than shard 1. Work-stealing (v0.1.6) allows idle shards to help, but density-aware initial splits would be better long-term.
14. **glibc malloc fragments badly under churn**: Work-stealing creates heavy alloc/free churn (large RPC response buffers). glibc accumulates 128 MB arena slabs that are never returned to the OS, causing 2.4x memory bloat. Always use jemalloc or mimalloc for Rust services with concurrent workloads.

---

## Known Bugs (Production)

### BUG-1: `check_reorgs` Deadlocks — FIXED in v0.1.5

**Severity**: High — caused error logs and failed reorg checks, but self-recovered on next cycle.

**Status**: **Fixed in v0.1.5** (global lock). Deployed 2026-03-10 14:10 UTC. Zero deadlocks after fix.

**Symptoms**: 52 deadlock errors in Loki logs across 3 workers (W0: 12, W1: 15, W2: 25), all from `check_reorgs: failed error=Database error`. Occurred every ~2 minutes for 2.5 hours (05:51–08:23 UTC).

**Root Cause**: The distributed lock for `check_reorgs` used a **shard-specific** name:
```rust
// indexing.rs:493 (BEFORE — BUG)
let lock_name = sharded_lock_name("check_reorgs", shard_id, total_shards);
// → "check_reorgs:shard_0", "check_reorgs:shard_1", "check_reorgs:shard_2"
```

But `check_reorgs` SQL operates on **global tables** (not shard-specific):
```sql
-- reorg.rs:48-50 — Step 1: Bulk-confirm old blocks (ALL blocks, not shard-filtered)
UPDATE history_ethereumblock SET confirmed = true
WHERE confirmed = false AND number <= $1

-- reorg.rs:67-69 — Step 2: Fetch unconfirmed blocks (ALL blocks)
SELECT number, block_hash FROM history_ethereumblock
WHERE confirmed = false ORDER BY number

-- reorg.rs:192-193 — Recovery: CASCADE delete (ALL blocks above reorg point)
DELETE FROM history_ethereumblock WHERE number >= $1
```

With 3+ workers (shard IDs 0, 1, 2), each acquired a **different** Redis lock (`check_reorgs:shard_0` vs `check_reorgs:shard_1` vs `check_reorgs:shard_2`), so all 3 ran `check_reorgs` simultaneously. PostgreSQL detected conflicting row-level locks on `history_ethereumblock` and aborted one transaction with a deadlock error.

**Why the lock was shard-specific (incorrect)**: The `sharded_lock_name()` helper was applied uniformly to all jobs in Phase 10, but `check_reorgs` is fundamentally a global operation — unlike `index_safe_events` or `index_erc20_events` which scan disjoint block ranges per shard.

**Fix applied (Option A: Global Lock)**:

Changed the lock name to be **non-sharded** so only ONE worker across the cluster runs `check_reorgs` at a time:

```rust
// indexing.rs:493 (AFTER — FIX)
// Global lock — check_reorgs operates on shared tables (history_ethereumblock)
// with no shard-specific filtering, so only one worker should run it at a time.
let lock = DistributedLock::new(state.redis.clone(), "check_reorgs", ...);
```

**Verification (3 consecutive cycles after deploy):**

| Time (UTC) | Worker-0 | Worker-1 |
|------------|----------|----------|
| 14:11:00 | **Ran** (confirmed 1,287 blocks) | Skipped (lock held) |
| 14:12:00 | Skipped (lock held) | **Ran** (confirmed 1,342 blocks) |
| 14:13:00 | **Ran** (confirmed 884 blocks) | Skipped (lock held) |

Workers alternate naturally — zero deadlocks, zero errors.

**File**: `crates/worker/src/jobs/indexing.rs:493`

**File**: `crates/worker/src/jobs/indexing.rs:493`

### BUG-2: Workers with Invalid Shard IDs (2026-03-10)

**Severity**: Medium — wastes cluster resources, creates stale DB rows.

**Symptoms**: StatefulSet scaled to 5 replicas but `TOTAL_SHARDS=2`. Workers 2-4 created `history_indexingstatus` rows for shard IDs 2, 3, 4 — block numbers far beyond chain head (97M, 129M, 160M) because the shard range calculation overflows.

**Root Cause**: No validation that `worker_shard_id < total_shards` at startup.

**Fix (recommended)**: Add a startup assertion in `main.rs`:
```rust
assert!(
    config.worker_shard_id < config.total_shards,
    "WORKER_SHARD_ID ({}) must be < TOTAL_SHARDS ({})",
    config.worker_shard_id, config.total_shards,
);
```

**Cleanup**: Delete stale rows from `history_indexingstatus` where `shard_id >= TOTAL_SHARDS`.

### BUG-3: ERC20 FK Violations — FIXED in v0.1.4

**Severity**: High (was dropping ~60% of ERC20Transfer inserts).

**Status**: Fixed in v0.1.4 with `available_tx_hashes` guard. **Zero FK violations** observed in 8+ hours of production indexing after the fix.

See the plan file for full root cause and fix details.

### BUG-4: `/about/indexing/` Endpoint Returns Wrong Data — FIXED in v0.1.5

**Severity**: High — all 4 fields returned incorrect values, making the endpoint useless for monitoring.

**Status**: **Fixed in v0.1.5.**

**Symptoms**: The endpoint returned:
```json
{"currentBlockNumber": 5780860, "erc20BlockNumber": 64871496, "masterCopiesBlockNumber": 5780860, "synced": true}
```
- `currentBlockNumber` should be chain head (~64.9M), not 5.8M
- `erc20BlockNumber` should be ERC20 indexer progress, not proxy factory progress
- `synced: true` while ERC20 shard 0 was only at 67%

**Root Cause**: 3 SQL query bugs in `IndexingRepo::get_status()`:

| Field | Bug | Should Be |
|-------|-----|-----------|
| `currentBlockNumber` | `MIN(master_copies, proxy_factory)` | Chain head: `MAX(number) FROM history_ethereumblock` |
| `erc20BlockNumber` | `MAX(tx_block_number) FROM history_proxyfactory` | `MIN(block_number) FROM history_indexingstatus WHERE indexing_type=0` |
| `masterCopiesBlockNumber` | `MAX(tx_block_number) FROM history_safemastercopy` | `MIN(tx_block_number) FROM history_safemastercopy` |
| `synced` | `current_block_number > 0` (always true) | Both ERC20 and master copies within `eth_reorg_blocks` of chain head |

**Fix applied**: Rewrote `get_status()` to match the Python `IndexService.get_indexing_status()`:
- Chain head from `MAX(number) FROM history_ethereumblock` (proxy — the API has no RPC client)
- ERC20 progress from `MIN(block_number) FROM history_indexingstatus WHERE indexing_type=0` (MIN across shards = furthest-behind shard)
- Master copies from `MIN(tx_block_number) FROM history_safemastercopy`
- Synced = both within `eth_reorg_blocks` of chain head
- Added `erc20Synced` and `masterCopiesSynced` individual fields

**Files**: `crates/common/src/repositories/indexing.rs`, `crates/api/src/routes/about.rs`

### BUG-5: Shard Imbalance — Idle Workers When One Shard Finishes — FIXED in v0.1.8

**Severity**: High — 50% of cluster capacity wasted when one shard finishes before the other.

**Status**: **Fixed in v0.1.8** with midpoint-split work-stealing.

**Symptoms**: With 2-shard sharding (Phase 10), shard 1 (blocks 32.4M–64.9M) finished ERC20 indexing while shard 0 (blocks 1–32.4M) still had ~10M dense blocks remaining. Worker-1 sat idle at 99.7% capacity, returning `None` from `next_range_sharded()` and sleeping 5s per cycle. ERC20 indexing bottlenecked entirely on a single worker.

**Root Cause**: `next_range_sharded()` in `block_range.rs` assigns **static, equal-split** block ranges to each shard:
```rust
let shard_size = safe_head / total_shards;
let shard_start = shard_size * shard_id;
let shard_end = if shard_id == total_shards - 1 { safe_head } else { shard_size * (shard_id + 1) - 1 };
```

When a shard finishes (`from > shard_end`), the function returns `None` — no mechanism exists for that shard to help scan another shard's range. Block density varies wildly across the chain (early blocks are much denser with ERC20 events), so equal block-count split ≠ equal work.

Additionally, the **last shard's boundary moves with the chain head** (`shard_end = safe_head`), so `next_range_sharded()` never returns `None` — it always has a tiny range of new blocks to scan. Work-stealing must also trigger when the shard is effectively at the chain head (range ≤ `updated_blocks_behind` blocks).

**Fix evolution**:

1. **v0.1.7 — naive work-stealing (overlap bug)**: Helper started right above the behind shard's cursor. Both workers scanned the **same blocks** — 2x RPC waste, 0% throughput improvement. Observed in production: worker-0 and worker-1 both scanning block 24.1M→24.1M with overlapping inserts.

2. **v0.1.8 — midpoint-split work-stealing (correct)**: Helper starts at the **midpoint** of the behind shard's remaining range. Zero overlap, true 2x parallelism.

**Fix applied (Midpoint-Split Work-Stealing)**:

```text
  behind_shard_cursor          midpoint              behind_shard_end
         │                        │                        │
         ├── worker-0 (normal) ──▶├── worker-1 (helper) ──▶│
         │     lower half         │     upper half         │
```

Work-stealing triggers when:
- (a) `next_range_sharded()` returns `None` (non-last shard finished), OR
- (b) the returned range is ≤ `updated_blocks_behind` blocks (last shard at chain head)

When triggered, the handler:
1. Queries `find_most_behind_shard()` to find which shard has the lowest cursor
2. Loads a **helper cursor** from Redis (`indexer:helper:{type}:shard_{id}`)
3. Computes `midpoint = (behind_cursor + behind_shard_end) / 2`
4. If `helper_cursor > midpoint`: continues from `helper_cursor + 1` (already past midpoint)
5. If `helper_cursor ≤ midpoint`: starts from `midpoint + 1` (first call or reset after behind shard caught up)
6. Scans that range normally and saves the helper cursor to Redis
7. The main DB cursor for the behind shard is **untouched**

**Example with production numbers** (v0.1.8):
```
ERC20 shard 0: behind at block 24.2M, shard_end = 32.4M
midpoint = (24.2M + 32.4M) / 2 = 28.3M

Worker-0 (normal):  24.2M ─────────▶ 28.3M  (lower half, ~4.1M blocks)
Worker-1 (helper):           28.3M ─────────▶ 32.4M  (upper half, ~4.1M blocks)
                              ZERO OVERLAP — true 2x parallelism
```

**Key design decisions**:
- **Midpoint split**: helper takes the upper half of the remaining range, behind shard keeps the lower half. Eliminates the RPC waste from overlapping scans.
- **Adaptive midpoint**: midpoint is recalculated each cycle from the behind shard's current cursor. If the behind shard catches up past a stale helper cursor, the helper resets to the new midpoint.
- **Helper cursor in Redis only** (not the DB `history_indexingstatus`) to avoid interfering with the behind shard's transaction-protected cursor.
- **Chain-head detection**: work-stealing also triggers when the normal range is tiny (≤ `updated_blocks_behind` blocks), not just on `None`. This handles the last shard whose boundary moves with the chain head.
- Work-stealing is applied to both `index_safe_events` and `index_erc20_events`.
- Adaptive limits apply to work-stealing scans too (same Redis key per shard).
- Data inserts are idempotent (`ON CONFLICT DO NOTHING`), so any incidental overlap is safe.

**Files**:
- `crates/indexer/src/block_range.rs` — `work_stealing_range()` (midpoint algorithm), `helper_redis_key()`, `load_helper_cursor()`, `save_helper_cursor()`
- `crates/common/src/repositories/indexing_status.rs` — `find_most_behind_shard()`
- `crates/worker/src/jobs/indexing.rs` — work-stealing logic in `index_erc20_events` and `index_safe_events`, chain-head detection trigger

**Also fixed**: HPA `hpa-worker` had `maxReplicas=20` causing phantom workers beyond `TOTAL_SHARDS`. Set `maxReplicas=2` to match shard count.

**Future improvements**:
1. **Dynamic shard rebalancing**: Instead of static equal-split, periodically recalculate shard boundaries based on actual density (blocks with events per range)
2. **Multiple helpers**: Allow more than one idle shard to help the same behind shard (split the remaining range among helpers)
3. **Density-aware initial split**: Use historical event density to assign shard boundaries proportional to work, not block count

### BUG-6: glibc malloc Arena Fragmentation — FIXED in v0.1.9

**Severity**: Medium — worker-1 using 2.4x more memory than worker-0 despite identical code.

**Status**: **Fixed in v0.1.9** by switching to jemalloc.

**Symptoms**: Worker-1 RSS at 1,436 MB vs worker-0 at 590 MB. Both running the same binary with 10 threads, same resource limits (2 Gi). Worker-1 would approach memory pressure under sustained load.

```
kubectl top pods -n sonic-rust
worker-0    29m CPU    529Mi memory
worker-1   151m CPU   1035Mi memory
```

**Root Cause**: The default glibc malloc allocator creates per-thread arenas that grow to 128 MB each and **never return memory to the OS** even after freeing. Worker-1's work-stealing pattern creates heavier allocation churn — parsing large RPC responses for ERC20 transfer logs in the dense 28-32M block range, building `Vec<ERC20Transfer>`, inserting, then dropping. This caused glibc to accumulate many more 128 MB arena slabs.

Memory map analysis via `/proc/1/smaps`:

| | Worker-0 | Worker-1 |
|--|----------|----------|
| RSS | 590 MB | 1,436 MB |
| 128 MB arenas | 2 | **6** |
| 64 MB arenas | 3 | 5 |
| Heap (brk) | 32 MB | 14 MB |
| Anonymous total | 590 MB | 1,436 MB |
| File/shared | ~13 MB | ~10 MB |

Almost all memory is anonymous heap. The ~845 MB difference is entirely glibc malloc arena fragmentation — the actual *live* heap usage is likely similar (~300-400 MB).

**Fix applied**: Switched the worker binary to **jemalloc** via `tikv-jemallocator`. jemalloc uses thread-local caches with aggressive memory return, avoiding the arena fragmentation problem.

```toml
# crates/worker/Cargo.toml
tikv-jemallocator = "0.6"
```

```rust
// crates/worker/src/main.rs
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;
```

**Expected impact**: Worker RSS should drop from ~1.4 GB to ~400-500 MB for work-stealing workers. Both workers should show similar memory usage regardless of workload pattern.

**Files**: `crates/worker/Cargo.toml`, `crates/worker/src/main.rs`

---

## Loki Error Analysis — 2026-03-10 (8-hour window, 05:00–13:00 UTC)

**Total error/warn lines: 1,644** across 19 log streams (namespace: sonic-rust)

| Category | Count | Severity | Notes |
|----------|-------|----------|-------|
| Lock skip warnings | 886 | Low | Expected — distributed lock contention across workers |
| Sync status warnings | 500 | Low | Expected during initial chain indexing |
| Slow SQL warnings | 113 | Medium | sqlx alert threshold exceeded during dense ERC20 inserts |
| **Deadlocks (`check_reorgs`)** | **52** | **High** | BUG-1 — see above |
| Adaptive halved (RPC errors) | 46 | Low | Error recovery working correctly |
| RPC timeouts (`context deadline`) | 18 | Medium | Sentio/SonicLabs rate limiting under load |
| RPC transport errors | 28 | Low | Sporadic, auto-recovered by retry loop |
| Heartbeat key disappeared | 1 | Low | During pod restart — expected |
| **FK violations** | **0** | — | **v0.1.4 fix confirmed working** |

### RPC Error Breakdown
- **46x** adaptive limit halved: self-healing mechanism working as designed
- **18x** `context deadline exceeded` (code -32000): Sentio rate limiting on large requests
- **10x** `request was cancelled` (code -32002): SonicLabs dropping requests under load
- **2x** RPC transport errors (decoding failures): intermittent, auto-recovered

---

## Future Improvements

### Block-Range Chunking in `get_logs_chunked()` (Recommended)

**Problem**: The adaptive limit system wants to grow Safe Events past 10k blocks (cycles complete in 2-5s at 10k), but QuikNode and Chainstack reject `eth_getLogs` with >10k block ranges. This caps Safe Events throughput at ~1,670 blocks/sec when it could reach ~3,000+ blocks/sec.

**Solution**: Add block-range sub-chunking to `get_logs_chunked()` in `crates/indexer/src/provider.rs`. Currently, the function chunks by **address count** (1000 addresses per chunk). The fix would also chunk by **block range** (10k blocks per sub-range), then merge results.

```
Current:  get_logs_chunked(from=0, to=50000, addresses=5000)
          → 5 chunks of 1000 addresses, each querying blocks 0..50000
          → QuikNode rejects: "eth_getLogs is limited to a 10,000 range"

Proposed: get_logs_chunked(from=0, to=50000, addresses=5000)
          → 5 address chunks × 5 block-range chunks = 25 sub-queries
          → Each: 1000 addresses × 10000 blocks → all RPCs accept
          → Semaphore-bounded concurrency (existing 20-worker limit)
```

**Impact estimate**:
- Safe Events: ~3x faster (13h → ~4-5h for shard 0)
- ERC20 Events: minimal impact (already density-bound at 10k batches)
- No config changes needed — the adaptive system would grow past 10k naturally

**Files to modify**:
- `crates/indexer/src/provider.rs` — `get_logs_chunked()`: add inner loop splitting `from..to` into 10k sub-ranges
- `crates/common/src/config.rs` — add `ETH_LOGS_MAX_BLOCK_RANGE` env var (default 10000) for the sub-chunk size

### Robust Shard Topology Management (Scaling Workers Up/Down)

Scaling workers requires manual DB/Redis surgery today. There are **four interrelated bugs** that must be fixed together to make `TOTAL_SHARDS` changes a simple env update + rolling restart.

---

#### BUG-S1: Manual Cursor Migration Required on Topology Change

**Problem**: When changing `TOTAL_SHARDS` (e.g., 2 → 4), the `history_indexingstatus` DB cursors must be manually migrated via SQL. Each shard's cursor represents how far it scanned within its *old* block range. After repartitioning, the new shard boundaries don't match the old ones:

- **Skipped blocks**: New shard 1 inherits old shard 1's cursor (e.g., 41M) which is past its new range end (~32.5M), so it thinks blocks 16M-32.5M are done when they were never scanned.
- **Orphaned cursors**: Old shard rows (e.g., shard_id=0 with cursor 21.7M from a 2-shard setup) persist and confuse `find_most_behind_shard` (see BUG-S3).

**Current workaround**: Stop all workers → manually compute migration SQL (requires understanding shard boundary math: `shard_size = chain_head / total_shards`, what old shards covered what new ranges) → apply SQL → update HPA → restart. Error-prone and time-consuming.

**Root cause**: The system stores raw `block_number` cursors without recording which topology produced them. When `TOTAL_SHARDS` changes, the cursors become meaningless without context.

---

#### BUG-S2: Stale Work-Stealing Helper Cursors Across Target Changes

**Problem**: Helper cursors in Redis are stored per-worker (`indexer:helper:safe_events:shard_0`), not per (worker, target) pair. When a worker finishes helping shard 3 (cursor ~32.5M) and switches to help shard 1 (boundary ~32.5M), the stale cursor exceeds shard 1's boundary → `work_stealing_range` returns None → worker sits idle.

**Production impact**: Worker-0 did ONE work-stealing scan then stopped helping SafeEvents for 30+ minutes.

**Partial fix applied (v0.3.1)**: Added bounds check in `work_stealing_range()` — if `helper_cursor > behind_shard_end`, reset to 0. This handles the case where the target shard changes.

**Proper fix**: Store helper cursors per (helper_shard, target_shard):
```
indexer:helper:safe_events:shard_0:target_1
indexer:helper:safe_events:shard_0:target_3
```

---

#### BUG-S3: `find_most_behind_shard` Ignores Shard Boundaries

**Problem**: The query `SELECT shard_id, block_number ORDER BY block_number ASC LIMIT 1` picks the shard with the lowest raw cursor. After a topology change, a "done" shard (cursor past its boundary) can have a lower cursor than a truly behind shard:

```
Shard 0: cursor=21.7M, boundary=16.26M → DONE (21.7M > 16.26M)
Shard 1: cursor=26.2M, boundary=32.5M  → 6.3M BEHIND
```

`find_most_behind_shard` returns shard 0 (21.7M < 26.2M). Worker tries to help shard 0, `work_stealing_range` returns None (shard 0 is done), falls through to normal mode. Shard 1 gets no help.

**Production impact**: Worker-2 and worker-3 failed to help the SafeEvents bottleneck (shard 1) for an extended period. Required manual DB update to cap shard 0's cursor to 65M.

**Root cause**: `find_most_behind_shard` is purely cursor-based with no awareness of shard boundaries. A shard that has scanned past its boundary (from a previous wider topology) looks "behind" when it's actually done.

**Fix — two options** (implement both for defense in depth):

**(A) Boundary-aware query**: Pass `total_shards` and `chain_head` to compute boundaries in the query:
```sql
-- Find the shard with the most remaining work, not the lowest cursor
SELECT shard_id, block_number
FROM history_indexingstatus
WHERE indexing_type = $1 AND shard_id != $2
  AND block_number < (($3 / $4) * (shard_id + 1))  -- cursor < shard_end
ORDER BY (($3 / $4) * (shard_id + 1)) - block_number DESC  -- most remaining blocks first
LIMIT 1
```

**(B) Retry loop in work-stealing**: When `work_stealing_range` returns None, try the next most-behind shard instead of falling through to normal mode:
```rust
// In the work-stealing block (indexing.rs:175-197):
let behind_shards = repo.find_behind_shards_ordered(1, shard_id).await?;
for (behind_shard_id, behind_block) in behind_shards {
    if let Some((sf, st)) = config.work_stealing_range(...) {
        break 'range (sf, st, true);
    }
    // This shard is actually done, try next
}
```

---

#### BUG-S4: Dynamic Shard Boundaries Cause Boundary-Chasing

**Problem**: Shard boundaries are computed at runtime from `chain_head / total_shards`. As the chain grows, boundaries shift forward. A worker near its shard boundary perpetually chases a moving target — scanning 1-5 blocks per cycle in "normal" mode instead of flipping to work-stealing.

```
Chain head: 65,049,100 → shard 2 end = 48,786,674
Worker-2 cursor: 48,786,827 → past boundary → should be done!

Chain head: 65,049,200 → shard 2 end = 48,786,699 (grew by 25)
Worker-2 cursor: 48,786,828 → almost past... boundary moved forward

Chain head: 65,049,300 → shard 2 end = 48,786,724 (grew again)
Worker-2: still chasing...
```

The shard boundary grows at `(total_shards - 1) / total_shards` blocks per chain block (0.75 for 4 shards). So the boundary moves almost as fast as the worker scans, keeping it perpetually "almost done" but never triggering work-stealing.

**Fix**: Use **fixed shard boundaries** computed once at startup (or on topology change), stored alongside the cursor:
```sql
ALTER TABLE history_indexingstatus ADD COLUMN shard_start BIGINT, ADD COLUMN shard_end BIGINT;
```

Workers compute boundaries on startup, persist them, and use the stored values for all subsequent range calculations. Boundaries only change on topology change, not on every cycle.

---

#### Unified Fix: Proposed Architecture

**1. Add topology metadata to `history_indexingstatus`**:
```sql
ALTER TABLE history_indexingstatus
  ADD COLUMN total_shards INTEGER NOT NULL DEFAULT 1,
  ADD COLUMN shard_start BIGINT NOT NULL DEFAULT 0,
  ADD COLUMN shard_end BIGINT NOT NULL DEFAULT 0;
```

**2. Worker startup auto-migration**:
```
On startup:
  1. Read TOTAL_SHARDS from env, compute own shard range
  2. Read existing row for own shard_id
  3. If row.total_shards != TOTAL_SHARDS → topology changed:
     a. Read ALL shard rows to understand what was scanned
     b. Compute correct cursor for new range (max cursor from old shards that covers this range)
     c. Upsert row with new total_shards, shard_start, shard_end, block_number
     d. Clean up Redis: delete helper cursors and adaptive limits for stale shard keys
     e. Delete orphaned shard rows (shard_id >= new TOTAL_SHARDS)
     f. Log: "topology changed 2→4, shard 1 cursor migrated: 41200000 → 21752860"
  4. If row doesn't exist → new shard: same as 3b-3c
  5. Proceed with indexing using fixed shard_start/shard_end
```

**3. Fixed boundaries in `next_range_sharded`**: Use stored `shard_end` instead of computing from chain_head. Only the last shard tracks chain head growth.

**4. Boundary-aware `find_most_behind_shard`**: Use stored `shard_end - block_number` to find the shard with the most remaining work.

**5. Per-target helper cursors**: Key format `indexer:helper:{indexer}:shard_{helper}:target_{target}`.

**6. Single-shard mode via ConfigMap** (`TOTAL_SHARDS=1`, replicas=1):

Operators must be able to scale down to 1 shard by changing only ConfigMap/env values — no manual SQL, no code deploy. This is important for:
- Cost reduction during low-traffic periods
- Debugging (single-worker simplifies log analysis)
- Disaster recovery (fall back to simplest config)
- Initial deployment before scaling out

**Scale-down challenges** (4 shards → 1 shard):
```
Before (4 shards):
  Shard 0: cursor=16.2M (range [0, 16.25M] — done)
  Shard 1: cursor=32.5M (range [16.25M, 32.5M] — done)
  Shard 2: cursor=48.7M (range [32.5M, 48.75M] — done)
  Shard 3: cursor=65.0M (range [48.75M, 65M] — done)

After (1 shard):
  Shard 0: cursor=? (range [0, 65M])
  → Must be MIN of all old shard cursors that were NOT past their boundary
  → If all were done: cursor = MAX of all old cursors (= chain head)
  → If any gap exists: cursor = start of the gap (rescan needed)
```

The auto-migration logic (step 2 above) handles this: on startup, single worker reads all 4 old shard rows, determines the lowest unscanned block across the full chain, sets that as cursor, and deletes orphaned shard rows (1, 2, 3). Work-stealing and helper cursors are irrelevant with 1 shard.

**Scale-up challenges** (1 shard → 4 shards):
```
Before (1 shard):
  Shard 0: cursor=45M (range [0, 65M] — partially done)

After (4 shards):
  Shard 0: cursor=16.25M (range [0, 16.25M] — done, cursor was past this)
  Shard 1: cursor=32.5M  (range [16.25M, 32.5M] — done, cursor was past this)
  Shard 2: cursor=45M    (range [32.5M, 48.75M] — resume from here)
  Shard 3: cursor=0      (range [48.75M, 65M] — start fresh)
```

Each new worker computes which portion of the old single-shard cursor covers its range and sets its cursor accordingly.

**ConfigMap-only workflow** (target UX):
```bash
# Scale down: edit ConfigMap + scale StatefulSet
kubectl edit configmap rust-tx-api-config -n sonic-rust  # TOTAL_SHARDS=1
kubectl scale statefulset worker -n sonic-rust --replicas=1
kubectl patch hpa hpa-worker -n sonic-rust -p '{"spec":{"minReplicas":1,"maxReplicas":1}}'
# Worker-0 starts, detects topology change, auto-migrates cursors, logs migration

# Scale up: edit ConfigMap + scale StatefulSet
kubectl edit configmap rust-tx-api-config -n sonic-rust  # TOTAL_SHARDS=4
kubectl scale statefulset worker -n sonic-rust --replicas=4
kubectl patch hpa hpa-worker -n sonic-rust -p '{"spec":{"minReplicas":4,"maxReplicas":4}}'
# Each worker starts, detects topology change, auto-migrates its own cursor
```

**Files to modify**:
- Migration SQL — add columns to `history_indexingstatus`
- `crates/worker/src/worker.rs` — startup auto-migration logic (handles both scale-up and scale-down)
- `crates/common/src/repositories/indexing_status.rs` — `migrate_shard_cursors()`, updated `find_most_behind_shard()`
- `crates/indexer/src/block_range.rs` — use fixed boundaries, per-target helper cursors
- `crates/worker/src/jobs/indexing.rs` — pass boundaries from stored values, retry loop for work-stealing
