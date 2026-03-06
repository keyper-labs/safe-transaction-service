# Fix DB Parity Bugs DB-1 through DB-8

## Context

The `db_parity_check.py` tool (already built and committed) found **8 code bugs**
in the Rust indexer by comparing the Python (reference) and Rust databases row-by-row.
These bugs cause incorrect data in `history_internaltx`, `history_internaltxdecoded`,
`history_saferelevanttransaction`, `history_safecontract`, and `history_safemessageconfirmation`.

The Python indexer is the reference implementation. All Rust field values must match
what Python produces for the same blockchain events.

### Why the API parity check didn't catch these

| Bug | Why hidden from API parity |
|-----|--------------------------|
| DB-1,2,3 | `InternalTx` fields (`gas`, `to`, `call_type`) not exposed by any endpoint |
| DB-4 | `InternalTx.timestamp` not in API responses |
| DB-5 | `SafeRelevantTransaction.timestamp` used for ordering only; API compares schemas not values |
| DB-6 | API works around it with `COALESCE(eb.timestamp, sc.created)` in the SQL JOIN |
| DB-7 | `arguments` JSON consumed by TxProcessor internally, not returned by API; extra keys don't break processing |
| DB-8 | 0 rows in both DBs — no data to compare |

---

## Bugs to Fix

| ID | Table | Column(s) | Python value | Rust value (wrong) |
|----|-------|-----------|-------------|-------------------|
| DB-1 | `history_internaltx` | `gas` | `50000` | `0` |
| DB-2 | `history_internaltx` | `to` | `0x0000...0000` (NULL_ADDRESS) | Safe's own address |
| DB-3 | `history_internaltx` | `call_type` | `1` (DELEGATE_CALL) | `NULL` |
| DB-4 | `history_internaltx` | `timestamp` | real block timestamp | `NOW()` (server time) |
| DB-5 | `history_saferelevanttransaction` | `timestamp` | real block timestamp | inherited from wrong InternalTx |
| DB-6 | `history_safecontract` | `created` | real block timestamp | `NOW()` (server time) |
| DB-7 | `history_internaltxdecoded` | `arguments` | decoded named params | raw event data with hex topics |
| DB-8 | `history_safemessageconfirmation` | `signature` | `bytea` | `text` |

DB-5 is a cascading effect — `insert_relevant_tx()` pulls `timestamp` from `history_internaltx`,
which is already wrong (DB-4). Fixing DB-4 automatically fixes DB-5.

---

## Files to Modify

| File | Changes |
|------|---------|
| `crates/indexer/src/indexers/safe_events.rs` | Fix DB-1, DB-2, DB-3, DB-4, DB-7 |
| `crates/indexer/src/indexers/proxy_factory.rs` | Fix DB-6 |
| `migrations/20240102_safe_messages.sql` | Fix DB-8 |
| `crates/common/src/models/safe_message.rs` | Update Rust model type |
| `crates/common/src/repositories/safe_message.rs` | Update query bindings |
| `crates/api/src/routes/safe_messages.rs` | Update serialization |
| `crates/worker/src/jobs/indexing.rs` | Pass block timestamp to `process_log` |
| `crates/worker/tests/integration_indexing.rs` | Update test calls |

---

## Fix Details

### Fix 1 — DB-1, DB-2, DB-3, DB-4: InternalTx INSERT (`safe_events.rs:152-168`)

**Current SQL (line 157):**
```sql
INSERT INTO history_internaltx
    (ethereum_tx_id, timestamp, block_number, _from, gas, data, "to", value, gas_used, tx_type, trace_address)
VALUES
    ($1, NOW(), $2, $3, 0, '\x', $3, 0, 0, 0, $4)
```

**Fixed SQL:**
```sql
INSERT INTO history_internaltx
    (ethereum_tx_id, timestamp, block_number, _from, gas, data, "to", value, gas_used, tx_type, call_type, trace_address)
VALUES
    ($1, $2, $3, $4, 50000, '\x', $5, 0, 50000, 0, 1, $6)
```

