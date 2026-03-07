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

### ETA to Full Sync (updated 02:16 UTC — after double-scan fix)

| Indexer | Blocks Remaining | Velocity (blk/s) | ETA |
|---------|-----------------|-------------------|-----|
| Proxy Factory | 0 | — | **DONE** |
| Safe Events | 57,705,584 | ~925 | **~17.3 hours** |
| ERC20 Events | 62,580,489 | ~192 | **~3.8 days** |

**Analysis**: Double-scan bug was detected and fixed (see Bug 10 in INDEXER_BUGS_AND_FIXES.md). After the duplicates stopped naturally (~02:00), safe events throughput effectively doubled from ~395 to ~925 blk/s, cutting the ETA from 42h to **17h**. ERC20 is also faster than earlier measurements at ~192 blk/s (was ~44), bringing ETA from 16 days to **~3.8 days**.

**Next optimizations to consider**:
1. Apply batch RPC to Safe Events indexer (same 8.5A pattern) — would cut its ETA significantly
2. Increase ERC20 batch from 5k to 10-20k — inserts are fast, larger batches amortize `eth_getLogs` overhead
3. Use a faster/dedicated RPC node — the public Sonic RPC is the bottleneck

## Data Indexed So Far (02:16 UTC)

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
