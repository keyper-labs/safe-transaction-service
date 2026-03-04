# QA Phase 2: Database Layer Audit Report

**Date**: 2026-03-04
**Auditor**: qa-database agent
**Overall Confidence**: Medium-High

The migration SQL, Rust model structs, and repository queries are largely correct and well-crafted. One semantic bug was found in `MultisigTransactionRepo::queued()`. Two model files have incorrect doc comments. Two simple models (`IndexingStatus`, `Chain`) are missing from the Rust crate. All 45 tests pass (35 unit + 10 integration).

---

## 1. Integration Test Results

```
test result: ok. 35 passed; 0 failed; 0 ignored; 0 measured  (unit tests)
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured  (integration tests)
```

All tests pass. Tests cover:
- Migration idempotency
- Schema column type verification via `information_schema`
- EthereumBlock round-trip (BYTEA, NUMERIC(80,0), TIMESTAMPTZ)
- MultisigTransaction round-trip (U256 max value, JSONB origin)
- SafeLastStatus upsert idempotency (INSERT + UPDATE)
- `last_nonce` filtering to executed-only txs
- `queued` nonce filtering (strictly greater than)
- `pending_for_safe` ordering (`setup` first, then block_number ASC)
- `bulk_insert` deduplication via ON CONFLICT DO NOTHING
- GIN index validity on owners array

---

## 2. Schema Verification: Migration SQL vs Python Models

| # | Table | Status | Notes |
|---|-------|--------|-------|
| 1 | `history_ethereumblock` | PASS | All columns, types, indexes, partial index on `confirmed=FALSE` match |
| 2 | `history_ethereumtx` | PASS | FK `block_id`, `_from`, quoted `"to"`, JSONB[] logs, TimeStampedModel fields all correct |
| 3 | `history_proxyfactory` | PASS | MonitoredAddress fields match |
| 4 | `history_safemastercopy` | PASS | MonitoredAddress + version/deployer/l2 match |
| 5 | `history_safecontract` | PASS | FK, auto_now_add created, banned partial index match |
| 6 | `history_internaltx` | PASS | All 16 columns match. UNIQUE on (ethereum_tx_id, trace_address). Partial indexes for ether transfers match |
| 7 | `history_internaltxdecoded` | PASS | PK=FK on internal_tx_id. 4 partial indexes match Python Meta.indexes |
| 8 | `history_multisigtransaction` | PASS | All 21 columns match. Composite index (safe, nonce DESC, created DESC) matches |
| 9 | `history_moduletransaction` | PASS | PK=FK on internal_tx_id. Covering index with INCLUDE matches |
| 10 | `history_multisigconfirmation` | PASS | UNIQUE on (multisig_transaction_hash, owner) matches |
| 11 | `history_safestatus` | PASS | PK=internal_tx_id. UNIQUE (internal_tx_id, address). BYTEA[] for owners/enabled_modules |
| 12 | `history_safelastatus` | PASS | PK=address. UNIQUE internal_tx_id. GIN indexes on owners and enabled_modules match |
| 13 | `history_saferelevantransaction` | PASS | Django typo preserved. UNIQUE (ethereum_tx_id, safe). Composite index matches |
| 14 | `history_erc20transfer` | PASS | All columns and 5 indexes match TokenTransfer.Meta |
| 15 | `history_erc721transfer` | PASS | All columns and 5 indexes match TokenTransfer.Meta |
| 16 | `history_safecontractdelegate` | PASS | UNIQUE (safe_contract_id, delegate, delegator). All 4 indexes match |
| 17 | `history_indexingstatus` | PASS | Simple 2-column table matches |
| 18 | `history_chain` | PASS | Single-column table matches |

### Minor Schema Notes

- **CHECK constraints omitted**: Django's `PositiveSmallIntegerField` and `PositiveIntegerField` emit `CHECK (value >= 0)` constraints. These are omitted from the migration SQL. This is acceptable since the Rust application layer controls the values, but could allow negative values if data is inserted directly.
- **Django table name typos correctly preserved**: `history_safelastatus` (not `safelaststatus`) and `history_saferelevantransaction` (not `saferelevantaransaction`).

---

## 3. Rust Model Structs vs Migration

