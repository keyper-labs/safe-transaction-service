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

## Indexer Positions (2026-03-06 23:48 UTC, ~13 min into Run 2)

| Indexer | Block Position | Chain Head | Progress | Remaining |
|---------|---------------|------------|----------|-----------|
| Proxy Factory | 26,130,079 | 64,569,809 | 40.5% | 38,439,730 |
| Safe Events | 2,420,074 | 64,569,809 | 3.7% | 62,149,735 |
| ERC20 Events (type 0) | 1,100,079 | 64,569,809 | 1.7% | 63,469,730 |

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

### ETA to Full Sync (from Run 2 velocities)

| Indexer | Blocks Remaining | Velocity (blk/s) | ETA |
|---------|-----------------|-------------------|-----|
| Proxy Factory | 38,439,730 | ~19,000 | **~33 min** |
| Safe Events | 62,149,735 | ~640 | **~27 hours** |
| ERC20 Events | 63,469,730 | ~210 | **~84 hours** |

**Bottleneck shift**: ERC20 cycles are now consistent (no more 7-min spikes), but throughput is lower because 5k batch = fewer blocks per cycle. Safe Events is now the middle-tier bottleneck — log density (200-600 logs per 50k blocks) causes 40-95s cycles.

**Key insight**: The ERC20 fix traded peak throughput for consistency. The real bottleneck is now the per-log RPC calls inside Safe Events and ERC20 (each relevant log triggers `get_block_by_number` + `get_transaction_by_hash`). Batch RPC or caching would be the next optimization.

## Data Indexed So Far (00:05 UTC)

| Entity | Count |
|--------|-------|
| Safe contracts discovered | 4,714 |
| Ethereum transactions | 18,367 |
| ERC20 transfers | 1,941 |

## Tuning History

| Date | Change | Impact |
|------|--------|--------|
| 2026-03-06 | batch 2,000 → 10,000 | ~5x faster proxy factory |
| 2026-03-06 | batch 10,000 → 50,000 | ~5x faster all indexers |
| 2026-03-06 | cron 60s → 15s → 5s | Reduced idle time between batches |
| 2026-03-06 | Per-indexer batch sizes: ERC20 50k→5k, proxy 50k→200k | ERC20: avoid 111k log spikes; proxy: 4x faster |
| 2026-03-07 | Phase 8.5A: Batch RPC + DB-first lookups for ERC20 indexer | Expected ~30-60x speedup on RPC-bound cycles |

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
