# SQL Query Parity Analysis: Django vs Rust

> Last updated: 2026-03-12. Tracks every database query in both codebases to assess migration completeness.

## Executive Summary

| Metric | Django (Python) | Rust | Coverage |
|--------|----------------|------|----------|
| **Total distinct query operations** | ~120 | ~92 | **~77%** |
| **Core CRUD (repos)** | ~65 | ~67 | **~100%** |
| **Indexing pipeline** | ~20 | ~20 | **~100%** |
| **API read queries** | ~25 | ~25 | **~100%** |
| **Service-layer queries** | ~15 | ~8 | **~53%** |
| **Management/admin commands** | ~10 | ~2 | **~20%** |
| **Cleanup/maintenance** | ~5 | ~4 | **~80%** |

### Recent fixes (2026-03-12, commit `2b51ebcf`)

| Gap | Fix | Impact |
|-----|-----|--------|
| G6 | `confirmationsRequired` 3-tier fallback | API response correctness |
| G4 | `DelegateRepo::get_for_safe()` + `is_delegate_for_safe()` | Write endpoint security |
| G5 | `DelegateRepo::get_delegates_for_safe_and_owners()` + `remove_delegates_for_owner_in_safe()` | Write endpoint security |
| G1 | `SafeLastStatusRepo::get_or_generate()` | Endpoint resilience |
| G2 | `SafeStatus.last_for_address()` (embedded in G1) | Endpoint resilience |

---

## 1. Fully Covered — Rust Matches Django

### 1.1 EthereumBlock

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| Upsert from block dict | `EthereumBlockManager.create_from_block_dict()` | `INSERT ... ON CONFLICT DO UPDATE` (safe_events, erc20, proxy_factory) | MATCH |
| Get timestamp by hash | `get_timestamp_by_hash()` | `BlockTimestampCache` in-memory + RPC | MATCH (different strategy) |
| Filter not_confirmed | `not_confirmed()` | `SELECT ... WHERE confirmed = false ORDER BY number` (reorg.rs) | MATCH |
| Bulk confirm old blocks | ORM `update(confirmed=True)` | `UPDATE ... SET confirmed = true WHERE confirmed = false AND number <= $1` | MATCH |
| Delete reorged blocks | `filter(number__gte=X).delete()` | `DELETE FROM history_ethereumblock WHERE number >= $1` | MATCH |

### 1.2 EthereumTx

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| Upsert stub | `create_from_tx_dict()` | `INSERT ... ON CONFLICT DO NOTHING` (safe_events.rs) | MATCH |
| Upsert full | `bulk_create_from_generator()` | `INSERT ... ON CONFLICT DO UPDATE` (proxy_factory.rs, erc20.rs) | MATCH |
| Find by tx_hashes | `filter(tx_hash__in=hashes)` | `SELECT * WHERE tx_hash IN (...)` dynamic IN list | MATCH |
| Enrich `_from` | Via tx_processor | `UPDATE ... SET _from = $1 WHERE tx_hash = $2 AND _from = '\x00...'` | MATCH |

### 1.3 InternalTx + InternalTxDecoded

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| Insert from event logs | `bulk_create()` in safe_events_indexer | `INSERT ... ON CONFLICT DO NOTHING RETURNING id` (safe_events.rs) | MATCH |
| Insert from traces | `get_or_create_from_trace()` | `INSERT ... ON CONFLICT DO NOTHING` (internal_tx.rs, 17 cols) | MATCH |
| Insert decoded | `bulk_create()` | `INSERT ... ON CONFLICT (internal_tx_id) DO NOTHING` | MATCH |
| Pending for safe | `pending_for_safe(addr)` with ORDER BY setup-first | `SELECT ... ORDER BY (function_name='setup') DESC, block_number ASC` | MATCH |
| Mark processed | `update(processed=True)` | `UPDATE ... SET processed = TRUE WHERE internal_tx_id = $1` | MATCH |
| Safes pending | `safes_pending_to_be_processed()` | `SELECT DISTINCT safe_address WHERE processed = FALSE` | MATCH |

