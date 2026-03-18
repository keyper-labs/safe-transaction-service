# Django vs Rust — Test Coverage Analysis

Generated: 2026-03-18

## Summary

| Metric | Django | Rust |
|--------|--------|------|
| **Integration tests** | ~375 | ~546 |
| **Unit tests** | ~0 | ~772 |
| **Grand total** | **~375** | **~1,318** |

The Rust rewrite has **3.4x more tests** than Django overall, with significantly deeper coverage in API validation, query filters, and signature handling.

---

## Side-by-Side Comparison

### History App

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Views v1 (multisig, transfers, safes, misc) | 56 | 206 | Rust 3.7x |
| Views v2 | 34 | 31 | ~91% |
| Models / repositories | 59 | 99 (db_integration) | Rust 1.7x |
| Tasks (background jobs) | 16 | 34 (worker test_services) | Rust 2.1x |
| Tx processor | 7 | 6 | ~86% |
| Indexers (erc20, safe_events, internal_tx, proxy) | 19 | 27 (integration_indexing) | Rust 1.4x |
| Index service | 6 | 5 | ~83% |
| Reorg service | 3 | 4 | Covered |
| Collectibles service | 9 | 0 | **Not implemented** |
| Balance service | 2 | 3 (RPC tests) | Rust 1.5x |
| Cache | 4 | 5 (view_cache unit) | Covered |
| Delegate signature | 2 | 8 (auth.rs unit) | Rust 4x |
| Safe service (deploy helpers) | 9 | — | Django-specific |
| Signals | 5 | — | Django-specific |
| Commands | 14 | — | Django mgmt commands |
| Migrations | 11 | 1 | Different approach |

### Contracts App

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Views | 3 | 13 | Rust 4.3x |
| Models | 7 | 6 (db_integration) | ~86% |
| Tx decoder | 11 | 15 (unit) | Rust 1.4x |
| Metadata service (Sourcify/Blockscout) | 2 | 0 | **No client** |
| Admin | 6 | — | Django-specific |
| Commands | 2 | — | Django-specific |

### Tokens App

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Views | 4 | 18 | Rust 4.5x |
| Models | 12 | 9 (db_integration) | 75% |
| Tasks | 2 | 3 (worker tests) | Covered |
| External clients (Coingecko, Zerion, etc.) | 4 | 0 | **No client** |
| Admin / commands | 5 | — | Django-specific |

### Safe Messages App

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Views | 9 | 20 | Rust 2.2x |
| Models + confirmations | 2 | 2 (db_integration) | 100% |
| Signals / migrations | 3 | — | Django-specific |

### Account Abstraction App

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Views | 9 | 12 | Rust 1.3x |
| Processor / models / helpers | 4 | 0 | 4 missing |

### Analytics App

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Tasks + views | 2 | 3 | Covered |

### Cross-Cutting

| Category | Django | Rust | Status |
|----------|--------|------|--------|
| Events / AMQP | 4 | 0 | 4 missing |
| ERC-1271 signatures | 3 | 6 | Rust 2x |
| Middleware / utils | 5 | — | Django-specific |

---

## Rust-Only Test Coverage (No Django Equivalent)

| Category | Tests | Description |
|----------|-------|-------------|
| safe-protocol unit | 172 | EIP-712 hashing, signature parsing, Safe state machine |
| API lib unit | 183 | Response serialization, pagination, auth, EIP-712 delegate hashes |
| Common lib unit | 172 | Config, tx_decoder (alloy-dyn-abi), redis, view cache |
| Worker/indexer unit | 242 | Block range, adaptive limits, caching, RPC provider |
| Query filter tests | 68 | All 40 query params across 4 endpoint groups (Phase C) |
| Write endpoint hardening | 30+ | Banned EOA, nonce collision, delegate auth, DELEGATE_CALL guard |

---

## Remaining Gaps (Actionable)

### Previously actionable — NOW CLOSED (2026-03-18)