Changes:
- `NOW()` → `$2` (block timestamp, fetched via RPC)
- `gas` from `0` → `50000` (matches Python's `_get_internal_tx_from_decoded_element`)
- `gas_used` from `0` → `50000` (matches Python)
- `"to"` from `$3` (safe address) → `$5` (NULL_ADDRESS = `\x0000000000000000000000000000000000000000`)
- Add `call_type` column with value `1` (DELEGATE_CALL)
- Shift bind parameters: `$1`=tx_hash, `$2`=block_timestamp, `$3`=block_number, `$4`=safe_addr, `$5`=null_addr, `$6`=trace_address

**Block timestamp retrieval:**

Add a `fetch_block_timestamp` helper to `SafeEventsIndexer`:
```rust
async fn fetch_block_timestamp(&self, block_number: u64) -> DateTime<Utc> {
    match self.client.get_block_by_number(block_number).await {
        Ok(block) => {
            let ts_hex = block.timestamp.strip_prefix("0x").unwrap_or(&block.timestamp);
            let ts_secs = u64::from_str_radix(ts_hex, 16).unwrap_or(0);
            DateTime::from_timestamp(ts_secs as i64, 0).unwrap_or_else(|| Utc::now())
        }
        Err(_) => Utc::now(),
    }
}
```

**Signature change for `process_log`:**
```rust
// Before:
pub async fn process_log(&self, log: &EthLog, conn: &mut sqlx::PgConnection) -> Result<(), IndexerError>
// After:
pub async fn process_log(&self, log: &EthLog, block_timestamp: DateTime<Utc>, conn: &mut sqlx::PgConnection) -> Result<(), IndexerError>
```

**Caller update** (`indexing.rs:125-130`):
```rust
// Group logs by block number, fetch timestamp per unique block
let mut block_timestamps: HashMap<u64, DateTime<Utc>> = HashMap::new();
for log in &logs {
    let bn = parse_hex_u64(&log.block_number).unwrap_or(0);
    if !block_timestamps.contains_key(&bn) {
        block_timestamps.insert(bn, indexer.fetch_block_timestamp(bn).await);
    }
}
for log in &logs {
    let bn = parse_hex_u64(&log.block_number).unwrap_or(0);
    let ts = block_timestamps[&bn];
    indexer.process_log(log, ts, &mut *tx).await?;
}
```

### Fix 2 — EthereumBlock INSERT (`safe_events.rs:121-131`)

**Current SQL:**
```sql
INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
VALUES ($1, 0, 0, NOW(), $2, $3, false)
ON CONFLICT (number) DO NOTHING
```

**Fixed SQL — use `block_timestamp` parameter instead of `NOW()`:**
```sql
VALUES ($1, 0, 0, $2, $3, $4, false)
```

### Fix 3 — DB-6: SafeContract `created` (`proxy_factory.rs:336-356`)

**Current SQL (line 341):**
```sql
VALUES ($1, $2, NOW(), false, ...)
```

**Fix:** Replace `NOW()` with block timestamp fetched via RPC.
Add same `fetch_block_timestamp` helper (or extract to shared module).

### Fix 4 — DB-7: InternalTxDecoded `arguments` (`safe_events.rs:268-281`)

**Current `build_args_json`:**
```rust
fn build_args_json(log: &EthLog) -> serde_json::Value {
    serde_json::json!({
        "topics": log.topics,
        "data": log.data,
        "address": log.address,
        "blockNumber": log.block_number,
        "transactionHash": log.transaction_hash,
        "logIndex": log.log_index,
    })
}
```

**Fix:** Return empty JSON object. The event-specific decoders already produce correct named parameters:
```rust
fn build_args_json(_log: &EthLog) -> serde_json::Value {
    serde_json::json!({})
}
```

Decode coverage (all event types produce correct named fields):
- `setup` → `_owners`, `_threshold`, `fallbackHandler`
- `addOwnerWithThreshold` → `owner`, `_threshold`
- `removeOwner` → `owner`, `_threshold`
- `changeThreshold` → `_threshold`
- `changeMasterCopy` → `_masterCopy`
- `setFallbackHandler` → `handler`
- `setGuard` → `guard`
- `enableModule`/`disableModule` → `module`
- `approveHash` → `hashToApprove`, `owner`
- `execTransaction` → all SafeMultiSigTransaction fields
- `execTransactionFromModule` → `module`

### Fix 5 — DB-8: SafeMessageConfirmation `signature` type

**Migration:** `migrations/20240102_safe_messages.sql` line 19: `TEXT` → `BYTEA`

**Model:** `crates/common/src/models/safe_message.rs`: `signature: String` → `signature: Vec<u8>`

**Repo/API:** Update bindings and serialization to handle bytes ↔ hex conversion.

---

## Execution Order

1. **DB-8** (schema-only, lowest risk) — migration + model changes
2. **DB-7** (simple code change) — `build_args_json` returns `{}`
3. **DB-1, DB-2, DB-3, DB-4** (core fix) — InternalTx INSERT + block timestamp
4. **DB-6** (proxy_factory) — SafeContract `created` timestamp
5. **EthereumBlock timestamp** (part of DB-4) — fix the block INSERT too

After all fixes: **re-index from scratch** to populate correct data.

---

## Verification

### 1. Unit tests
```bash
cd rust-rewrite && cargo test --workspace
```

### 2. Integration test (requires DB + RPC)
```bash
cd rust-rewrite && docker-compose up -d
DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test \
REDIS_URL=redis://localhost:6380 \
  cargo test --workspace -- --include-ignored
```

### 3. Re-index and DB parity check
```bash
python rust-rewrite/scripts/db_parity_check.py \
  --python-dsn "postgres://postgres:vB7Lg7NzkLv5PFWky5EbxbthNa62Ntrw@34.34.159.97:5432/postgres_creator-testnet" \
  --rust-dsn "postgresql://postgres:postgres@localhost:5433/safe_tx_test"
```

Expected: DB-1 through DB-8 resolved. Remaining diffs limited to auto-increment IDs, seed data, indexing lag.

### 4. API parity check
```bash
python rust-rewrite/scripts/parity_check.py
```
