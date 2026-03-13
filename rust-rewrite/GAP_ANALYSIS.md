# Django vs Rust Integration Test Gap Analysis

Generated: 2026-03-13

## Summary

| Category | Django Tests | Rust Tests | Coverage |
|----------|-------------|------------|----------|
| **History Views v1** | 56 | ~230 (multisig+transfers+misc+safes+services) | ~85% |
| **History Views v2** | 34 | 0 (no v2 routes) | **0%** |
| **History Models** | 55 | 73 (db_integration.rs) | ~70% |
| **History Tasks** | 16 | 0 | **0%** |
| **History Index Service** | 6 | 0 | **0%** |
| **Contracts Views** | 3 | 9 | 100% |
| **Contracts Tx Decoder** | 11 | 15 | ~90% |
| **Contracts Models** | 7 | 0 | **0%** |
| **Tokens Views** | 4 | 18 | ~75% |
| **Tokens Models** | 13 | 7 (in db_integration) | ~40% |
| **Safe Messages Views** | 9 | 20 | ~70% |
| **Account Abstraction Views** | 9 | 5 (GET only) | ~45% |
| **Analytics** | 2 | 0 | **0%** |
| **TOTAL** | **~225** | **~377** | |

## Gap Categories by Priority

### P0 — Missing Endpoints (entire feature areas not implemented)

| # | Gap | Django Tests | Impact |
|---|-----|-------------|--------|
| 1 | **Export endpoints** (`GET /safes/{addr}/transfers/export/`) | 7 tests | CSV/spreadsheet export is user-visible |
| 2 | **v2 API routes** (`/api/v2/`) — multisig, delegates, balances, all-txs, owners, modules, collectibles | 34 tests | Entire v2 surface missing |
| 3 | **Collectibles endpoint** (`GET /safes/{addr}/collectibles/`) | 1 test | NFT metadata aggregation |
| 4 | **Safe deployments view** (`GET /about/deployments/`) | 1 test | Deployment metadata |

**Total P0: 43 use cases**

### P1 — Missing Write/Validation Logic in Existing Endpoints

| # | Gap | Django Tests | Impact |
|---|-----|-------------|--------|
| 5 | **ERC-1271 contract signature validation** — multisig propose, delegate create, message create | 5 tests | Smart contract wallets can't sign |
| 6 | **AA write endpoints** — create safe operations, post confirmations | 4 tests | 4337 is read-only |
| 7 | **Multisig propose: trusted_user marking** | 1 test | Trusted txs not distinguished |
| 8 | **Multisig propose: already-executed** | 1 test | Edge case |
| 9 | **Multisig propose: multiple signatures in one POST** | 1 test | Batch sig submission |
| 10 | **Multisig propose: zero address as `to`** | 1 test | Contract creation txs |
| 11 | **Token auto-create from blockchain on 404** | 1 test | On-demand token discovery |
| 12 | **Contracts filter** (`trusted_for_delegate_call` param) | 1 test | Filtering gap |

**Total P1: 15 use cases**

### P2 — Missing Background Task Tests

| # | Gap | Django Tests | Impact |
|---|-----|-------------|--------|
| 13 | **Indexer task integration tests** — reorg detection, ERC20 indexing, internal tx indexing, Safe events, proxy factory | 7 tests | No end-to-end indexer tests |
| 14 | **Tx processing tasks** — decoded internal tx processing, banned safe handling | 5 tests | Tx processor not integration-tested |
| 15 | **Reindex tasks** — master copies last hours, ERC20 last hours | 2 tests | Reindex not tested |
| 16 | **Index service** — synced check, reprocess, fix out-of-order | 6 tests | IndexService not tested |
| 17 | **Analytics tasks** — txs per safe app | 1 test | |
| 18 | **Token tasks** — pool token fix, token list sync | 2 tests | |

**Total P2: 23 use cases**

### P3 — Missing Model/Repository Tests

| # | Gap | Django Tests | Impact |
|---|-----|-------------|--------|
| 19 | **All-transactions deduplication** — wrong transfer type, duplicate multisig, duplicate module | 3 tests | Query correctness |
| 20 | **Multisig unique_nonce & not_decoded filters** | 2 tests | Filter gaps |
| 21 | **SafeStatus corruption detection** | 2 tests | State integrity |
| 22 | **SafeStatus previous lookup** | 1 test | State rollback |
| 23 | **InternalTx parent/child, bulk, processing queue** | 4 tests | Tx graph traversal |
| 24 | **Contract model tests** — ABI hashing, metadata sync, logo fix | 7 tests | Contract management |
| 25 | **Token model tests** — byte data, truncation, pool fix, blockchain error | 8 tests | Token edge cases |
| 26 | **Bind confirmations** | 2 tests | Confirmation ordering |
| 27 | **Safes with number of transactions** | 2 tests | Analytics query |

**Total P3: 31 use cases**

---

## Grand Total: ~112 missing use cases

| Priority | Count | Description |
|----------|-------|-------------|
| **P0** | 43 | Entire endpoints/API versions not implemented |
| **P1** | 15 | Missing validation/write logic in existing endpoints |
| **P2** | 23 | Background task integration tests |
| **P3** | 31 | Model/repository edge case tests |

## What Rust has that Django doesn't

The Rust test suite is larger (377 vs 225) because it has much deeper coverage of:
- **Query parameter filtering** — 68 dedicated filter tests (Phase C)
- **Input validation** — extensive 422/400 edge cases
- **CamelCase response shape** — dedicated field-level assertions
- **Pagination correctness** — limit/offset tests per endpoint
- **Write endpoint hardening** — banned EOA, nonce collision, delegate auth, delete lifecycle

## Recommended Priority

1. **ERC-1271** (P1, 5 tests) — blocks smart contract wallet users
2. **v2 API routes** (P0, 34 tests) — if any consumer depends on `/api/v2/`
3. **Export endpoints** (P0, 7 tests) — user-visible feature
4. **AA write endpoints** (P1, 4 tests) — completes 4337 support
5. **All-transactions deduplication** (P3, 3 tests) — data correctness
6. **Background task tests** (P2, 23 tests) — confidence in indexing pipeline