| # | Model | Status | Notes |
|---|-------|--------|-------|
| 1 | `EthereumBlock` | PASS | All 7 fields match columns exactly |
| 2 | `EthereumTx` | PASS | `#[sqlx(rename = "_from")]` and `#[sqlx(rename = "type")]` correctly applied |
| 3 | `ProxyFactory` | PASS | 3 fields match |
| 4 | `SafeMasterCopy` | PASS | 6 fields match |
| 5 | `SafeContract` | PASS | 4 fields match |
| 6 | `InternalTx` | PASS | 16 fields match. `#[sqlx(rename = "_from")]` correct. `tx_type` matches column name directly (no rename needed) |
| 7 | `InternalTxDecoded` | PASS | 5 fields match |
| 8 | `MultisigTransaction` | PASS | 21 fields match. `to` field needs no rename since `sqlx::FromRow` maps by column name |
| 9 | `ModuleTransaction` | PASS | 10 fields match |
| 10 | `MultisigConfirmation` | PASS | 9 fields match |
| 11 | `SafeStatus` | PASS | 9 fields match. `Vec<Vec<u8>>` for BYTEA[] correct |
| 12 | `SafeLastStatus` | PASS | 9 fields match. Same structure as SafeStatus |
| 13 | `SafeRelevantTransaction` | PASS | 4 fields match |
| 14 | `Erc20Transfer` | PASS | 9 fields match. `#[sqlx(rename = "_from")]` correct |
| 15 | `Erc721Transfer` | PASS | 9 fields match. `#[sqlx(rename = "_from")]` correct |
| 16 | `SafeContractDelegate` | PASS | 8 fields match |
| -- | `IndexingStatus` | MISSING | No Rust model struct exists for `history_indexingstatus` |
| -- | `Chain` | MISSING | No Rust model struct exists for `history_chain` |

### Doc Comment Issues (non-functional)

1. **`safe_last_status.rs` line 3**: Says `history_safelaststatus` but correct table name is `history_safelastatus` (Django typo -- one 't')
2. **`safe_relevant_transaction.rs` line 3**: Says `history_saferelevanthttptransaction` but correct table name is `history_saferelevantransaction`

---

## 4. Repository Query Correctness

### 4.1 `MultisigTransactionRepo::last_nonce` -- PASS

| Aspect | Python | Rust | Match |
|--------|--------|------|-------|
| Filter | `exclude(ethereum_tx=None)` | `ethereum_tx_id IS NOT NULL` | Yes |
| Aggregation | `order_by("-nonce").values("nonce").first()` | `SELECT MAX(nonce)` | Semantically equivalent |
| Safe filter | `filter(safe=safe_address)` | `WHERE safe = $1` | Yes |
| Return type | `int \| None` | `Option<BigDecimal>` | Correct mapping |

### 4.2 `MultisigTransactionRepo::queued` -- BUG FOUND

| Aspect | Python | Rust | Match |
|--------|--------|------|-------|
| Executed filter | `not_executed()` = `ethereum_tx IS NULL` | **Missing** | **NO** |
| Nonce source | Computed via subquery (max executed nonce, defaults to -1) | Passed as parameter | Different approach |
| Nonce comparison | `nonce > max_executed_nonce` | `nonce > $2` | Yes (if correct nonce provided) |
| Safe filter | `filter(safe=safe_address)` | `WHERE safe = $1` | Yes |

**Bug**: The Rust `queued()` query does not filter for `ethereum_tx_id IS NULL`. It returns both executed and unexecuted transactions with nonce > current_nonce. The Python version explicitly returns only `not_executed()` (i.e., `ethereum_tx IS NULL`) transactions.

**Fix required**: Add `AND ethereum_tx_id IS NULL` to the WHERE clause:
```sql
SELECT *
FROM history_multisigtransaction
WHERE safe = $1
  AND nonce > $2
  AND ethereum_tx_id IS NULL
ORDER BY nonce ASC
```

### 4.3 `InternalTxDecodedRepo::pending_for_safe` -- PASS

| Aspect | Python | Rust | Match |
|--------|--------|------|-------|
| Filter | `processed=False`, `safe_address=safe_address` | `itd.processed = FALSE`, `itd.safe_address = $1` | Yes |
| Order | setup first (Case/When), then block_number, transaction_index, internal_tx_id | `(itd.function_name = 'setup') DESC`, then block_number ASC, transaction_index ASC, internal_tx_id ASC | Yes |
| Joins | `select_related("internal_tx__ethereum_tx")` | `INNER JOIN history_internaltx`, `INNER JOIN history_ethereumtx` | Yes |

The boolean expression `(itd.function_name = 'setup') DESC` correctly maps to Python's `Case(When(function_name="setup", then=0), default=1)` with ascending order, since TRUE (1) > FALSE (0) and DESC puts TRUE first.

### 4.4 `SafeLastStatusRepo::upsert` -- PASS

| Aspect | Python | Rust | Match |
|--------|--------|------|-------|
| Method | `update_or_create(address=..., defaults={...})` | `INSERT ... ON CONFLICT (address) DO UPDATE SET ...` | Semantically equivalent |
| Conflict key | `address` (PK) | `address` | Yes |
| Updated fields | All fields except address | All fields except address via `EXCLUDED` | Yes |

The Rust UPSERT is actually more efficient than Django's `update_or_create` which does a SELECT then INSERT or UPDATE.

