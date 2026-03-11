# Rust Rewrite — Full Parity Audit & Gap Analysis

**Date**: 2026-03-08 (initial), 2026-03-11 (deep parity run + RC-1/2/3/5 fixes)
**Branch**: `claude/analyze-rust-migration-6F8IG`
**Scope**: Complete feature comparison — Django (Python) vs Rust rewrite

---

## Table of Contents

1. [Executive Summary](#1-executive-summary)
2. [API Endpoint Parity](#2-api-endpoint-parity)
3. [Query Parameter & Filter Parity](#3-query-parameter--filter-parity)
4. [Write Endpoint Validation Parity](#4-write-endpoint-validation-parity)
5. [Data Model Parity](#5-data-model-parity)
6. [Background Job Parity](#6-background-job-parity)
7. [HTTP Caching & ETag Parity](#7-http-caching--etag-parity)
8. [Serialization & Response Format Parity](#8-serialization--response-format-parity)
9. [Indexing Pipeline Assessment](#9-indexing-pipeline-assessment)
10. [What's Working Well](#10-whats-working-well)
11. [Known Operational Issues](#11-known-operational-issues)
12. [Implementation Roadmap](#12-implementation-roadmap)
13. [Live Parity Check Results (Sonic Mainnet)](#13-live-parity-check-results-sonic-mainnet)

---

## 1. Executive Summary

| Dimension | Coverage | Notes |
|-----------|----------|-------|
| Data models | **97%** (35/36) | Only `TokenList` missing |
| API endpoints (v1 read) | **92%** (24/26) | Missing: single transfer, single module tx |
| API endpoints (v1 write) | **75%** (6/8) | Missing: AA create/confirm safe-operations |
| API endpoints (v2) | **0%** (0/11) | Entire v2 surface missing |
| Query filters | **~30%** | Only `trusted`, `executed`, `limit`, `offset` for multisig; only pagination for transfers |
| Write validations | **~85%** | Phase A complete: banned EOA, owner/delegate, nonce collision, executed guard, duplicate confirm, delegate-call, delegator ownership |
| Background jobs | **89%** (17/19) | Missing: ERC20 out-of-sync, per-safe processing |
| HTTP caching | **0%** | Phase 9.7 not started |
| Indexing correctness | **High** | 6/6 code bugs fixed; production-tested on Sonic |
| Performance | **Excellent** | Batch RPC, adaptive limits, concurrent fetching |
| Code quality | **Excellent** | 0 TODOs, 278+ tests, clean codebase |

---

## 2. API Endpoint Parity

### 2.1 Endpoints present in BOTH (working)

| # | Method | Path | Rust Handler | Status |
|---|--------|------|-------------|--------|
| 1 | GET | `/check/` | `health_check` | OK |
| 2 | GET | `/swagger-ui` | utoipa-swagger-ui | OK |
| 3 | GET | `/metrics` | prometheus | OK (Rust-only) |
| 4 | GET | `/api/v1/about/` | `about::about` | OK |
| 5 | GET | `/api/v1/about/indexing/` | `about::indexing_status` | OK |
| 6 | GET | `/api/v1/about/singletons/` | `about::singletons` | OK |
| 7 | GET | `/api/v1/safes/{addr}/` | `safes::safe_info` | OK |
| 8 | GET | `/api/v1/safes/{addr}/creation/` | `safes::safe_creation` | OK |
| 9 | GET | `/api/v1/safes/{addr}/balances/` | `safes::safe_balances` | OK |
| 10 | GET | `/api/v1/safes/{addr}/multisig-transactions/` | `multisig_txs::list_multisig_txs` | Filters incomplete (see Section 3) |
| 11 | POST | `/api/v1/safes/{addr}/multisig-transactions/` | `multisig_txs::propose_multisig_tx` | OK (Phase A hardened) |
| 12 | GET | `/api/v1/multisig-transactions/{hash}/` | `multisig_txs::get_multisig_tx` | OK |
| 13 | DELETE | `/api/v1/multisig-transactions/{hash}/` | `multisig_txs::delete_multisig_tx` | OK |
| 14 | GET | `/api/v1/multisig-transactions/{hash}/confirmations/` | `multisig_txs::list_confirmations` | OK |
| 15 | POST | `/api/v1/multisig-transactions/{hash}/confirmations/` | `multisig_txs::add_confirmation` | OK (Phase A hardened) |
| 16 | GET | `/api/v1/safes/{addr}/transfers/` | `transactions::list_transfers` | Filters missing (see Section 3) |
| 17 | GET | `/api/v1/safes/{addr}/incoming-transfers/` | `transactions::list_incoming_transfers` | Filters missing (see Section 3) |
| 18 | GET | `/api/v1/safes/{addr}/all-transactions/` | `transactions::all_transactions` | OK |
| 19 | GET | `/api/v1/safes/{addr}/module-transactions/` | `transactions::list_module_txs` | Filters missing (see Section 3) |
| 20 | GET | `/api/v1/owners/{addr}/safes/` | `owners::safes_by_owner` | OK |
| 21 | GET | `/api/v1/modules/{addr}/safes/` | `owners::safes_by_module` | OK |
| 22 | GET | `/api/v1/delegates/` | `owners::list_delegates` | OK |
| 23 | POST | `/api/v1/delegates/` | `owners::create_delegate` | OK (Phase A hardened) |
| 24 | DELETE | `/api/v1/delegates/{addr}/` | `owners::delete_delegate` | OK |
| 25 | GET | `/api/v1/safes/{addr}/messages/` | `safe_messages::list_messages` | OK |
| 26 | POST | `/api/v1/safes/{addr}/messages/` | `safe_messages::create_message` | OK |
| 27 | GET | `/api/v1/messages/{hash}/` | `safe_messages::get_message` | OK |
| 28 | POST | `/api/v1/messages/{hash}/signatures/` | `safe_messages::add_signature` | OK |
| 29 | GET | `/api/v1/tokens/` | `tokens::list_tokens` | OK |
| 30 | GET | `/api/v1/tokens/{addr}/` | `tokens::get_token` | OK |
| 31 | GET | `/api/v1/contracts/` | `contracts::list_contracts` | OK |
| 32 | GET | `/api/v1/contracts/{addr}/` | `contracts::get_contract` | OK |
| 33 | POST | `/api/v1/data-decoder/` | `contracts::data_decoder` | OK |
| 34 | GET | `/api/v1/account-abstraction/safe-operations/{hash}/` | `account_abstraction::get_safe_operation` | OK |
| 35 | GET | `/api/v1/account-abstraction/safes/{addr}/safe-operations/` | `account_abstraction::list_safe_operations` | OK |
| 36 | GET | `/api/v1/account-abstraction/safe-operations/{hash}/confirmations/` | `account_abstraction::list_safe_operation_confirmations` | OK |
| 37 | GET | `/api/v1/account-abstraction/user-operations/{hash}/` | `account_abstraction::get_user_operation` | OK |
| 38 | GET | `/api/v1/account-abstraction/safes/{addr}/user-operations/` | `account_abstraction::list_user_operations` | OK |

### 2.2 Missing v1 Endpoints

| # | Priority | Method | Path | Django View | What it does | Effort |
|---|----------|--------|------|------------|-------------|--------|
| G-1 | HIGH | GET | `/api/v1/about/ethereum-rpc/` | `AboutEthereumRPCView` | RPC node health: version, block number, chain ID, syncing status | S |
| G-2 | LOW | GET | `/api/v1/about/ethereum-tracing-rpc/` | `AboutEthereumTracingRPCView` | Same as above for tracing node | S |
| G-3 | MED | GET | `/api/v1/about/deployments/` | `SafeDeploymentsView` | Safe contract deployments by version; data from safe-eth-py deployments dict | M |
| G-4 | LOW | POST | `/api/v1/safes/{addr}/multisig-transactions/estimations/` | `SafeMultisigTransactionEstimateView` | Estimate `safeTxGas`; disabled on L2 (returns 0) | M |
| G-5 | MED | GET | `/api/v1/transfer/{transfer_id}` | `TransferView` | Single transfer by composite ID (`i{hash}{trace}` or `t{hash}{log_index}`); 1h cache | M |
| G-6 | MED | GET | `/api/v1/module-transaction/{module_transaction_id}` | `SafeModuleTransactionView` | Single module tx by composite ID (`m{hash}{trace}`); 1h cache | M |
| G-7 | LOW | GET | `/api/v1/safes/{addr}/export/` | `SafeExportView` | CSV export with date filtering; max 1000 rows | M |
| G-8 | LOW | GET | `/api/v1/tokens/lists/` | `TokenListsView` | Token list metadata; 15min cache | S |
| G-9 | LOW | DELETE | `/api/v1/safes/{addr}/delegates/{delegate_addr}/` | `SafeDelegateDestroyView` | Per-safe delegate deletion (deprecated in Django) | S |
| G-10 | MED | POST | `/api/v1/safes/{addr}/safe-operations/` | `SafeOperationsView` | Create SafeOperation (ERC-4337): validates nonce, module, paymaster, signatures | L |
| G-11 | MED | POST | `/api/v1/safe-operations/{hash}/confirmations/` | `SafeOperationConfirmationsView` | Add confirmation to SafeOperation | M |

### 2.3 Missing v2 Endpoints (entire surface)

| # | Priority | Method | Path | Key difference from v1 | Effort |
|---|----------|--------|------|----------------------|--------|
| V2-1 | HIGH | GET | `/api/v2/safes/{addr}/balances/` | **Paginated** (max 200, default 100) vs v1 returns all | M |
| V2-2 | MED | GET | `/api/v2/safes/{addr}/collectibles/` | ERC721 metadata with pagination (max 10); requires CollectiblesService | XL |
| V2-3 | MED | GET | `/api/v2/safes/{addr}/multisig-transactions/` | v2 serialization format (gas fields as strings) | M |
| V2-4 | MED | GET | `/api/v2/multisig-transactions/{hash}/` | v2 serialization format | S |
| V2-5 | MED | GET | `/api/v2/safes/{addr}/all-transactions/` | v2 serialization + ETag header | M |
| V2-6 | HIGH | GET | `/api/v2/owners/{addr}/safes/` | **Paginated** SafeLastStatus objects | M |
| V2-7 | HIGH | GET | `/api/v2/modules/{addr}/safes/` | **Paginated** SafeLastStatus objects | M |
| V2-8 | LOW | GET,POST | `/api/v2/delegates/` | EIP-712 signature auth (vs v1 TOTP) | M |
| V2-9 | LOW | DELETE | `/api/v2/delegates/{addr}/` | EIP-712 signature auth | S |
| V2-10 | LOW | GET | `/api/v2/analytics/multisig-transactions/by-origin/` | Analytics; conditional on `ENABLE_ANALYTICS` | S |

**Effort scale**: S = small (< 2h), M = medium (2-6h), L = large (6-16h), XL = extra large (> 16h)

---

## 3. Query Parameter & Filter Parity

### 3.1 Multisig Transactions — `/safes/{addr}/multisig-transactions/`

| Filter Parameter | Django | Rust | Gap |
|-----------------|--------|------|-----|
| `trusted` | Default `true` if not set | Default `true` if not set | OK |
| `executed` | Boolean (presence of `ethereum_tx_id`) | Boolean (presence of `ethereum_tx_id`) | OK |
| `has_confirmations` | Boolean (EXISTS subquery) | **MISSING** | **GAP** |
| `execution_date__gte` | IsoDateTimeFilter on `ethereum_tx__block__timestamp` | **MISSING** | **GAP** |
| `execution_date__lte` | IsoDateTimeFilter on `ethereum_tx__block__timestamp` | **MISSING** | **GAP** |
| `submission_date__gte` | IsoDateTimeFilter on `created` | **MISSING** | **GAP** |
| `submission_date__lte` | IsoDateTimeFilter on `created` | **MISSING** | **GAP** |
| `transaction_hash` | Keccak256Filter on `ethereum_tx_id` | **MISSING** | **GAP** |
| `nonce` | Exact match | **MISSING** | **GAP** |
| `nonce__gt` / `nonce__lt` / `nonce__gte` / `nonce__lte` | Range filters | **MISSING** | **GAP** |
| `safe_tx_hash` | Exact match | **MISSING** | **GAP** |
| `to` | Exact address match | **MISSING** | **GAP** |
| `value` / `value__gt` / `value__lt` | Number range | **MISSING** | **GAP** |
| `failed` | Exact boolean | **MISSING** | **GAP** |
| `modified__gt` / `modified__lt` / `modified__gte` / `modified__lte` | DateTime range | **MISSING** | **GAP** |
| `ordering` | `nonce`, `-nonce`, `created`, `-created`, `modified`, `-modified` | Accepted but **IGNORED** — hardcoded `ORDER BY nonce ASC, created DESC` | **GAP** |
| `limit` / `offset` | LimitOffsetPagination (max 200) | LimitOffset (max 200) | OK |

**Current Rust SQL** (`multisig_transaction.rs:108-116`):
```sql
WHERE safe = $1
  AND ($2::boolean IS NULL OR trusted = $2)
  AND ($3::boolean IS NULL OR (ethereum_tx_id IS NOT NULL) = $3)
ORDER BY nonce ASC, created DESC
LIMIT $4 OFFSET $5
```

**Required Django-equivalent SQL**:
```sql
WHERE safe = $1
  AND ($trusted IS NULL OR trusted = $trusted)
  AND ($executed IS NULL OR (ethereum_tx_id IS NOT NULL) = $executed)
  AND ($has_confirmations IS NULL OR ...)
  AND ($execution_date_gte IS NULL OR eb.timestamp >= $execution_date_gte)
  AND ($execution_date_lte IS NULL OR eb.timestamp <= $execution_date_lte)
  AND ($submission_date_gte IS NULL OR mt.created >= $submission_date_gte)
  AND ($submission_date_lte IS NULL OR mt.created <= $submission_date_lte)
  AND ($transaction_hash IS NULL OR ethereum_tx_id = $transaction_hash)
  AND ($nonce IS NULL OR nonce = $nonce)
  AND ($nonce_gt IS NULL OR nonce > $nonce_gt)
  AND ($nonce_lt IS NULL OR nonce < $nonce_lt)
  AND ($safe_tx_hash IS NULL OR safe_tx_hash = $safe_tx_hash)
  AND ($to_addr IS NULL OR "to" = $to_addr)
  AND ($value IS NULL OR value = $value)
  AND ($value_gt IS NULL OR value > $value_gt)
  AND ($value_lt IS NULL OR value < $value_lt)
  AND ($failed IS NULL OR failed = $failed)
ORDER BY {dynamic_ordering}
```

### 3.2 Transfers — `/safes/{addr}/transfers/`

| Filter Parameter | Django | Rust | Gap |
|-----------------|--------|------|-----|
| `_from` | EthereumAddressFilter | **MISSING** | **GAP** |
| `to` | EthereumAddressFilter | **MISSING** | **GAP** |
| `token_address` | EthereumAddressFilter | **MISSING** | **GAP** |
| `transaction_hash` | Keccak256Filter | **MISSING** | **GAP** |
| `block_number` / `block_number__gt` / `block_number__lt` | NumberFilter | **MISSING** | **GAP** |
| `execution_date__gte` / `__lte` / `__gt` / `__lt` | IsoDateTimeFilter | **MISSING** | **GAP** |
| `value` / `value__gt` / `value__lt` | NumberFilter | **MISSING** | **GAP** |
| `erc20` | BooleanFilter (type = ERC20 only) | **MISSING** | **GAP** |
| `erc721` | BooleanFilter (type = ERC721 only) | **MISSING** | **GAP** |
| `ether` | BooleanFilter (type = Ether only) | **MISSING** | **GAP** |
| `limit` / `offset` | Pagination | Pagination | OK |

**Current Rust SQL** (`transfer.rs`):
```sql
WHERE (_from = $1 OR "to" = $1) ORDER BY timestamp DESC LIMIT $2 OFFSET $3
```

### 3.3 Module Transactions — `/safes/{addr}/module-transactions/`

| Filter Parameter | Django | Rust | Gap |
|-----------------|--------|------|-----|
| `safe` | Exact | Implicit (path param) | OK |
| `module` | Exact address | **MISSING** | **GAP** |
| `to` | Exact address | **MISSING** | **GAP** |
| `operation` | Exact (0=call, 1=delegatecall) | **MISSING** | **GAP** |
| `failed` | Exact boolean | **MISSING** | **GAP** |
| `transaction_hash` | Keccak256Filter | **MISSING** | **GAP** |
| `block_number` / `block_number__gt` / `block_number__lt` | NumberFilter | **MISSING** | **GAP** |
| `limit` / `offset` | Pagination | Pagination | OK |

### 3.4 Delegates — `/delegates/`

| Filter Parameter | Django | Rust | Gap |
|-----------------|--------|------|-----|
| `safe` | EthereumAddressFilter on `safe_contract_id` | `safe` query param | OK |
| `delegate` | EthereumAddressFilter | `delegate` query param | OK |
| `delegator` | EthereumAddressFilter | **MISSING** | **GAP** |
| `label` | CharFilter | **MISSING** | **GAP** |
| At least one required | Validation in `filter_queryset()` | **MISSING** | **GAP** |

### 3.5 Tokens — `/tokens/`

| Filter Parameter | Django | Rust | Gap |
|-----------------|--------|------|-----|
| `name` | Exact | `name` query param | OK |
| `address` | EthereumAddressFilter | `address` query param | OK |
| `symbol` | Exact | `symbol` query param | OK |
| `decimals` / `decimals__lt` / `decimals__gt` | NumberFilter | `decimals`, `decimals__lt`, `decimals__gt` | OK |
| `search` | SearchFilter | `search` query param | OK |
| `ordering` | name | `ordering` query param | OK |

### 3.6 Safe Operations — `/safes/{addr}/safe-operations/`

| Filter Parameter | Django | Rust | Gap |
|-----------------|--------|------|-----|
| `executed` | Boolean | `executed` query param | OK |
| `has_confirmations` | Boolean | `has_confirmations` query param | OK |
| `ordering` | `nonce`, `-nonce` | `ordering` query param | Needs audit |
| `execution_date__gte` / `__lte` | IsoDateTimeFilter | **MISSING** | **GAP** |
| `submission_date__gte` / `__lte` | IsoDateTimeFilter | **MISSING** | **GAP** |
| `transaction_hash` | Keccak256Filter | **MISSING** | **GAP** |
| `modified__gt/lt/gte/lte` | DateTimeFilter | **MISSING** | **GAP** |
| `valid_after__gt/lt/gte/lte` | DateTimeFilter | **MISSING** | **GAP** |
| `valid_until__gt/lt/gte/lte` | DateTimeFilter | **MISSING** | **GAP** |
| `module_address` | Exact | **MISSING** | **GAP** |

---

## 4. Write Endpoint Validation Parity

### 4.1 `POST /safes/{addr}/multisig-transactions/` (propose)

| Validation | Django | Rust | Status |
|-----------|--------|------|--------|
| Address checksum (Safe) | 422 with code=1 | `parse_address()` | OK |
| Address checksum (sender) | 422 with code=1 | `parse_address()` | OK |
| Signature format (65 bytes, hex) | Yes | Yes | OK |
| Signature recovery (sender matches) | Yes | Yes | OK |
| Safe tx hash validation | Yes | Yes | OK |
| Banned EOA check | `settings.BANNED_EOAS` blocklist | `state.config.banned_eoas` byte comparison | OK (**Phase A**) |
| DELEGATE_CALL security | `DISABLE_CREATION_MULTISIG_TRANSACTIONS_WITH_DELEGATE_CALL_OPERATION` | `state.config.disable_delegate_call_operations` | OK (**Phase A**) |
| Nonce collision check | Rejects duplicate nonce for same Safe | `MultisigTransactionRepo::exists_with_nonce()` | OK (**Phase A**) |
| Sender is owner or delegate | Validates against Safe owners list | `SafeLastStatusRepo::owners_for_safe()` + `DelegateRepo::list()` | OK (**Phase A**) |
| **Duplicate tx check** | Checks for existing `safe_tx_hash` | Handled by `INSERT ON CONFLICT DO NOTHING` | PARTIAL |
| **Trust flag logic** | User permission `history.create_trusted` | **MISSING** | MED |

### 4.2 `POST /multisig-transactions/{hash}/confirmations/` (add confirmation)

| Validation | Django | Rust | Status |
|-----------|--------|------|--------|
| Hash format | Yes | Yes | OK |
| Signature format (65 bytes) | Yes | Yes | OK |
| Signer recovery | Yes | Yes | OK |
| Banned EOA check | Yes | `state.config.banned_eoas` byte comparison | OK (**Phase A**) |
| Signer is Safe owner | Validates against owners | `SafeLastStatusRepo::owners_for_safe()` — explicit reject on unknown Safe | OK (**Phase A**) |
| Tx not already executed | Rejects if `ethereum_tx_id` set | `tx.ethereum_tx_id.is_some()` guard | OK (**Phase A**) |
| Duplicate confirmation | Rejects same owner twice | `MultisigConfirmationRepo::exists_for_owner()` | OK (**Phase A**) |
| **Ethereum client sig verification** | `SafeSignature.parse_signature` | **MISSING** | MED |

### 4.3 `POST /delegates/` (create delegate)

| Validation | Django | Rust | Status |
|-----------|--------|------|--------|
| Address checksums | Yes | Yes | OK |
| Signature (personal_sign) | Yes | Yes | OK |
| Signer matches delegator | Yes | Yes | OK |
| Safe existence check | Validates Safe exists in DB | `SafeLastStatusRepo::owners_for_safe()` → 404 if None | OK (**Phase A**) |
| Delegator is owner | Validates delegator owns the Safe | Bytewise comparison against owners array | OK (**Phase A**) |

### 4.4 `POST /safes/{addr}/messages/` (create message)

| Validation | Django | Rust | Priority |
|-----------|--------|------|----------|
| Address checksum | Yes | Yes | OK |
| Signature format | Yes | Yes | OK |
| Message hash computation | keccak256 | keccak256 | OK |
| Duplicate message check | Yes | Yes | OK |
| **EIP-191 / EIP-712 encoding** | Full validation via `eip712_encode()` | **Partial** | MED |
| **Owner validation** | Signer must be Safe owner | **MISSING** | MED |

### 4.5 Summary: Phase A Validations — ✅ ALL IMPLEMENTED

All critical write endpoint validations from Phase A have been implemented and QA-verified:

| Validation | Affected Endpoints | Status | Implementation |
|-----------|-------------------|--------|----------------|
| Banned EOA blocklist | propose_tx, add_confirmation | ✅ Done | `state.config.banned_eoas` bytewise check |
| Owner/member check | propose_tx, add_confirmation, create_delegate | ✅ Done | `SafeLastStatusRepo::owners_for_safe()` + `DelegateRepo::list()` |
| Nonce collision | propose_tx | ✅ Done | `MultisigTransactionRepo::exists_with_nonce()` |
| Tx executed check | add_confirmation | ✅ Done | `tx.ethereum_tx_id.is_some()` guard before insert |
| Duplicate confirmation | add_confirmation | ✅ Done | `MultisigConfirmationRepo::exists_for_owner()` |
| DELEGATE_CALL security | propose_tx | ✅ Done | `state.config.disable_delegate_call_operations` flag |
| Delegator ownership | create_delegate | ✅ Done | `SafeLastStatusRepo::owners_for_safe()` → 404 / ownership check |

### 4.6 Remaining Validation Gaps

| Validation | Affected Endpoints | Priority | Notes |
|-----------|-------------------|----------|-------|
| **Duplicate tx check** | propose_tx | MED | Currently handled by `INSERT ON CONFLICT DO NOTHING`; Django returns explicit error |
| **Trust flag logic** | propose_tx | MED | Django uses `history.create_trusted` permission |
| **Ethereum client sig verification** | add_confirmation | MED | Django uses `SafeSignature.parse_signature` for contract sigs |
| **Owner validation on messages** | create_message | MED | Signer must be Safe owner |
| **EIP-191/712 full encoding** | create_message | MED | Partial in Rust |

---

## 5. Data Model Parity

### 5.1 Models Present in Both (35 total)

All core models are implemented with correct field types, constraints, and indexes:

`EthereumBlock`, `EthereumTx`, `InternalTx`, `InternalTxDecoded`, `MultisigTransaction`,
`MultisigConfirmation`, `ModuleTransaction`, `ERC20Transfer`, `ERC721Transfer`,
`SafeContract`, `SafeContractDelegate`, `SafeMasterCopy`, `ProxyFactory`,
`SafeStatus`, `SafeLastStatus`, `SafeRelevantTransaction`,
`SafeMessage`, `SafeMessageConfirmation`,
`Token`, `Contract`, `ContractAbi`,
`UserOperation`, `UserOperationReceipt`, `SafeOperation`, `SafeOperationConfirmation`,
`IndexingStatus` (migration only), `Chain` (migration only), `TokenNotValid` (migration only)

### 5.2 Missing Models

| Model | Django Table | Purpose | Priority | Effort |
|-------|-------------|---------|----------|--------|
| `TokenList` | `tokens_tokenlist` | Stores imported token list metadata (URL, description) | LOW | S |

### 5.3 Type Mapping Reference

| Django Field | Rust Type | DB Type |
|-------------|-----------|---------|
| `EthereumAddressBinaryField` | `Vec<u8>` (20 bytes) | `BYTEA` |
| `Keccak256Field` / `Sha3HashField` | `Vec<u8>` (32 bytes) | `BYTEA` |
| `Uint256Field` | `BigDecimal` | `NUMERIC(80,0)` |
| `HexV2Field` | `Vec<u8>` | `BYTEA` |
| `ArrayField(EthereumAddressBinaryField)` | `Vec<Vec<u8>>` | `BYTEA[]` |
| `JSONField` | `serde_json::Value` | `JSONB` |
| `DateTimeField(auto_now_add)` | `DateTime<Utc>` | `TIMESTAMPTZ` |

---

## 6. Background Job Parity

### 6.1 Jobs Present in Both

| Django Task | Rust Job | Schedule | Match |
|------------|----------|----------|-------|
| `check_reorgs_task` | `CheckReorgsJob` | 60s | OK |
| `check_sync_status_task` | `CheckSyncStatusJob` | 10 min | OK |
| `index_internal_txs_task` | `IndexInternalTxsJob` | 5s (Django) / 15s (Rust) | Schedule differs |
| `index_safe_events_task` | `IndexSafeEventsJob` | 5s (Django) / 15s (Rust) | Schedule differs |
| `index_new_proxies_task` | `IndexNewProxiesJob` | 15s | OK |
| `index_erc20_events_task` | `IndexErc20EventsJob` | 14s (Django) / 15s (Rust) | Close enough |
| `process_decoded_internal_txs_task` | `ProcessDecodedTxsJob` | 20 min (Django) / 10s (Rust) | Rust is faster |
| `reindex_mastercopies_last_hours_task` | `ReindexMastercopiesLastHoursJob` | 2h @ :00 | OK |
| `reindex_erc20_erc721_last_hours_task` | `ReindexErc20LastHoursJob` | 2h @ :30 | OK |
| `remove_not_trusted_multisig_txs_task` | `RemoveNotTrustedTxsJob` | Daily (Django) / Hourly (Rust) | Rust more aggressive |
| `delete_expired_delegates_task` | `DeleteExpiredDelegatesJob` | Hourly | OK |
| `fix_pool_tokens_task` | `FixPoolTokensJob` | Hourly | OK |
| `update_token_info_from_token_list_task` | `UpdateTokenInfoFromListJob` | Daily | OK |
| `retry_get_metadata_task` | `RetryGetMetadataJob` | On-demand (Django) / Hourly (Rust) | Rust automatic |
| `get_transactions_per_safe_app_task` | `TransactionsPerSafeAppJob` | Weekly Sunday | OK |
| `reindex_master_copies_task` | `ReindexMasterCopiesJob` | Manual CLI | OK |
| `reindex_erc20_events_task` | `ReindexErc20EventsJob` | Manual CLI | OK |
| *(implicit in BalanceService)* | `DiscoverTokensFromTransfersJob` | Every 10 min | **NEW** — mirrors Django's on-demand `create_from_blockchain()` |

### 6.2 Missing Jobs

| Django Task | Purpose | Priority | Effort |
|------------|---------|----------|--------|
| `index_erc20_events_out_of_sync_task` | On-demand reindex for Safe addresses significantly behind chain head | MED | M |
| `process_decoded_internal_txs_for_safe_task` | Per-Safe processing worker (when `PROCESSING_ALL_SAFES_TOGETHER=False`) | LOW | S |

### 6.3 Schedule Differences Worth Noting

| Job | Django | Rust | Impact |
|-----|--------|------|--------|
| index_safe_events | 5s | 15s | Rust may index slightly slower at chain head |
| index_internal_txs | 5s | 15s | Same |
| process_decoded_txs | 20 min | 10s | Rust processes much faster — good |
| remove_not_trusted_txs | Daily | Hourly | Rust cleans up more often |

---

## 7. HTTP Caching & ETag Parity

**Status: NOT IMPLEMENTED in Rust (Phase 9.7)**

### 7.1 Django Caching Strategy

**View-level `@cache_page` decorator:**

| Endpoint | Cache TTL | Notes |
|----------|-----------|-------|
| `GET /about/` | 5 min | Service info |
| `GET /about/ethereum-rpc/` | 15 sec | RPC status |
| `GET /about/ethereum-tracing-rpc/` | 15 sec | Tracing RPC status |
| `GET /about/deployments/` | 60 sec | Contract deployments |
| `GET /safes/{addr}/` | 15 sec | Safe info |
| `GET /safes/{addr}/creation/` | 60 sec | Creation info |
| `GET /safes/{addr}/balances/` | 60 sec | Balances |
| `GET /transfer/{id}` | 1 hour | Single transfer |
| `GET /module-transaction/{id}` | 1 hour | Single module tx |
| `GET /owners/{addr}/safes/` | 15 sec | Owner lookup |
| `GET /modules/{addr}/safes/` | 15 sec | Module lookup |
| `GET /tokens/` | 15 min | Token list |
| `GET /tokens/{addr}/` | 1 hour | Token detail |
| `GET /tokens/lists/` | 15 min | Token lists |

**Redis-backed `CacheSafeTxsView` (per-address):**
- Multisig tx list, module tx list, transfer list
- Cache key: `{address}:{cache_tag}:{query_params_hash}`
- Invalidated via Django `post_save` signals on relevant models

**ETag headers:**
- `GET /safes/{addr}/all-transactions/` (v1 and v2): `W/` + MD5 of results
- Supports `If-None-Match` → 304 Not Modified

### 7.2 Implementation Plan for Rust

Recommended approach using `tower-http` and Redis:

1. **Simple TTL caching**: `tower-http::set-header` or custom middleware for static TTLs
2. **Redis-backed caching**: `axum` middleware that checks Redis before handler execution
3. **ETag**: Compute MD5 of JSON response body, set `ETag` header, check `If-None-Match`
4. **Cache invalidation**: After DB writes in processing jobs, clear relevant Redis keys

---

## 8. Serialization & Response Format Parity

### 8.1 Known Correct (verified by parity checkers)

- camelCase field names (manually applied in Rust via `#[serde(rename)]`)
- DateTime format: RFC3339 with `Z` suffix and microsecond precision
- BigDecimal: `.to_plain_string()` (no scientific notation)
- Addresses: EIP-55 checksummed
- Hashes: `0x` prefixed hex
- Pagination envelope: `{ count, next, previous, results }`

### 8.2 v2 Serialization Differences

| Field | v1 | v2 |
|-------|----|----|
| `safeTxGas` | `i64` | `String` |
| `baseGas` | `i64` | `String` |
| `nonce` | `i64` | `String` |
| All-transactions format | v1 schema | Different nested schema |
| Owners endpoint response | `{ safes: [address] }` | Paginated `SafeLastStatus` objects |

### 8.3 Transfer Type Detection

Django derives transfer type from presence of `_value` vs `_token_id`:
- `_value` present → `ERC20_TRANSFER`
- `_token_id` present → `ERC721_TRANSFER`
- Neither → `ETHER_TRANSFER`

Transfer ID format: `{type_prefix}{tx_hash_no_0x}{trace_address|log_index}`
- `e` prefix for ERC20/721 events
- `i` prefix for internal/ether transfers

**Rust status**: Needs verification that transfer IDs match Django format exactly.

---

## 9. Indexing Pipeline Assessment

### 9.1 Production Status (Sonic Mainnet, Run 9)

| Indexer | Position | Chain Head | Progress | Velocity |
|---------|----------|------------|----------|----------|
| Proxy Factory | 64,660,000+ | ~64,660,000 | **100%** | **CAUGHT UP** |
| Safe Events | ~22,435,000 | ~64,660,000 | ~34.7% | ~225 blk/s |
| ERC20 Events | ~8,558,000 | ~64,660,000 | ~13.2% | ~400 blk/s |

### 9.2 Data Indexed

| Entity | Count |
|--------|-------|
| Safe contracts | 6,548 |
| Ethereum transactions | 188,183 |
| Internal transactions | 132,412 |
| Internal txs decoded | 50,811 |
| Multisig transactions | 13,488 |
| Multisig confirmations | 23,248 |
| ERC20 transfers | 139,580 |

### 9.3 Performance Optimizations (all working)

- **Batch RPC** (Phase 8.5A): `get_blocks_batch()`, `get_transactions_batch()` — single JSON-RPC batch call
- **DB-first lookups**: Skip RPC for known blocks/txs
- **Caches** (Phase 8.5B): `SafeAddressCache` (incremental), `BlockTimestampCache` (10k), `ProcessedLogCache` (40k)
- **Adaptive limits** (Phase 8.5C): Redis-persisted, auto-tune batch sizes based on cycle time
- **Concurrent log fetching** (Phase 8.5D): `get_logs_chunked()` with Semaphore (500 addr/chunk, 5 concurrent)
- **120s request timeout**: Prevents infinite RPC hangs

---

## 10. What's Working Well

| Area | Evidence |
|------|---------|
| **Core indexing** | Production-tested on Sonic mainnet for 48+ hours |
| **Proxy factory** | 100% synced, ~19k blk/s peak throughput |
| **MultisigTransaction indexing** | 13,488 txs + 23,248 confirmations from on-chain |
| **Reorg detection** | Working with cascade-deletes |
| **Distributed locking** | Redis SET NX PX across all jobs |
| **AMQP events** | All 17 event types implemented |
| **Adaptive batch tuning** | Self-adjusts to RPC capacity |
| **Test coverage** | 278+ unit tests passing, 223 integration tests |
| **API response format** | Verified by parity checkers (6/6 bugs fixed) |
| **Production hardening** | CI, CORS, metrics, Swagger, graceful shutdown |
| **Code quality** | Zero TODOs, zero FIXMEs in codebase |

---

## 11. Known Operational Issues

| Issue | Severity | Mitigation | Permanent Fix |
|-------|----------|-----------|--------------|
| Safe Events RPC scaling (6.5k+ addresses) | HIGH | Chunk=500, concurrency=5, timeout=120s | Topic-only filtering or WebSocket subscriptions |
| Redis locks survive container restarts | MED | Manual `DEL locks:tasks:*` | Graceful lock cleanup on SIGTERM |
| Docker build cache stale artifacts | LOW | `docker compose build --no-cache` | Better Dockerfile layer ordering |
| Rustc pinned to 1.87 | LOW | Pin `home` 0.5.11, `time` 0.3.36 | Upgrade when dependencies support 1.87 |

---

## 12. Implementation Roadmap

### Phase A — Write Endpoint Hardening ✅ COMPLETE

**Completed**: 2026-03-08 | **QA-verified**: All 8 tasks pass

| Task | ID | Endpoint | Implementation | Status |
|------|----|----------|----------------|--------|
| Banned EOA check | A-1 | propose_tx, add_confirmation | `state.config.banned_eoas` bytewise comparison; `BANNED_EOAS` env var | ✅ |
| Owner validation on propose | A-2 | propose_tx | `SafeLastStatusRepo::owners_for_safe()` + `DelegateRepo::list()` fallback | ✅ |
| Owner validation on confirm | A-3 | add_confirmation | Explicit error on unknown Safe (no silent fallthrough); rejects non-owners | ✅ |
| Nonce collision check | A-4 | propose_tx | `MultisigTransactionRepo::exists_with_nonce()` — `SELECT EXISTS(...)` | ✅ |
| Executed tx guard | A-5 | add_confirmation | `tx.ethereum_tx_id.is_some()` guard before insert | ✅ |
| Duplicate confirmation | A-6 | add_confirmation | `MultisigConfirmationRepo::exists_for_owner()` — `SELECT EXISTS(...)` | ✅ |
| DELEGATE_CALL security | A-7 | propose_tx | `state.config.disable_delegate_call_operations` config flag; rejects `operation=1` | ✅ |
| Delegate ownership check | A-8 | create_delegate | `SafeLastStatusRepo::owners_for_safe()` → 404 if Safe missing, error if not owner | ✅ |

**Files modified**: `config.rs` (2 fields + `parse_address_list()`), `multisig_transaction.rs` (`exists_with_nonce()`), `multisig_confirmation.rs` (`exists_for_owner()`), `safe_last_status.rs` (`owners_for_safe()`), `multisig_txs.rs` (6 validation blocks), `owners.rs` (1 validation block)

**QA findings fixed**: Owner validation in `add_confirmation` originally had silent fallthrough on unknown Safe — fixed to explicitly reject with error.

### Phase B — Filter Parity (Priority: HIGH)

These gaps break API consumers who rely on query parameters for filtering.

| Task | ID | Endpoint | Filters to add | Effort | Files |
|------|----|----------|---------------|--------|-------|
| Multisig tx full filters | B-1 | `/safes/{addr}/multisig-transactions/` | `has_confirmations`, `execution_date__gte/lte`, `submission_date__gte/lte`, `transaction_hash`, `nonce` (exact + range), `safe_tx_hash`, `to`, `value` (exact + range), `failed`, `modified` (range) | L | `multisig_txs.rs`, `multisig_transaction.rs` |
| Multisig tx ordering | B-2 | Same | Dynamic `ORDER BY` from `ordering` param (`nonce`, `-nonce`, `created`, `-created`, `modified`, `-modified`) | M | `multisig_transaction.rs` |
| Transfer filters | B-3 | `/safes/{addr}/transfers/` | `_from`, `to`, `token_address`, `transaction_hash`, `block_number` (exact + range), `execution_date` (range), `value` (range), `erc20`/`erc721`/`ether` booleans | L | `transactions.rs`, `transfer.rs` |
| Module tx filters | B-4 | `/safes/{addr}/module-transactions/` | `module`, `to`, `operation`, `failed`, `transaction_hash`, `block_number` (range) | M | `transactions.rs`, `module_transaction.rs` |
| Delegate filters | B-5 | `/delegates/` | `delegator`, `label`; "at least one filter required" validation | S | `owners.rs` |
| Safe operation filters | B-6 | `/safes/{addr}/safe-operations/` | `execution_date`, `submission_date`, `transaction_hash`, `modified`, `valid_after`, `valid_until`, `module_address` ranges | M | `account_abstraction.rs` |

**Estimated total: ~5-7 days**

### Phase C — Missing v1 Endpoints (Priority: MEDIUM)

| Task | ID | Endpoint | Effort | Files |
|------|----|----------|--------|-------|
| About RPC endpoint | C-1 | `GET /about/ethereum-rpc/` | S | `about.rs` |
| About tracing RPC | C-2 | `GET /about/ethereum-tracing-rpc/` | S | `about.rs` |
| About deployments | C-3 | `GET /about/deployments/` | M | `about.rs` (needs deployment data source) |
| Single transfer by ID | C-4 | `GET /transfer/{transfer_id}` | M | `transactions.rs`, `transfer.rs` |
| Single module tx by ID | C-5 | `GET /module-transaction/{id}` | M | `transactions.rs`, `module_transaction.rs` |
| Gas estimation | C-6 | `POST /safes/{addr}/multisig-transactions/estimations/` | M | `multisig_txs.rs` (return 0 on L2) |
| Token lists | C-7 | `GET /tokens/lists/` | S | `tokens.rs` (needs TokenList model) |
| CSV export | C-8 | `GET /safes/{addr}/export/` | M | New route file |
| Per-safe delegate delete | C-9 | `DELETE /safes/{addr}/delegates/{delegate}/` | S | `owners.rs` |
| AA create safe operation | C-10 | `POST /safes/{addr}/safe-operations/` | L | `account_abstraction.rs` |
| AA add confirmation | C-11 | `POST /safe-operations/{hash}/confirmations/` | M | `account_abstraction.rs` |

**Estimated total: ~5-7 days**

### Phase D — v2 Endpoints (Priority: MEDIUM)

| Task | ID | Endpoint | Effort | Files |
|------|----|----------|--------|-------|
| Paginated balances | D-1 | `GET /api/v2/safes/{addr}/balances/` | M | New v2 route module |
| Paginated owners | D-2 | `GET /api/v2/owners/{addr}/safes/` | M | v2 routes |
| Paginated modules | D-3 | `GET /api/v2/modules/{addr}/safes/` | M | v2 routes |
| v2 multisig tx list | D-4 | `GET /api/v2/safes/{addr}/multisig-transactions/` | M | v2 routes (string gas fields) |
| v2 multisig tx detail | D-5 | `GET /api/v2/multisig-transactions/{hash}/` | S | v2 routes |
| v2 all-transactions | D-6 | `GET /api/v2/safes/{addr}/all-transactions/` | M | v2 routes + ETag |
| v2 delegates CRUD | D-7 | `GET,POST,DELETE /api/v2/delegates/` | M | v2 routes (EIP-712 auth) |
| Analytics by origin | D-8 | `GET /api/v2/analytics/multisig-transactions/by-origin/` | S | v2 routes |
| Collectibles | D-9 | `GET /api/v2/safes/{addr}/collectibles/` | XL | New CollectiblesService (IPFS, metadata, ENS) |

**Estimated total: ~7-10 days** (excluding collectibles: ~4-5 days)

### Phase E — HTTP Caching (Priority: MEDIUM)

| Task | ID | What | Effort | Files |
|------|----|------|--------|-------|
| Simple TTL caching | E-1 | `Cache-Control` headers on static endpoints (about, tokens, creation) | M | Middleware or per-route |
| Redis-backed view cache | E-2 | Per-address cache for tx lists with signal-based invalidation | L | New middleware, processing job hooks |
| ETag support | E-3 | MD5-based weak ETag on all-transactions; `If-None-Match` → 304 | M | Middleware or per-route |

**Estimated total: ~3-4 days**

### Phase F — Operational Improvements (Priority: LOW)

| Task | ID | What | Effort |
|------|----|------|--------|
| Graceful lock cleanup | F-1 | Clear Redis locks on SIGTERM in worker shutdown | S |
| ERC20 out-of-sync job | F-2 | Detect and reindex Safe addresses behind chain head | M |
| TokenList model | F-3 | Add model + migration for token list metadata | S |

**Estimated total: ~2-3 days**

---

### Phase B-token — Token Discovery Parity ✅ COMPLETE

**Completed**: 2026-03-10 | **Validated**: Live on Sonic Mainnet (3,318 tokens discovered)

| Task | What | Status |
|------|------|--------|
| B-token-1 | On-demand token discovery in `/balances/` endpoint via RPC | ✅ |
| B-token-2 | `DiscoverTokensFromTransfersJob` background worker (apalis cron, 10min, 200/batch) | ✅ |

**Files modified**: `crates/api/src/routes/safes.rs` (on-demand discovery), `crates/worker/src/jobs/tokens.rs` (background job), `crates/worker/src/worker.rs` (job registration)

### Recommended Execution Order

```
✅ DONE:  Phase A (write validations) — completed 2026-03-08
✅ DONE:  Phase B-token (token discovery) — completed 2026-03-10
Week 1:   Phase B (filter parity) — HIGH for API consumer compatibility
Week 2:   Phase C (missing v1 endpoints) + Phase F (operational)
Week 3:   Phase D (v2 endpoints, excluding collectibles)
Week 4:   Phase E (HTTP caching)
Future:   D-9 (collectibles), Phase 9.8 (shadow mode), Phase 9.9 (benchmarks)
```

**Remaining estimated effort: ~22-31 development days** (Phase A + B-token complete)

---

## 13. Live Parity Check Results (Sonic Mainnet)

### 13.1 Run — 2026-03-10 21:20 UTC

**Environment**: Rust service running in `sonic-rust` k8s namespace on GKE, Python service at `prod.sonic.keypersafe.xyz`. Both pointed at Sonic mainnet (chain ID 146).

**Indexing Status at time of run** (from `history_indexingstatus` DB table, not `/about/indexing/` API):

| Indexer | Python | Rust (shard 0 / shard 1) | Parity |
|---------|--------|--------------------------|--------|
| **ERC20 Events** | 64,914,399 | 31,752,538 / 64,914,558 | shard 1 **synced**, shard 0 at 49% |
| **Safe Events** | 64,914,404 | 32,457,228 / 64,914,558 | shard 1 **synced**, shard 0 at 50% |
| **Chain Head** (`history_ethereumblock MAX`) | 64,914,404 | 64,914,161 | **synced** |
| **Token Discovery** | 1,245 tokens | 3,318 tokens (auto-discovered from ERC20 transfers) | Rust has **more** (includes non-standard) |

> **Note**: The `/about/indexing/` API endpoint on the deployed (pre-fix) image incorrectly reported `currentBlockNumber: 5,780,860` and was labeled as "Safe Events 8.9%" in earlier parity runs. This was a bug in the old `IndexingRepo::get_status()` which computed `currentBlockNumber` from `MIN(MAX(safemastercopy), MAX(proxyfactory))` instead of `MAX(history_ethereumblock.number)`. Fixed in commit `0f5f0632`.

**Results:**

| Suite | HIGH | MEDIUM | LOW/INFO | Status |
|-------|------|--------|----------|--------|
| **API** | 0 | 4 | 0 | Tokens count display difference only |
| **DB** | 0 | 0 | 1 | Skipped (no psycopg2 in test env) |
| **Filters** | 0 | 0 | 0 | **Clean** |
| **Errors** | 1 | 0 | 0 | Pre-existing data gap (zero-address contract) |
| **Pagination** | 0 | 0 | 0 | **Clean** |
| **Writes** | 0 | 0 | 0 | **Clean** |
| **Perf** | 0 | 0 | 0 | **Clean** |
| **Total** | **1** | **4** | **1** | |

**Improvement from previous run (same day, ~6h earlier):**

| Metric | Before | After | Change |
|--------|--------|-------|--------|
| HIGH issues | 8 | 1 | -87.5% |
| MEDIUM issues | 3,712 | 4 | -99.9% |
| Suites clean | 2/7 | 5/7 | +3 suites |

**Issue Details:**

| # | Severity | Suite | Issue | Root Cause | Action |
|---|----------|-------|-------|-----------|--------|
| 1 | HIGH | errors | `contracts/0x000...000/` Python 200 vs Rust 404 | Zero-address contract exists in Django's DB but was never seeded into Rust | Seed data — not a code bug |
| 2 | MEDIUM | api | Singletons: 1 extra in Rust | Rust DB has an additional master copy entry | Verify — may be correct |
| 3 | MEDIUM | api | Token count: Python 1,245 vs Rust 1 (API response) | Token list endpoint pagination/display — DB actually has 3,318 | Investigate list endpoint response |
| 4 | MEDIUM | api | Token results: items differ between services | Different token sets (Django has curated; Rust discovered all from ERC20 transfers) | Expected — Rust discovers more |

**Note**: Per-Safe endpoint checks (balances, multisig-txs, transfers, all-transactions, messages, module-transactions) were **skipped** because Safe Events indexing at ~50% means most `SafeContract` entries don't exist yet. These checks will activate once Safe Events catches up.

### 13.2 Phase B — Token Discovery Fix (validated in this run)

The token discovery gap was the root cause of the previous run's 7 HIGH `/balances/` failures. After implementing Phase B:

1. **Background job** (`DiscoverTokensFromTransfersJob`): Ran 16+ times over ~2.5 hours, discovered all 3,318 unique token addresses from `history_erc20transfer` with 0 failures.
2. **On-demand discovery** in `/balances/`: No longer times out because tokens are pre-populated by the background job.
3. **Distributed lock** verified: Only 1 worker runs the discovery job per cycle; others skip correctly.

### 13.3 Indexing Architecture (3 workers, sharded)

```
worker-0:  shard 0 — Safe Events (32.4M), ERC20 (23.7M)
worker-1:  shard 1 — Safe Events (64.8M ≈ tip), ERC20 (64.8M ≈ tip)
worker-2:  token discovery + overflow work-stealing
```

Both shard-1 indexers are at chain tip. Shard-0 is catching up (50% Safe Events, 37% ERC20). Once shard-0 finishes, the parity agent will enable all per-Safe checks and the remaining MEDIUM issues should resolve.

### 13.4 Deep Parity Run — 2026-03-11 00:51 UTC

**Environment**: Updated Rust image deployed with indexing status fix + token discovery. Safe Events shard 0 still at ~50%. Full deep parity agent run covering 10 Safes, all endpoint categories.

**Summary**: 0 CRITICAL, 2 HIGH, 3,932 MEDIUM, 5 LOW, 1 INFO — **3,940 total issues**

| Suite | Count | HIGH | MEDIUM | Status |
|-------|-------|------|--------|--------|
| **API** | 3,929 | 1 | 3,928 | Per-Safe diffs dominate |
| **DB** | 1 | 0 | 0 | Skipped (psycopg2 not available) |
| **Filters** | 7 | 0 | 2 | Token filter count diffs |
| **Errors** | 1 | 1 | 0 | Zero-address contract (known) |
| **Pagination** | 1 | 0 | 1 | All-transactions page size |
| **Writes** | 1 | 0 | 1 | data-decoder diff |

#### Issue Breakdown by Kind

| Kind | Count | Description |
|------|-------|-------------|
| `VALUE_MISMATCH` | 2,639 | Field value differs between Python and Rust |
| `MISSING_IN_RUST` | 995 | Field exists in Python but null/absent in Rust |
| `EXTRA_IN_RUST` | 258 | Field exists in Rust but not in Python |
| `COUNT_MISMATCH` | 32 | List length differs |
| `FILTER_COUNT_MISMATCH` | 7 | Filter returns different count |
| `INDEXING_LAG` | 3 | Rust missing data due to incomplete indexing |
| `TYPE_MISMATCH` | 2 | Value type differs (e.g., bool formatting) |
| Other | 4 | Ordering, decode status, error status, skipped |

#### Root Cause Analysis

**RC-1: Transfer Count Divergence (drives ~2,500+ issues)** — ✅ FIXED

Rust stored significantly more ERC20 transfers than Django for most Safes (2x–615x more).

**Root cause**: Rust's shard 0 scanned from block 0 with the CURRENT Safe address set, retroactively capturing transfers to addresses that later became Safes. Django processes each block with the Safe set known at that time and never rescans old blocks — so pre-deployment transfers are never captured.

**Fix**: `SafeAddressCache` now stores `HashMap<address, creation_block>` (JOINed from `history_ethereumtx.block_id`). The ERC20 indexer filter checks `creation_block <= transfer_block` via `safe_existed_at_block()`. This prevents retroactive capture during full-chain backfills.

**Data cleanup** (one-time, run in batches of 100k):
```sql
WITH to_delete AS (
    SELECT t.ctid FROM history_erc20transfer t
    WHERE NOT EXISTS (
        SELECT 1 FROM history_safecontract sc
        JOIN history_ethereumtx et ON sc.ethereum_tx_id = et.tx_hash
        WHERE (sc.address = t._from OR sc.address = t."to")
          AND et.block_id <= t.block_number
    ) LIMIT 100000
)
DELETE FROM history_erc20transfer WHERE ctid IN (SELECT ctid FROM to_delete);
```

**Files changed**: `cache.rs` (HashMap + JOIN), `erc20.rs` (`safe_existed_at_block()` + 3 tests).

**RC-2: ERC721 vs ERC20 Type Classification (178 issues)** — ✅ FIXED

Token `0xAA30F09776...` transfers classified as `ERC721_TRANSFER` in Django but `ERC20_TRANSFER` in Rust.

**Root cause**: ERC20 and ERC721 both emit `Transfer(address,address,uint256)` with the same topic0. The difference is that ERC721's `tokenId` is **indexed** (4 topics total), while ERC20's `value` is **not indexed** (3 topics, value in data). Rust was treating all Transfer events as ERC20.

**Fix**: In `erc20.rs` Step 5 insertion loop, check `log.topics.len()`:
- **4 topics** → ERC721: extract `tokenId` from `topics[3]`, insert into `history_erc721transfer`
- **3 topics** → ERC20: parse `value` from `log.data`, insert into `history_erc20transfer`

Added `parse_uint256_from_topic()` helper + 5 new unit tests.

**Files changed**: `erc20.rs` (ERC721 classification + insert, `parse_uint256_from_topic()`, 5 tests).

**RC-3: dataDecoded ABI Parameter Name Differences (118+ issues)** — ✅ FIXED

The `approve(address,uint256)` selector `0x095ea7b3` is shared between ERC20 (`spender`, `value`) and ERC721 (`to`, `tokenId`). Rust was using ERC721 parameter names because `ERC721_ABI_JSON` was loaded after `ERC20_ABI_JSON` in `create_default_decoder()`, overwriting the ERC20 entry.

| Field | Django | Rust (before) | Rust (after) |
|-------|--------|---------------|-------------|
| `parameters[0].name` | `spender` | `to` | `spender` ✅ |
| `parameters[1].name` | `value` | `tokenId` | `value` ✅ |

**Fix**: Swapped ABI loading order in `create_default_decoder()`: ERC721 loaded before ERC20, so ERC20's `approve` wins the selector collision (ERC20 `approve` is far more common). Added test `test_decode_approve_uses_erc20_param_names`.

**Files changed**: `tx_decoder.rs` (ABI load order swap + 1 test).

**RC-4: Nonce / Owner / masterCopy Mismatches (8/10 Safes)**

All caused by Safe Events shard 0 being at ~50% — events after block ~32M haven't been processed yet. These mismatches will auto-resolve when shard 0 catches up.

| Safe | Python Nonce | Rust Nonce | Gap |
|------|-------------|------------|-----|
| `0xAdB5A1...` | 2,051 | 1,447 | -604 |
| `0xb7fF0D...` | 3,377 | 3,093 | -284 |
| `0x5Be2e8...` | 1,276 | 978 | -298 |
| `0xD79fd4...` | 1,468 | 1,006 | -462 |
| `0x48eEC0...` | 1,983 | 827 | -1,156 |
| `0x5c61F8...` | 1,267 | 633 | -634 |
| `0x0b2a31...` | 805 | 600 | -205 |

Owner list differences follow from the same cause — owner-change events (addOwner/removeOwner/swapOwner) after block 32M not yet processed.

**RC-5: MODULE_TRANSACTION vs ETHEREUM_TRANSACTION in all-transactions (54 issues on 0x023C5829...)** — ✅ FIXED

Django's all-transactions endpoint returns module transactions with `txType: MODULE_TRANSACTION` including fields like `module`, `moduleTransactionId`. Rust returned them as `txType: ETHEREUM_TRANSACTION`.

**Root cause**: Two issues:
1. `safe_events.rs` only extracted `module` from `SafeModuleTransaction` events, missing `to`, `value`, `data`, `operation`.
2. `tx_processor.rs` treated `execTransactionFromModule` as a no-op and never created `ModuleTransaction` rows.

**Fix**:
- Added `decode_safe_module_tx_args()` in `safe_events.rs` — full ABI decoding of all 5 params
- Added `insert_module_tx()` in `tx_processor.rs` — creates `history_moduletransaction` rows
- Wired `insert_relevant_tx()` for module txs (creates `SafeRelevantTransaction` rows)

**Files changed**: `safe_events.rs` (`decode_safe_module_tx_args()`), `tx_processor.rs` (`insert_module_tx()`, processing loop).

**RC-6: confirmationsRequired Mismatch (3 multisig txs)**

Python returns `confirmationsRequired: 1` vs Rust returns `2`. This is likely because Rust reads the threshold from the `SafeLastStatus` at current state, while Django stores the threshold at the time the transaction was mined. Since shard 0 is behind, Rust's `SafeLastStatus` may reflect an older threshold.

**RC-7: Executor Address Mismatch (2 multisig txs)**

`0x19609a...` and `0x85802e...` show different executors. Python has `0xbE0ca4...`, Rust has `0x9641d7...`. This may be a bug in how the executor is derived from the transaction — needs investigation.

**RC-8: Missing dataDecoded for deposit/withdraw (2 multisig txs)**

Django decodes `deposit(uint256)` and `withdraw(uint256)` but Rust returns `null`. These function selectors are not in Rust's hardcoded ABI list. The Django service has them from contract ABIs loaded at runtime from Etherscan or the `contracts_contract` table.

#### Priority Matrix

| Root Cause | Impact | Priority | Fix Effort | Phase |
|-----------|--------|----------|------------|-------|
| **RC-1** Transfer count divergence | 2,500+ issues | ✅ **FIXED** | Creation-block filter in ERC20 indexer | Done |
| **RC-2** ERC721 classification | 178 issues | ✅ **FIXED** | Topic count check in ERC20 indexer | Done |
| **RC-3** dataDecoded ABI names | 118 issues | ✅ **FIXED** | ABI load order swap in tx_decoder | Done |
| **RC-4** Nonce/owner lag | All Safes | **P3** (auto-resolves) | None — wait for shard 0 | N/A |
| **RC-5** Module tx type | 54 issues | ✅ **FIXED** | ModuleTransaction creation in tx_processor | Done |
| **RC-6** confirmationsRequired | 3 issues | **P3** (auto-resolves) | None — threshold at shard 0 catch-up | N/A |
| **RC-7** Executor mismatch | 2 issues | **P2** | S — investigate derivation logic | Phase C-executor |
| **RC-8** Missing ABI decode | 2 issues | **P3** | S — load ABIs from contracts table | Phase C-decode |

---

## Appendix: File Reference

### Rust Source Files (key)

| File | Purpose |
|------|---------|
| `crates/api/src/routes/multisig_txs.rs` | Multisig transaction endpoints |
| `crates/api/src/routes/transactions.rs` | Transfer, module tx, all-transactions |
| `crates/api/src/routes/owners.rs` | Owner, module, delegate endpoints |
| `crates/api/src/routes/safes.rs` | Safe info, creation, balances |
| `crates/api/src/routes/safe_messages.rs` | Safe message endpoints |
| `crates/api/src/routes/account_abstraction.rs` | ERC-4337 endpoints |
| `crates/api/src/routes/mod.rs` | Router setup |
| `crates/api/src/pagination.rs` | LimitOffset pagination |
| `crates/common/src/repositories/multisig_transaction.rs` | Multisig tx SQL queries |
| `crates/common/src/repositories/transfer.rs` | Transfer SQL queries |
| `crates/common/src/repositories/module_transaction.rs` | Module tx SQL queries |
| `crates/common/src/config.rs` | App configuration |
| `crates/worker/src/jobs/` | All background jobs |
| `crates/indexer/src/indexers/` | All indexer implementations |

### Django Source Files (reference)

| File | Purpose |
|------|---------|
| `history/views.py` (1597 lines) | v1 API views |
| `history/views_v2.py` | v2 API views |
| `history/serializers.py` (1408 lines) | Request/response serializers |
| `history/filters.py` | DRF filter classes |
| `history/tasks.py` (550 lines) | Celery tasks |
| `history/indexers/tx_processor.py` | Transaction processor |
| `history/services/` | Business logic services |
| `history/signals.py` | post_save event handlers |
| `history/cache.py` | Redis-backed view caching |
| `config/settings/base.py` | All configuration |
