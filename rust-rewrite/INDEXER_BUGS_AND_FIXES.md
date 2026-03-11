# Indexer Bugs and Fixes

This document details every bug discovered and fixed during live testing of the Rust indexing pipeline against the Creator Testnet (chain ID 278701, ZKsync OS testnet). These issues were found across three debugging sessions while indexing Safe v1.3.0 and v1.4.1 contracts.

---

## Bug 1: trace_address Collision — Silent Event Dropping

**Severity:** Critical
**Affected file:** `crates/indexer/src/indexers/safe_events.rs`

### Symptom

When multiple Safe events appeared in the same blockchain transaction (e.g., `SafeSetup` + `AddedOwner` from a single `createProxyWithNonce` call), only the first event was stored in the database. Subsequent events were silently discarded.

### Root Cause

The `history_internaltx` table has a `UNIQUE(ethereum_tx_id, trace_address)` constraint. All events were inserted with a hardcoded `trace_address = '[]'`, so the second event in the same tx hit `ON CONFLICT DO NOTHING` and was dropped.

### Fix

Use `log_index` (the event's position within the block) as the `trace_address` value. This matches the Python implementation which does `trace_address = str(log_index)`.

```rust
// Before (broken):
// trace_address was always '[]'
.bind("[]")

// After (fixed):
let log_index = parse_hex_u64(&log.log_index).unwrap_or(0);
let trace_address = log_index.to_string();
.bind(&trace_address)
```

### Impact

Without this fix, `SafeSetup` events were dropped for safes whose deployment transaction emitted multiple events. These safes ended up with no initial state — zero master_copy, no owners, no threshold — and could never be processed correctly.

---

## Bug 2: Non-Atomic Event Inserts — Race Condition with Processor

**Severity:** Critical
**Affected file:** `crates/worker/src/jobs/indexing.rs`

### Symptom

`process_decoded_txs` (running every 10 seconds) would occasionally see a partial set of events for a safe. For example, it might see an `execTransaction` event but not the preceding `setup` event, because `index_safe_events` was still mid-insertion.

### Root Cause

`index_safe_events` inserted events one by one directly to the connection pool. Each INSERT was independently committed. The `process_decoded_txs` job could run between individual inserts, reading an incomplete set.

### Fix

Wrap all event inserts and the scan progress update in a single SQL transaction:

```rust
// Begin transaction
let mut tx = state.pool.begin().await?;

// All inserts go through the transaction connection
for log in &logs {
    indexer.process_log(log, &mut *tx).await?;
}

// Update scan progress within the same transaction
sqlx::query(
    "INSERT INTO history_indexingstatus (indexing_type, block_number) \
     VALUES (1, $1) ON CONFLICT (indexing_type) DO UPDATE SET block_number = $1"
)
.bind((to + 1) as i32)
.execute(&mut *tx)
.await?;

// Atomic commit — all events become visible at once
tx.commit().await?;
```

This also required changing `process_log` to accept `&mut PgConnection` instead of `&PgPool`.

### Impact

`process_decoded_txs` now always sees a complete, consistent set of events for each block range. No more partial processing.

---

## Bug 3: Missing `transaction_index` Field on EthLog

**Severity:** Low
**Affected files:** `crates/indexer/src/provider.rs`, `crates/indexer/src/indexers/safe_events.rs`

### Symptom

All `EthereumTx` rows were inserted with `transaction_index = 0`, regardless of their actual position in the block.

### Root Cause

The `EthLog` struct didn't deserialize the `transactionIndex` field from the RPC `eth_getLogs` response. The INSERT statement used a hardcoded `0`.

### Fix

Added `transaction_index` to the `EthLog` struct and bound it in the SQL INSERT:

```rust
#[derive(Debug, Clone, Deserialize)]
pub struct EthLog {
    // ...existing fields...
    #[serde(rename = "transactionIndex", default)]
    pub transaction_index: String,
}
```

```sql
-- Before:
INSERT INTO history_ethereumtx (..., transaction_index, ...) VALUES ($1, $2, 0, ...)

-- After:
INSERT INTO history_ethereumtx (..., transaction_index, ...) VALUES ($1, $2, $3, ...)
```

---

## Bug 4: Safe Events Scan Progress Not Tracked

**Severity:** High
**Affected file:** `crates/worker/src/jobs/indexing.rs`

### Symptom

The safe events indexer re-scanned the same block ranges on every run when no events were found in that range. In ranges with events, it would re-process already-handled events (saved by `ON CONFLICT DO NOTHING`, but wasteful).

### Root Cause

The original implementation used `MAX(block_number) FROM history_internaltx` to determine where to resume scanning. If a range contained zero events, no rows were inserted, and `last_scanned` didn't advance. The same empty range was re-scanned on every cycle.

### Fix

Track scan progress in `history_indexingstatus` with `indexing_type = 1` (safe events), updated atomically with the event inserts (see Bug 2 fix):

```sql
INSERT INTO history_indexingstatus (indexing_type, block_number)
VALUES (1, $1)
ON CONFLICT (indexing_type) DO UPDATE SET block_number = $1
```

The value stored is `to + 1` (the next block to scan), so the next run computes `from = block_number` directly.

---

## Bug 5: No `eth_getStorageAt` for Master Copy Resolution

**Severity:** High
**Affected files:** `crates/indexer/src/provider.rs`, `crates/indexer/src/tx_processor.rs`

### Symptom

All safes had `master_copy = 0x0000000000000000000000000000000000000000` after processing, even though they were deployed via known proxy factories with valid singletons.

### Root Cause

Safe proxy contracts store their singleton (master_copy) address in storage slot 0. The Rust indexer had no way to read on-chain storage, so the master_copy was never resolved. The Python implementation uses `eth_getStorageAt(proxy_address, 0x0, "latest")` to read slot 0.

### Fix

Added `get_storage_at` method to `RpcClient`:

```rust
pub async fn get_storage_at(
    &self,
    address: &str,
    slot: &str,
) -> Result<String, IndexerError> {
    let result = self
        .call_raw("eth_getStorageAt", json!([address, slot, "latest"]))
        .await?;
    result
        .as_str()
        .map(String::from)
        .ok_or_else(|| IndexerError::Decode("eth_getStorageAt returned non-string".into()))
}
```

The tx processor calls this during `setup` event processing to resolve the actual master_copy address and look up the Safe version string from `history_safemastercopy`.

---

## Bug 6: L2 Events Missing Optional Fields

**Severity:** High
**Affected file:** `crates/safe-protocol/src/tx_processor.rs`

### Symptom

State transitions failed or produced incorrect results for L2 Safe events. For example, `AddedOwner` events would set `threshold = 0`, and `ExecutionSuccess` events would reset nonce to 1.

### Root Cause

L2 Safe events carry fewer parameters than direct contract function calls:

| Event | Missing Field |
|-------|--------------|
| `AddedOwner` | `threshold` (only emits `owner`) |
| `RemovedOwner` | `threshold` (only emits `owner`) |
| `ExecutionSuccess` | `nonce` (requires decoding `additionalInfo`) |

The `SafeFunction` enum required these fields as non-optional, causing either decode failures or defaulting to 0.

### Fix

Made the fields `Option<T>`. When `None`, the processor preserves the current state value:

```rust
// Before:
SafeFunction::AddOwnerWithThreshold { owner: Address, threshold: u64 }

// After:
SafeFunction::AddOwnerWithThreshold { owner: Address, threshold: Option<u64> }
```

```rust
// In the state machine:
SafeFunction::AddOwnerWithThreshold { owner, threshold } => {
    new_state.owners.insert(0, owner);
    // L2 events (AddedOwner) don't carry threshold — keep current value
    if let Some(t) = threshold {
        new_state.threshold = t;
    }
}
```

The same pattern applies to `RemoveOwner` and `ExecTransaction`.

---

## Bug 7: No State Guard for Missing SafeLastStatus

**Severity:** High
**Affected file:** `crates/indexer/src/tx_processor.rs`

### Symptom

Safes that received transactions before their `SafeSetup` event was processed ended up with garbage state — zero owners, zero threshold, zero master_copy.

### Root Cause

`process_for_safe` applied all pending decoded transactions in order, starting from an empty `initial_safe_state()` if no `SafeLastStatus` existed. But non-setup events (like `execTransaction`) applied to an empty state produce meaningless results. The Python implementation guards against this by checking `if not safe_last_status` and skipping state updates.

### Fix

Skip state updates for non-setup events when no prior status exists, but still mark them as processed:

```rust
if !has_prior_status && processed == 0 && decoded.function_name != "setup" {
    warn!(
        safe = %safe_hex,
        function = %decoded.function_name,
        "no SafeLastStatus and no setup processed yet, marking as processed without state update"
    );
    itd_repo.mark_processed(decoded.internal_tx_id).await?;
    continue;
}
```

This ensures that once the `setup` event is eventually processed (creating the initial `SafeLastStatus`), subsequent events can be processed correctly in future cycles.

---

## Bug 8: Proxy Factory Scan Progress Not Persisted

**Severity:** Medium
**Affected file:** `crates/worker/src/jobs/indexing.rs`

### Symptom

`index_new_proxies` re-scanned the same blocks on every run, re-discovering the same proxies (saved by `ON CONFLICT DO NOTHING` but wasting RPC calls).

### Root Cause

After processing logs, the scan progress was never written back to the database. The `last_scanned` query used `MIN(tx_block_number) FROM history_proxyfactory`, which only reflected the seed data, not actual scan progress.

### Fix

Update `tx_block_number` on all proxy factory rows after a successful scan:

```sql
UPDATE history_proxyfactory
SET tx_block_number = $1
WHERE tx_block_number < $1
```

---

## Bug 9: SafeMultiSigTransaction Event Nonce Not Decoded

**Severity:** Medium
**Affected file:** `crates/indexer/src/indexers/safe_events.rs`

### Symptom

`execTransaction` events always had `nonce = 0` in their decoded arguments, causing the safe's nonce to always be set to 1 after any execution.

### Root Cause

The L2 `ExecutionSuccess` event includes an `additionalInfo` field containing ABI-encoded transaction parameters (including the nonce). This field wasn't being decoded — the raw hex was stored as-is in the arguments JSON.

### Fix

Added `SafeMultiSigTransaction` event decoding to extract the nonce from `additionalInfo`:

```rust
// Decode the additionalInfo to extract the nonce for ExecTransaction events
if function_name == "execTransaction" {
    if let Some(additional_info) = log.data.strip_prefix("0x") {
        // ABI-decode the packed SafeMultiSigTransaction data
        // Nonce is at a known offset in the encoded struct
        // ...
    }
}
```

The decoded nonce is injected into the args JSON so the tx processor can correctly advance `state.nonce = nonce + 1`.

---

## Operational Issue: Stale Local Worker Processes

**Severity:** Critical (debugging red herring)

### Symptom

Events were being marked `processed=TRUE` between the atomic commit of `index_safe_events` and the next `process_decoded_txs` cycle, with absolutely no code executing in Docker logs during that window. `SafeLastStatus` rows appeared for safes that had never been logged as "UPSERTING SafeLastStatus".

### Root Cause

Five stale `./target/debug/worker` processes were running locally on the host machine from previous `cargo run` sessions. These connected to the same PostgreSQL (via `localhost:5433` port mapping) and Redis, and ran their own `process_decoded_txs` cycles concurrently with the Docker worker. Their activity was invisible in `docker compose logs`.

### Discovery

1. `pg_stat_activity` showed 14 connections from `192.168.65.1` (Docker host IP) running typical worker queries
2. `ps aux | grep worker` revealed 5 local worker processes

### Fix

```bash
pkill -f './target/debug/worker'
```

### Lesson Learned

When debugging Docker-based services that share a database via port mapping, always check for local processes that may be connecting to the same database. Use `pg_stat_activity` to audit all active connections.

---

## Performance Fix: Proxy Factory Indexing Speed

**Severity:** Low (performance)
**Affected files:** `crates/worker/src/worker.rs`, `crates/worker/src/jobs/indexing.rs`

### Symptom

Proxy factory indexer took ~55 minutes to sync from block 0 to ~111k, while safe events and erc20 indexers finished in ~8 minutes.

### Root Cause

Proxy factory used the default batch size (2,000 blocks) with a 60-second cron interval, yielding only 2,000 blocks/minute. The RPC calls completed in <1 second, so most time was spent waiting for the next cron tick.

### Fix

Increased batch size to 10,000 blocks and reduced cron interval to 15 seconds (matching the other indexers):

```rust
// Block range config
config: BlockRangeConfig {
    block_process_limit: 10_000,  // was 2,000
    confirmations: state.config.eth_reorg_blocks,
    ..Default::default()
},
```

```rust
// Cron schedule: was every_60s, now every_15s
.backend(CronStream::<IndexNewProxiesJob, _>::new(every_15s.clone()))
```

Result: ~33x faster sync speed. Full sync from block 0 to 111k completes in under 2 minutes.

---

## Performance Fix: Per-Indexer Batch Sizes (Sonic Mainnet)

**Severity:** High (performance)
**Affected file:** `crates/worker/src/jobs/indexing.rs`

### Symptom

On Sonic Mainnet, the ERC20 indexer was catastrophically slow — processing only **1 batch every 7 minutes** (~417 blocks/sec), while the proxy factory was under-utilized at ~5,800 blocks/sec with its 50k batch finishing in under 5 seconds.

At 417 blocks/sec, the ERC20 indexer would need **~42.7 hours** to sync 64.5M blocks.

### Root Cause

All three indexers shared the same `block_process_limit = 50,000`. This is a bad fit because log density varies dramatically by indexer type:

| Indexer | Logs per 50k blocks | Time per batch | Bottleneck |
|---------|---------------------|----------------|------------|
| Proxy Factory | 0–10 events | ~5s | RPC latency only |
| Safe Events | 30–160 events | 10–40s | Log decoding + DB writes |
| ERC20 Events | **111,138** events | **7+ minutes** | Massive RPC response + filtering |

The ERC20 indexer fetches **all** `Transfer(address,address,uint256)` events across all contracts (no address filter), then filters post-hoc for known Safe addresses. On Sonic Mainnet, 50k blocks contain 100k+ Transfer events, producing a multi-megabyte JSON response from the RPC that takes minutes to transfer and parse.

### Evidence from Logs

```
23:13:19 Erc20EventsIndexer: filtering Transfer events total=2531  relevant=5    # blocks 330k-380k, 20s
23:13:40 Erc20EventsIndexer: filtering Transfer events total=14465 relevant=3    # blocks 380k-430k, 21s
23:14:05 Erc20EventsIndexer: filtering Transfer events total=15067 relevant=58   # blocks 430k-480k, 23s
23:14:23 Erc20EventsIndexer: filtering Transfer events total=11209 relevant=112  # blocks 480k-530k, 14s
23:20:41 Erc20EventsIndexer: filtering Transfer events total=111138 relevant=24  # blocks 530k-580k, 6+ MINUTES
```

Log volume jumped from 2,531 → 111,138 as the chain grew, causing the RPC response to balloon.

### Fix

Assign per-indexer batch sizes tuned to their log density:

| Indexer | Before | After | Rationale |
|---------|--------|-------|-----------|
| ERC20 Events | 50,000 | **5,000** | ~10x fewer logs per RPC call, consistent ~30s cycles |
| Safe Events | 50,000 | 50,000 | Working well at 10–40s/cycle |
| Proxy Factory | 50,000 | **200,000** | Very sparse events, can handle 4x more blocks per cycle |

```rust
// ERC20: small batches to avoid massive RPC responses
let indexer = Erc20EventsIndexer {
    config: BlockRangeConfig {
        block_process_limit: 5_000,  // was 50,000
        ..
    },
};

// Proxy Factory: large batches for sparse events
let indexer = ProxyFactoryIndexer {
    config: BlockRangeConfig {
        block_process_limit: 200_000,  // was 50,000
        ..
    },
};
```

### Expected Impact

- **ERC20**: ~10x fewer logs per batch → consistent 20–40s cycles instead of 7+ min spikes
- **Proxy Factory**: 4x more blocks per cycle → finishes full sync ~4x faster
- **Overall sync ETA**: ERC20 bottleneck drops from ~42 hours to ~4–8 hours (depending on log density at higher blocks)

### Future Optimization

If ERC20 remains the bottleneck at higher block numbers, consider:
1. Reducing batch to 2,000 or even 1,000 for the densest block ranges
2. Adding the known Safe addresses as an RPC-level `address` filter (would require maintaining the filter set as Safes are discovered)
3. Splitting the block range into sub-ranges and fetching logs in parallel

---

## Bug 10: Safe Events Double-Scanning — Duplicate Block Range Processing

**Severity:** Medium (correctness preserved by upserts, but 50% throughput waste)
**Affected file:** `crates/worker/src/jobs/indexing.rs`

### Symptom

During Sonic Mainnet indexing (Run 3), every safe events scan appeared TWICE in logs with identical `from=` and `to=` values, ~4-35 seconds apart:

```
01:58:11 index_safe_events: completed scan from=5920145 to=5970144 logs=323
01:58:15 index_safe_events: completed scan from=5920145 to=5970144 logs=323  ← DUPLICATE
```

This persisted for ~2 hours, halving effective safe events throughput (~200 blk/s instead of ~400 blk/s). ERC20 and proxy factory indexers were NOT affected.

### Root Cause

Apalis 0.7 `CronStream` fires every 5s and the default worker concurrency is 25. When a scan takes 30-40s, multiple cron ticks accumulate. The Redis distributed lock (`SET NX PX`) correctly prevents concurrent execution, but a race condition during lock handoff (release → re-acquire) allowed two sequential executions to read the same `last_scanned` value from `history_indexingstatus` before either committed the update.

The issue resolved itself after ~2 hours, likely due to timing alignment changes as the scan density shifted.

**Why only safe events?** Safe events uses a SQL transaction that wraps both log inserts and progress updates. The transaction commit happens just before lock release. While PostgreSQL guarantees visibility after COMMIT, the narrow window between commit and lock release, combined with apalis dispatching buffered ticks, created a race where the next execution read a stale value.

### Fix

Added a defensive re-check inside the SQL transaction using `SELECT ... FOR UPDATE` to lock the indexing status row and verify the range hasn't already been processed:

```rust
// Inside the SQL transaction, before processing logs:
let db_block: Option<i32> = sqlx::query_scalar(
    "SELECT block_number FROM history_indexingstatus WHERE indexing_type = 1 FOR UPDATE",
)
.fetch_optional(&mut *tx)
.await?;
if db_block.unwrap_or(0) as u64 >= from {
    tracing::warn!("index_safe_events: range already processed, skipping duplicate");
    return Ok(());
}
```

This ensures that even if two executions slip past the Redis lock with the same `last_scanned` value, the second one will block on the row lock until the first commits, then see the updated value and skip.

---

## Bug 11: ERC20 FK Violations — Silent RPC Null Drops

**Severity:** Critical
**Affected files:** `crates/indexer/src/indexers/erc20.rs`, `crates/indexer/src/provider.rs`
**Fixed in:** v0.1.2

### Symptom

~60% of ERC20Transfer inserts were silently failing with FK constraint violations in production on Sonic Mainnet:

```
failed to insert ERC20Transfer tx=0x26486c... log_index=39
  error=violates foreign key constraint "history_erc20transfer_ethereum_tx_id_fkey"
```

Worker-0: 304 FK violations (155 unique txs), only 12 inserts succeeded per scan.
Worker-1: 246 FK violations (126 unique txs), 86 inserts succeeded per scan.

### Root Cause

A four-layer silent failure chain:

1. **`call_raw_batch()` (provider.rs:406):** When an individual RPC call within a batch response returns an `"error"` field, it's silently converted to `serde_json::Value::Null` — no logging.

2. **`get_transactions_batch()` (provider.rs:496):** Null results are silently skipped with `continue`, returning a `Vec<EthTransaction>` with fewer items than the input `tx_hashes` — no logging.

3. **ERC20 indexer Step 4 (erc20.rs:209-214):** Iterates over `fetched_txs` and inserts them into `history_ethereumtx`. Has no knowledge of which input hashes were dropped by the RPC.

4. **ERC20 indexer Step 5 (erc20.rs:219-304):** Iterates over ALL `relevant_logs` and tries to INSERT into `history_erc20transfer` with `ethereum_tx_id` pointing to tx hashes that were never inserted. PostgreSQL rejects with FK violation.

**Actual RPC error** (revealed by new logging in v0.1.2):
```
batch RPC: individual call returned error, treating as null
  error="50/second request limit reached - reduce calls per second or upgrade your account"
```

QuickNode was rate-limiting individual calls within batch requests. The batch succeeded overall, but specific `eth_getTransactionByHash` calls within it were rejected.

### How Python Avoids This

In `erc20_events_indexer.py:191`, the Python code calls `self.index_service.txs_create_or_update_from_tx_hashes(tx_hashes)` which is **all-or-nothing**: if any tx receipt is missing from RPC, it raises `TransactionNotFoundException` and aborts the entire batch. Parent `EthereumTx` rows are guaranteed to exist before any child `ERC20Transfer` rows are inserted.

### Fix

**Part A — FK guard (erc20.rs):**

After batch-fetching txs, build a set of "available" tx hashes (known in DB + successfully fetched from RPC). Before inserting each ERC20Transfer, check if the parent tx hash exists in this set. Skip with a debug log if missing.

```rust
// Build set of tx hashes known to exist in history_ethereumtx.
let mut available_tx_hashes: HashSet<Vec<u8>> = HashSet::new();
for hex_hash in &known_txs {
    available_tx_hashes.insert(hex_to_bytes_or_default(hex_hash, 32));
}
for tx in &fetched_txs {
    available_tx_hashes.insert(hex_to_bytes_or_default(&tx.hash, 32));
}

// In the insert loop, before inserting ERC20Transfer:
if !available_tx_hashes.contains(&tx_hash_bytes) {
    debug!(tx = %log.transaction_hash, log_index,
           "skipping ERC20Transfer: parent EthereumTx not available");
    continue;
}
```

**Part B — Debug logging (provider.rs):**

- `call_raw_batch()`: Log individual RPC error messages before converting to null.
- `get_transactions_batch()`: Count skipped txs (null + parse failures), emit a WARN summary.

### Impact

- FK violations dropped from ~550/window to **zero**
- ERC20 insert success rate increased from ~5% to ~20% (remaining skips are rate-limited txs, which will be retried on a future scan once the block range is re-scanned after the 2-hour periodic reindex)
- New diagnostic logging reveals the actual rate-limit root cause, enabling future RPC tuning

---

## Bug 12: SafeAddressCache Incremental Refresh Used Wrong Column

**Severity:** Critical
**Affected file:** `crates/indexer/src/cache.rs`
**Fixed in:** v0.1.1

### Symptom

`index_safe_events` and `index_erc20_events` reported "no Safe contracts to index" despite `history_safecontract` having 1,773+ discovered Safes.

### Root Cause

`SafeAddressCache` used `WHERE created >= $1` for incremental refresh (line 67), but `created` stores the original blockchain timestamp (2024-2025), not the DB insertion time. The `modified` column is set to `NOW()` on insert/update. After the first full load, the incremental query `WHERE created >= <now>` returned zero rows because all `created` timestamps were in the past.

### Fix

Changed `created` to `modified` in the incremental refresh query:

```rust
// Before:
"SELECT address FROM history_safecontract WHERE created >= $1"

// After:
"SELECT address FROM history_safecontract WHERE modified >= $1"
```

### Impact

SafeAddressCache now correctly picks up newly discovered Safes. After the fix, the cache immediately loaded 3,001+ addresses, unblocking both `index_safe_events` and `index_erc20_events`.

---

## Bug 13: Batch RPC Rate Limiting — All Items Sent to One Endpoint

**Severity:** High
**Affected file:** `crates/indexer/src/provider.rs`

### Symptom

After fixing Bug 11 (FK violations), v0.1.2 logs showed the ERC20 indexer was still **skipping ~80% of Transfer events**:

```
get_transactions_batch: some txs returned null from RPC  requested=92 fetched=1 skipped=91
Erc20EventsIndexer: skipped transfers due to missing parent EthereumTx  skipped_missing_tx=188 inserted=41
```

Every individual error was `"50/second request limit reached"` from QuickNode.

### Root Cause

`call_raw_batch()` sends the **entire batch to a single RPC endpoint** — one call to `self.next_url()` picks one URL, then all 92+ items go to that URL:

```rust
let url = self.next_url();              // picks ONE URL
let resp = self.http.post(url)
    .json(&batch)                        // sends ALL 92 items to it
    .send().await?;
```

QuickNode counts each item inside a JSON-RPC batch as a separate request against its 50/sec rate limit. A batch of 92 `eth_getTransactionByHash` calls almost doubles the limit, so ~91 out of 92 get rate-limited.

The round-robin was only effective for individual `call_raw()` calls — batch calls didn't benefit from multi-endpoint distribution.

### How Python Avoids This

Python's Django indexer doesn't use batch RPC for transaction fetches. It calls `txs_create_or_update_from_tx_hashes()` which fetches transactions individually (one `eth_getTransactionByHash` per tx), naturally spreading them over time and across any load-balanced RPCs. The all-or-nothing pattern also means any failure aborts the entire cycle, avoiding partial state.

### Fix (v0.1.3)

Split large batches into **sub-batches of 40 items**, distributed round-robin across all configured RPC endpoints, with a 100ms delay between sub-batches:

```rust
const MAX_SUB_BATCH: usize = 40;
const SUB_BATCH_DELAY_MS: u64 = 100;

for (chunk_idx, chunk) in batch.chunks(Self::MAX_SUB_BATCH).enumerate() {
    if chunk_idx > 0 {
        tokio::time::sleep(Duration::from_millis(Self::SUB_BATCH_DELAY_MS)).await;
    }
    // Round-robin: each sub-batch goes to a different endpoint
    let url = &self.urls[url_idx % self.urls.len()];
    let resp = self.http.post(url).json(&chunk).send().await?;
    // ... parse responses, handle non-array response gracefully ...
}
```

With 3 endpoints and MAX_SUB_BATCH=40:
- A batch of 92 txs → 3 sub-batches of [40, 40, 12] → each goes to a different endpoint
- 40 items/sec per endpoint is well under the 50/sec limit
- 100ms delay between sub-batches prevents burst overlap

Also added graceful handling for entirely-rate-limited sub-batches (when the response isn't even a valid JSON-RPC array — all items are treated as null instead of causing a hard error).

### Production Evidence

**Before (v0.1.2):**
- `requested=92 fetched=1 skipped=91` (99% failure rate)
- 135 QuickNode rate-limit errors per 500-line log window
- `inserted=41, skipped_missing_tx=188` per scan
- ERC20Transfer total: ~1,277 rows after hours of indexing

**After (v0.1.3):**
- `requested=240 fetched=200 skipped=40` → `requested=276 fetched=213 skipped=63` (77–83% success)
- Best scans: `inserted=359, skipped=0` — **100% success** on moderate-density blocks
- Rate-limit errors dropped from 135 → 17 per window (-87%)
- Insert rate: 57–368 per scan (vs 41 before — up to **9x improvement**)
- ERC20Transfer total: **24,607 rows** within minutes of deployment (vs 1,277 before)
- Remaining occasional nulls are from drpc/soniclabs not having certain txs (node sync lag), resolved on next 2-hour reindex cycle
- Added Chainstack as 4th RPC endpoint for further load distribution

---

## Summary Table

| # | Bug | Severity | Root Cause | Files Changed |
|---|-----|----------|-----------|---------------|
| 1 | trace_address collision | Critical | Hardcoded `'[]'` for all events | `safe_events.rs` |
| 2 | Non-atomic inserts | Critical | Individual commits per event | `indexing.rs`, `safe_events.rs` |
| 3 | Missing transaction_index | Low | Field not deserialized from RPC | `provider.rs`, `safe_events.rs` |
| 4 | No scan progress tracking | High | Used `MAX(block_number)` from data table | `indexing.rs` |
| 5 | No storage slot read | High | Missing `eth_getStorageAt` RPC method | `provider.rs`, `tx_processor.rs` |
| 6 | Required fields on L2 events | High | Non-optional threshold/nonce | `safe-protocol/tx_processor.rs` |
| 7 | No setup guard | High | State applied without initial setup | `tx_processor.rs` |
| 8 | Proxy scan not persisted | Medium | Progress never written to DB | `indexing.rs` |
| 9 | Nonce not decoded | Medium | additionalInfo not parsed | `safe_events.rs` |
| 10 | Safe events double-scanning | Medium | Apalis concurrency + lock race | `indexing.rs` |
| 11 | ERC20 FK violations | Critical | Silent RPC null drops + no FK guard | `erc20.rs`, `provider.rs` |
| 12 | SafeAddressCache stale | Critical | Incremental query used `created` not `modified` | `cache.rs` |
| 13 | Batch RPC rate limiting | High | Entire batch sent to one endpoint, exceeding 50/sec | `provider.rs` |
| 14 | ERC20 retroactive captures | High | ERC20 indexer used CURRENT Safe set for historical blocks | `erc20.rs`, `cache.rs` |
| 15 | ERC721 classified as ERC20 | Medium | All Transfer events stored as ERC20 regardless of topic count | `erc20.rs` |
| 16 | approve() ABI collision | Medium | ERC721 overwriting ERC20 in selector HashMap | `tx_decoder.rs` |
| 17 | ModuleTransaction not created | High | execTransactionFromModule treated as no-op | `safe_events.rs`, `tx_processor.rs` |
| — | Stale local workers | Critical | Host processes competing with Docker | Operational (not a code fix) |
| — | Slow proxy sync | Low | Small batch + long interval | `worker.rs`, `indexing.rs` |
| — | ERC20 batch too large | High | Uniform 50k batch; 111k logs/batch on Sonic | `indexing.rs` |