### 1.4 MultisigTransaction

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| last_nonce (executed) | `exclude(ethereum_tx=None).order_by("-nonce").first()` | `SELECT MAX(nonce) WHERE ethereum_tx_id IS NOT NULL` | MATCH |
| queued | `not_executed().filter(nonce__gt=X)` | `SELECT ... WHERE nonce > $2 AND ethereum_tx_id IS NULL` | MATCH |
| find_by_hash | `get(safe_tx_hash=X)` | `SELECT * WHERE safe_tx_hash = $1` | MATCH |
| list_for_safe (basic) | `filter(safe=X, trusted=X, executed=X)` | NULL-coalescing pattern with `$2::boolean IS NULL OR` | MATCH |
| list_for_safe (filtered, 20 params) | Complex ORM chain | 20-param NULL-coalescing + LEFT JOINs + EXISTS subqueries | MATCH |
| exists_with_nonce | Not in Django ORM directly | `SELECT EXISTS(... WHERE safe=$1 AND nonce=$2)` | RUST EXTRA |
| insert (upsert) | `get_or_create()` in tx_processor | `INSERT ... ON CONFLICT DO UPDATE` (conditional) | MATCH |
| find_by_ethereum_tx_ids | `filter(ethereum_tx__in=ids)` | `SELECT ... WHERE ethereum_tx_id = ANY($2::bytea[])` | MATCH |
| count_unique_nonce | `.distinct("nonce").count()` | `SELECT COUNT(DISTINCT nonce)` | MATCH |
| confirmationsRequired | `with_confirmations_required()` — Case/When + 3 Subqueries | `load_confirmations_required()` — 3-tier: SafeStatus -> SafeLastStatus -> COUNT(confirmations) | MATCH (G6) |

### 1.5 MultisigConfirmation

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| list by tx_hash | `filter(multisig_transaction_hash=X)` | `SELECT * WHERE multisig_transaction_hash = $1 ORDER BY created` | MATCH |
| exists_for_owner | N/A (done in Python) | `SELECT EXISTS(... WHERE hash=$1 AND owner=$2)` | MATCH |
| insert | `get_or_create()` | `INSERT ... ON CONFLICT DO NOTHING` | MATCH |
| upsert (tx_processor) | `get_or_create()` with update | `INSERT ... ON CONFLICT DO UPDATE SET signature, signature_type` | MATCH |

### 1.6 ModuleTransaction

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| list_for_safe (basic) | `filter(safe=X)` | `SELECT * WHERE safe = $1 ORDER BY created DESC` | MATCH |
| list_for_safe (filtered, 6 params) | ORM chain with filters | LEFT JOIN + NULL-coalescing filters | MATCH |
| insert (tx_processor) | `get_or_create()` | `INSERT ... SELECT timestamp FROM history_internaltx` | MATCH |

### 1.7 SafeContract

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| find_by_address | `get(address=X)` | `SELECT * WHERE address = $1` | MATCH |
| creation_info | Complex JOIN via safe_service | `SELECT ... LEFT JOIN ethereumtx LEFT JOIN ethereumblock` | MATCH |
| insert | `create()` in proxy indexer/tx_processor | `INSERT ... ON CONFLICT DO NOTHING` | MATCH |

### 1.8 SafeLastStatus

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| upsert | `update_or_create()` | `INSERT ... ON CONFLICT DO UPDATE WHERE nonce >= existing` | MATCH |
| find_by_address | `get(address=X)` | `SELECT * WHERE address = $1` | MATCH |
| get_or_generate | `get_or_generate()` — fallback: SafeLastStatus -> SafeStatus -> auto-persist | `get_or_generate()` — same chain with JOIN through internaltx+ethereumtx for sort order | MATCH (G1) |
| last_for_address | `SafeStatus.sorted_by_mined().first()` — ORDER BY nonce DESC, block DESC, tx_index DESC, id DESC | Embedded in `get_or_generate()` tier-2 query with matching ORDER BY | MATCH (G2) |
| owners_for_safe | `filter(address=X).values("owners")` | `SELECT owners WHERE address = $1` | MATCH |
| addresses_for_owner | `filter(owners__contains=[addr])` | `WHERE owners @> ARRAY[$1::bytea]` | MATCH |
| addresses_for_module | `filter(enabled_modules__contains=[addr])` | `WHERE enabled_modules @> ARRAY[$1::bytea]` | MATCH |
| safes_for_owner (paginated) | `filter(owners__contains=[addr])` + pagination | COUNT + SELECT with LIMIT/OFFSET | MATCH |
| safes_for_module (paginated) | `filter(enabled_modules__contains=[addr])` + pagination | COUNT + SELECT with LIMIT/OFFSET | MATCH |