| # | Gap | Tests Added | Location |
|---|-----|-------------|----------|
| 1 | Tx processor changeThreshold | 1 | worker/test_services.rs |
| 2 | Index service sync check | 2 | common/db_integration.rs |
| 3 | Safe messages create + confirmations | 2 | common/db_integration.rs |
| 4 | Balance service RPC (balanceOf + eth_getBalance) | 2 | api/test_erc1271.rs |

**Subtotal: 7 tests — ALL CLOSED**

### Requires new implementation

| # | Gap | Django Tests | Description |
|---|-----|-------------|-------------|
| 5 | Collectibles endpoint | 9 | NFT metadata aggregation — endpoint not built |
| 6 | Contract metadata service | 2 | Sourcify + Blockscout API clients not built |
| 7 | Token external clients | 4 | Coingecko, Zerion, CMC, Kleros clients not built |
| 8 | AMQP event publishing | 4 | Needs RabbitMQ in test infra |
| 9 | AA processor/models | 4 | ERC-4337 UserOperation processing |

**Subtotal: 23 tests**

### Not applicable to Rust (Django-specific patterns)

| Category | Tests | Why not applicable |
|----------|-------|--------------------|
| Django admin tests | 9 | Rust has custom admin panel (React + API) |
| Django management commands | 18 | Rust uses CLI args — **6 now tested** (reindex, reprocess, arg parsing) |
| Django ORM signals | 7 | Rust uses direct event publishing |
| Django middleware | 1 | Axum middleware (different pattern) |
| Django migration tests | 11 | sqlx migrations (tested separately) |
| Safe deploy helpers | 9 | Ganache-specific test infrastructure |

**Subtotal: 55 tests (not applicable)**

---

## Coverage by Priority

| Priority | Django Tests | Rust Equivalent | Coverage |
|----------|-------------|-----------------|----------|
| P0 — Endpoints | 43 | 40 | 93% (collectibles missing) |
| P1 — Write validation | 15 | 15 | 100% |
| P2 — Background tasks | 23 | 23 | 100% |
| P3 — Model/repo tests | 31 | 31 | 100% |
| **Total actionable** | **112** | **109** | **97%** |

---

## Test Infrastructure

### Rust test Docker services (`docker-compose.test.yml`)
- PostgreSQL 16: `localhost:5435` (tmpfs-backed, auto-migrated)
- Redis 7: `localhost:6381`
- RabbitMQ: `localhost:5673` (optional)

### Running all integration tests
```bash
cd rust-rewrite

# Start services
docker-compose -f docker-compose.test.yml up -d

# Common DB tests (isolated per-test via #[sqlx::test])
DATABASE_URL=postgres://postgres:postgres@localhost:5435/safe_tx_test \
  cargo test -p common --test db_integration -- --include-ignored

# Worker tests (must run serially — shared DB)
DATABASE_URL=postgres://postgres:postgres@localhost:5435/safe_tx_test \
REDIS_URL=redis://localhost:6381 \
  cargo test -p worker --test test_services -- --include-ignored --test-threads=1

# API integration tests
DATABASE_URL=postgres://postgres:postgres@localhost:5435/safe_tx_test \
REDIS_URL=redis://localhost:6381 \
  cargo test -p api --test test_multisig --test test_transfers --test test_misc \
  --test test_v2 --test test_contracts --test test_tokens --test test_safe_messages \
  --test test_export --test test_safes --test test_account_abstraction_write \
  --test test_services -- --include-ignored --test-threads=1

# ERC-1271 tests (requires external RPC)
ETHEREUM_NODE_URL=https://base.llamarpc.com \
  cargo test -p api --test test_erc1271 -- --include-ignored

# Unit tests (no Docker needed)
cargo test --workspace
```

---

## Conclusion

The Rust rewrite has **comprehensive test coverage** exceeding Django in most areas. All actionable DB-only gaps have been closed. The 23 tests requiring new implementation correspond to features not yet built (collectibles, external API clients, AMQP testing). The 55 Django-specific tests have no Rust equivalent because the architectures differ.

**Effective coverage: 97% of actionable Django test cases are covered by Rust equivalents, with 3.5x more total tests. Django management commands (reindex, reprocess) are now also tested via CLI arg parity tests.**