### 4.5 `SafeRelevantTransactionRepo::bulk_insert` -- PASS

| Aspect | Python | Rust | Match |
|--------|--------|------|-------|
| Method | `bulk_create(ignore_conflicts=True)` | `INSERT ... ON CONFLICT DO NOTHING` | Yes |
| Conflict handling | `ignore_conflicts=True` -> ON CONFLICT DO NOTHING | `ON CONFLICT DO NOTHING` | Yes |
| Batching | Django handles batching | Single multi-row INSERT | Rust is more efficient |

### 4.6 `SafeLastStatusRepo::addresses_for_owner` -- PASS

| Aspect | Python | Rust | Match |
|--------|--------|------|-------|
| Filter | `owners__contains=[owner_address]` -> `owners @> ARRAY[...]` | `$1 = ANY(owners)` | Semantically equivalent for single values |
| GIN index usage | Uses `@>` operator (GIN-optimized) | `= ANY()` (GIN may not be used) | See note |

**Note**: `@>` (array contains) is directly supported by GIN indexes, while `= ANY()` may not use the GIN index as efficiently. For correctness they are equivalent, but for performance, `$1 = ANY(owners)` might cause a sequential scan on large tables instead of using the GIN index. Consider changing to `owners @> ARRAY[$1::bytea]` for GIN index utilization. This is a performance consideration, not a correctness bug.

### 4.7 `SafeLastStatusRepo::addresses_for_module` -- PASS (same note as 4.6)

---

## 5. Missing Items

### 5.1 Missing Rust Models
- `IndexingStatus` -- needed for tracking ERC20/721 indexing block progress
- `Chain` -- needed for chain ID validation

### 5.2 Missing Repository Methods (compared to Python managers)

These Python manager/queryset methods have no Rust repository equivalent yet:
- `EthereumBlockManager.get_or_create_from_block_dict()` -- block upsert from RPC data
- `EthereumBlockQuerySet.not_confirmed()` -- reorg detection
- `InternalTxManager.store_internal_txs_and_decoded_in_db()` -- batch insert with fallback
- `InternalTxDecodedManager.out_of_order_for_safe()` -- out-of-order detection
- `MultisigTransactionManager.last_valid_transaction()` -- signature validation
- `MultisigTransactionQuerySet.with_confirmations_required()` -- threshold annotation
- `SafeLastStatusManager.get_or_generate()` -- fallback generation from SafeStatus
- `SafeStatusQuerySet.sorted_by_mined()` / `last_for_address()` -- historical status queries

These are expected to be implemented in later phases.

---

## 6. Bugs Found

### Bug 1: `MultisigTransactionRepo::queued()` missing `ethereum_tx_id IS NULL` filter

**File**: `rust-rewrite/crates/common/src/repositories/multisig_transaction.rs:41-56`
**Severity**: High
**Impact**: Returns executed transactions mixed with queued ones, leading to incorrect API responses

The Python `queued()` method filters for `not_executed()` which means `ethereum_tx IS NULL`. The Rust version omits this filter, returning all transactions (both executed and unexecuted) with nonce > current_nonce.

**Not fixed** (leaving for the development team since it requires a code change decision about whether to also compute max nonce internally or keep the two-step approach).

### Bug 2 (cosmetic): Incorrect doc comments

**File**: `rust-rewrite/crates/common/src/models/safe_last_status.rs:3`
- Says `history_safelaststatus`, should be `history_safelastatus`

**File**: `rust-rewrite/crates/common/src/models/safe_relevant_transaction.rs:3`
- Says `history_saferelevanthttptransaction`, should be `history_saferelevantransaction`

**Not fixed** (cosmetic only).

---

## 7. Remaining Risks

| Risk | Severity | Description |
|------|----------|-------------|
| `queued()` bug | High | Returns executed txs -- must fix before API layer uses this |
| GIN index perf | Medium | `= ANY()` may not use GIN index; consider `@>` operator |
| Missing CHECK constraints | Low | No `CHECK >= 0` for PositiveSmallIntegerField/PositiveIntegerField equivalents |
| Missing models | Low | `IndexingStatus` and `Chain` models needed for later phases |
| No transaction/atomicity | Medium | Repositories don't use database transactions for multi-step operations (e.g., insert InternalTx + InternalTxDecoded atomically) |
| No migration versioning | Low | Single SQL file; no incremental migration framework yet |

---

## 8. Summary

The Phase 2 database layer is well-implemented with careful attention to Django's naming conventions, type mappings, and index structures. The 18-table migration SQL accurately reproduces the Django ORM schema. The Rust model structs correctly map all columns with appropriate `sqlx` annotations. The one significant bug (`queued()` missing filter) needs to be fixed before the API layer is built on top of it. Integration tests provide good coverage of the critical paths. Overall confidence is **Medium-High**.