### 1.9 SafeStatus

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| insert | `create()` in tx_processor | `INSERT ... ON CONFLICT (internal_tx_id) DO NOTHING` | MATCH |
| get threshold by nonce | Via Subquery/annotation | `SELECT threshold WHERE address=$1 AND nonce=$2 ORDER BY internal_tx_id DESC LIMIT 1` | MATCH |

### 1.10 SafeRelevantTransaction

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| bulk_insert | `bulk_create(ignore_conflicts=True)` | Dynamic multi-row `INSERT ... ON CONFLICT DO NOTHING` | MATCH |
| list_for_safe | `filter(safe=X).order_by("-timestamp")` | COUNT + `SELECT ... ORDER BY timestamp DESC` | MATCH |
| insert from indexers | `get_or_create()` / `bulk_create()` | `INSERT ... ON CONFLICT DO NOTHING` (safe_events, erc20, tx_processor) | MATCH |

### 1.11 Transfers (UNION queries)

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| All transfers (to/from) | ORM UNION of 3 querysets | `build_transfers_union_sql()` — 3-way UNION ALL | MATCH |
| Incoming transfers | ORM UNION filtered by `to=` | `build_incoming_transfers_union_sql()` | MATCH |
| Transfers by tx_ids | ORM filter by `ethereum_tx__in` | `TRANSFERS_BY_TX_IDS_SQL` with `ANY($1::bytea[])` | MATCH |
| Filtered transfers (15 params) | ORM chain | `build_filtered_union_sql()` with dynamic member inclusion | MATCH |

### 1.12 Delegates

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| list (filtered) | `filter(Q(...) \| Q(...))` | NULL-coalescing pattern, 4 optional filters | MATCH |
| insert | `create()` | `INSERT ... ON CONFLICT DO NOTHING` | MATCH |
| upsert | `get_or_create()` + update | SELECT existing -> UPDATE or INSERT | MATCH |
| delete | `filter(...).delete()` | `DELETE ... WHERE delegate=$1 AND delegator=$2` | MATCH |
| get_for_safe | `(safe_contract_id=X OR NULL) AND delegator IN owners AND (expiry NULL OR > now())` | `get_for_safe()` — same WHERE with `ANY($2::bytea[])` for owner array | MATCH (G4) |
| is_delegate_for_safe | `get_for_safe_and_delegate()` | `is_delegate_for_safe()` — adds `delegate = $2` to get_for_safe conditions | MATCH (G4) |
| get_delegates_for_safe_and_owners | `values_list("delegate").distinct()` on get_for_safe result | `get_delegates_for_safe_and_owners()` — `SELECT DISTINCT delegate` | MATCH (G5) |
| remove_delegates_for_owner_in_safe | `filter(safe_contract_id=X, delegator=Y).delete()` | `remove_delegates_for_owner_in_safe()` — scoped DELETE | MATCH (G5) |

### 1.13 Tokens

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| find_by_address | `get(address=X)` | `SELECT ... WHERE address = $1` | MATCH |
| upsert | `get_or_create()` + update | `INSERT ... ON CONFLICT DO UPDATE ... RETURNING *` | MATCH |
| list_filtered | `filter().order_by()` | Dynamic WHERE + ORDER + LIMIT/OFFSET | MATCH |
| find_by_addresses | `filter(address__in=addrs)` | `WHERE address = ANY($1::bytea[])` | MATCH |

### 1.14 SafeMessages + Confirmations

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| find_by_safe | `filter(safe=X)` | `SELECT * WHERE safe = $1 ... LIMIT $2 OFFSET $3` | MATCH |
| find_by_hash | `get(message_hash=X)` | `SELECT * WHERE message_hash = $1` | MATCH |
| create | `create()` | `INSERT ... RETURNING *` | MATCH |
| add_confirmation | `get_or_create()` | `INSERT ... ON CONFLICT DO UPDATE ... RETURNING *` | MATCH |
| count_for_safe | `.count()` | `SELECT COUNT(*) WHERE safe = $1` | MATCH |

