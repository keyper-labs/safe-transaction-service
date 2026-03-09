# Indexing Velocity — Sonic Mainnet

## Chain Info
| Property | Value |
|----------|-------|
| Chain | Sonic Mainnet (chain ID 146) |
| Mode | L2 (event-based, `ETH_L2_NETWORK=true`) |
| Reorg buffer | 200 blocks (`ETH_REORG_BLOCKS=200`) |
| Chain head (at start) | ~64,753,124 |

## RPC Endpoints (Run 10 — multi-endpoint round-robin)
| # | Provider | URL |
|---|----------|-----|
| 0 | QuikNode (dedicated) | `winter-warmhearted-aura.sonic-mainnet.quiknode.pro` |
| 1 | dRPC (public) | `sonic.drpc.org` |
| 2 | Sonic Labs (public) | `rpc.soniclabs.com` |

Requests are distributed across all 3 endpoints via atomic round-robin counter. Each `eth_getLogs` or `trace_filter` call goes to the next URL in rotation.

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

## Key Lessons Learned

1. **Dense mid-chain blocks kill cold starts**: A 5000-block `eth_getLogs` at block 16M on Sonic hangs indefinitely. Starting at 100 blocks and letting adaptive limits grow is essential.
2. **Request timeouts are non-negotiable**: Without a 120s timeout, RPC calls hang forever with no error.
3. **Redis locks survive container restarts**: 900s TTL. Stale locks from killed containers block new workers.
4. **Adaptive limits must calibrate from actual batch size**: If config says 5000 but you scan 100, `adjust_limit()` must use 100 as the base. Otherwise it jumps to 10,000 on the second scan and hangs.
5. **Public RPCs rate-limit under sustained load**: Sonic Labs RPC lost 86% of time to hangs in Run 6.
6. **Multi-RPC round-robin is simple and effective**: Comma-separated URLs, atomic counter, zero coordination overhead.