### 1.15 Contracts + ABI

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| find_by_address | `get(address=X)` | `SELECT ... WHERE address = $1` | MATCH |
| list (paginated) | `filter().order_by()` | Dynamic ORDER + LIMIT/OFFSET | MATCH |
| count | `.count()` | `SELECT COUNT(*)` | MATCH |
| find ABI by id | `get(id=X)` | `SELECT ... WHERE id = $1` | MATCH |
| find ABI by contract | JOIN lookup | `SELECT ca.* ... INNER JOIN contracts_contract` | MATCH |

### 1.16 Account Abstraction (all 4 models)

All 14 CRUD operations are covered: MATCH on UserOperation, UserOperationReceipt, SafeOperation, SafeOperationConfirmation.

### 1.17 IndexingStatus (with sharding)

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| get block_number | `get(indexing_type=X)` | `SELECT ... WHERE indexing_type=$1 AND shard_id=$2` | MATCH (extended with shard) |
| upsert | `update_or_create()` | `INSERT ... ON CONFLICT DO UPDATE` | MATCH |
| reset | `filter().update()` | `UPDATE ... WHERE block_number > $1` | MATCH |
| FOR UPDATE lock | `select_for_update()` | `SELECT ... FOR UPDATE` | MATCH |
| find_most_behind_shard | N/A | `SELECT shard_id, block_number ORDER BY block_number ASC LIMIT 1` | RUST EXTRA |

### 1.18 Cleanup Jobs

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| remove_not_trusted_txs | `filter(trusted=False).delete()` | `DELETE ... WHERE trusted = false AND safe IN (...) AND safe_tx_hash NOT IN (...)` | MATCH |
| delete_expired_delegates | `filter(expiry_date__lt=now).delete()` | `DELETE ... WHERE expiry_date < NOW()` | MATCH |

### 1.19 Reorg Service

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| Confirm old blocks | `update(confirmed=True)` | `UPDATE ... SET confirmed = true WHERE number <= $1` | MATCH |
| Check unconfirmed | `not_confirmed().order_by("number")` | `SELECT ... WHERE confirmed = false ORDER BY number` | MATCH |
| Rewind ProxyFactory | `filter(tx_block_number__gt=X).update()` | `UPDATE history_proxyfactory SET tx_block_number = $1 WHERE ...` | MATCH |
| Rewind SafeMasterCopy | Same pattern | Same pattern | MATCH |
| Rewind IndexingStatus | `set_erc20_721_indexing_status()` | `UPDATE history_indexingstatus SET block_number = $1 WHERE ...` | MATCH |
| Delete reorged blocks | `filter(number__gte=X).delete()` | `DELETE FROM history_ethereumblock WHERE number >= $1` | MATCH |

### 1.20 Token Background Jobs

| Operation | Django | Rust | Status |
|-----------|--------|------|--------|
| Reset trusted flags | `Token.objects.update(trusted=False)` | `UPDATE tokens_token SET trusted = false` | MATCH |
| Update from token list | `filter(address=X).update(trusted=True, ...)` | `UPDATE ... SET trusted = true, name = CASE ...` | MATCH |
| Fix pool tokens | `filter(name__in=[...]).values_list("address")` | `SELECT address WHERE name IN (...) OR name LIKE '%Pool Token%'` | MATCH |
| Retry metadata | `filter(name='').values_list("address")` | `SELECT address WHERE name = '' OR symbol = '' LIMIT 100` | MATCH |
| Discover from transfers | LEFT JOIN to find uncatalogued | `SELECT DISTINCT ... LEFT JOIN tokens_token t ... WHERE t.address IS NULL LIMIT 200` | MATCH |

---

## 2. Remaining Gaps — Present in Django, Missing in Rust

### 2.1 HIGH — Should Fix

| ID | Django Query | Location | Purpose |
|----|-------------|----------|---------|
| **G11** | `ERC20Transfer.tokens_used_by_address()` | `models.py:540-553` | UNION DISTINCT of token addresses from/to a Safe. Drives balance token discovery in `BalanceService._get_balances()`. |
| **G12** | `ERC721Transfer.erc721_owned_by()` | `models.py:716-765` | Complex LEFT JOIN + COUNT for NFT ownership determination. Required for the collectibles endpoint. |
| **G14** | `IndexService._reprocess()` | `index_service.py:359` | Atomic batch operation: delete MultisigTx, ModuleTx, SafeStatus, SafeLastStatus + reset InternalTxDecoded.processed. Used for admin reindex after data issues. |
| **G15** | `IndexService.fix_out_of_order()` | `index_service.py:404` | Reset processed status + delete SafeStatus for out-of-order decoded txs. Self-healing data integrity repair. |

### 2.2 MEDIUM — Nice to Have

| ID | Django Query | Location | Purpose |
|----|-------------|----------|---------|
| **G3** | `SafeStatus.last_for_every_address()` | `models.py:2399` | `DISTINCT ON (address)` — one row per Safe. Analytics/admin use only. |
| **G7** | `last_valid_transaction()` | `models.py:1449-1491` | Complex: unnest(owners) + signature type validation + nonce ordering. Used in some admin/export flows. |
| **G8** | `safes_with_number_of_transactions_executed()` | `models.py:1498` | `GROUP BY safe, COUNT(*)`. Analytics endpoint only. |
| **G9** | `not_indexed_metadata_contract_addresses()` | `models.py:1504` | Addresses with `to` not yet in Contract table. Feeds background ABI fetch job. |
| **G10** | `ERC20Transfer.fast_count()` | `models.py:562-578` | Optimized bidirectional count using dual subqueries summed together. Used as balance cache key. |
| **G13** | `InternalTx.ether_txs_for_address().count()` | `models.py:985-1010` | Ether transfer count for a Safe address. Used as balance cache key. |
| **G16** | `out_of_order_for_safe()` | `models.py:1271-1290` | EXISTS subquery: checks for unprocessed decoded txs timestamped before already-processed ones. Data integrity guard. |
| **G17** | `MultisigTx reorg reset` | `reorg_service.py:165` | `UPDATE SET signatures=None, failed=None WHERE ethereum_tx=None AND failed IS NOT NULL`. Resets pending tx state after chain reorg. |

### 2.3 LOW — Admin/Diagnostic Only

| ID | Django Query | Purpose |
|----|-------------|---------|
| **G22** | `account_abstraction_txs()` raw JSONB query | AA indexing (4337 UserOp topic search in tx logs) |
| **G23** | `reindex_master_copies` management command | CLI batch reindex of master copies from a given block |
| **G24** | `process_txs_again` management command | Admin reprocess of all decoded txs |
| **G25** | `check_index_problems` management command | Multiple COUNT + filter diagnostics for index health |
| **G26** | `validate_tx_integrity` management command | Aggregate validation checks across tables |
| **G27** | `bind_confirmations` management command | One-time fix to link orphan confirmations |

### 2.4 Architectural Differences (Not Gaps)

These Django queries have no direct Rust equivalent because the indexing architecture changed from per-address cursor tracking to per-shard `IndexingStatus`. Both achieve the same goal.

| ID | Django Query | Rust Equivalent |
|----|-------------|----------------|
| **G18** | `EthereumIndexer.get_from_block_number()` — `MIN(tx_block_number)` per-address | `IndexingStatus` table with shard-based scanning |
| **G19** | `get_almost_updated_addresses()` — addresses near scan head | Shard-based scanning (all addresses advance together) |
| **G20** | `get_not_updated_addresses()` — addresses behind scan head | Shard-based scanning |
| **G21** | `update_monitored_addresses()` — per-address progress UPDATE | Per-shard `IndexingStatus` upsert |

---

## 3. Rust-Only Queries (Not in Django)

| Query | Location | Purpose |
|-------|----------|---------|
| `find_most_behind_shard()` | `indexing_status.rs` | Work-stealing: find idle shards |
| `get_block_number_for_update()` | `indexing_status.rs` | `SELECT ... FOR UPDATE` row-level lock |
| `exists_with_nonce()` | `multisig_transaction.rs` | Nonce collision check (Phase A hardening) |
| `delete_by_hash()` | `multisig_transaction.rs` | Single-row delete (v2 delete endpoint) |
| `find_erc20_by_tx_and_log()` | `transfer.rs` | Point lookup for individual transfer |
| `find_erc721_by_tx_and_log()` | `transfer.rs` | Point lookup for individual transfer |
| `find_ether_by_tx_and_trace()` | `transfer.rs` | Point lookup for individual transfer |
| `count_unique_nonce_filtered()` | `multisig_transaction.rs` | v2 endpoint distinct nonce with full filters |
| Adaptive threshold persistence | `block_range.rs` | Redis-based adaptive block range limits |
| `SafeAddressCache` incremental refresh | `cache.rs` | In-memory Safe address set for fast filtering |

---

## 4. Query Pattern Comparison

| Pattern | Django | Rust | Winner |
|---------|--------|------|--------|
| Optional filters | `if x: qs = qs.filter(x=val)` (Python branching) | `$N::type IS NULL OR column = $N` (single SQL) | Rust (1 query plan) |
| Pagination | `LimitOffsetPagination` (2 queries) | COUNT + SELECT LIMIT/OFFSET (2 queries) | Tie |
| Upsert | `get_or_create()` + `.save()` (2 round-trips) | `INSERT ... ON CONFLICT DO UPDATE` (1 round-trip) | Rust |
| Bulk insert | `bulk_create(ignore_conflicts=True)` | Multi-row INSERT with dynamic placeholders | Tie |
| Array containment | `filter(owners__contains=[addr])` | `owners @> ARRAY[$1::bytea]` | Tie (GIN) |
| UNION transfers | ORM `.union()` | Raw `UNION ALL` SQL | Tie |
| Subqueries | `Subquery(OuterRef(...))` | `EXISTS (SELECT 1 ...)` inline | Tie |
| Caching | `@cache_memoize`, `@lru_cache`, Django cache | In-memory caches + Redis | Tie |
| Delegate auth | 3-step ORM chain with Q objects | Single SQL with `ANY($2::bytea[])` + `OR IS NULL` | Rust (1 query) |
| Threshold fallback | Nested Case/When with 3 Subqueries (per-row annotation) | 3 sequential queries (per-row in handler loop) | Django (1 query vs N+1) |

---

## 5. Fix Priority — Next Steps

| Priority | Gap | Effort | Description |
|----------|-----|--------|-------------|
| 1 | **G11** | Small | `tokens_used_by_address()` — UNION DISTINCT of token addresses. Needed for balance endpoint token discovery. |
| 2 | **G12** | Medium | `erc721_owned_by()` — LEFT JOIN + COUNT ownership query. Needed if collectibles endpoint is enabled. |
| 3 | **G14 + G15** | Medium | Admin reprocess + out-of-order fix. Critical for operational recovery but not runtime. |
| 4 | **G9** | Small | `not_indexed_metadata_contract_addresses()` — feeds background ABI fetch. Easy SELECT with NOT EXISTS. |
| 5 | **G17** | Small | Reorg reset of pending MultisigTx signatures. One UPDATE statement in `recover_from_reorg()`. |

---

## 6. Fix Log

| Date | Gaps Fixed | Commit | Details |
|------|-----------|--------|---------|
| 2026-03-12 | G1, G2, G4, G5, G6 | `2b51ebcf` | **G6**: `load_confirmations_required()` gained tier-3 COUNT(confirmations) fallback, matching Django's `with_confirmations_required()`. All 6 call sites across `multisig_txs.rs`, `transactions.rs`, `v2_transactions.rs` updated to pass `safe_tx_hash`. **G4+G5**: `DelegateRepo` gained 4 new methods (`get_for_safe`, `is_delegate_for_safe`, `get_delegates_for_safe_and_owners`, `remove_delegates_for_owner_in_safe`). Propose endpoint and v2 delete endpoint now use proper delegate authorization with safe-scope/global, owner membership, and expiry validation. **G1+G2**: `SafeLastStatusRepo::get_or_generate()` implements the Django fallback chain (SafeLastStatus -> SafeStatus with JOINed sort order -> auto-persist). Wired into `/safes/{addr}/` endpoint via `safes.rs`. |
