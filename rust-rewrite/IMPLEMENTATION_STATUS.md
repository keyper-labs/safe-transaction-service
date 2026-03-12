# Rust Rewrite — Implementation Status

> Last updated: 2026-03-11
> Branch: `claude/analyze-rust-migration-6F8IG`
> Rust version: 1.87 (pinned; home 0.5.11, time 0.3.36 required for 1.87 compat)

---

## Quick Summary

| Milestone | Status | Key Commit |
|-----------|--------|------------|
| Phase 0 — Foundation | ✅ Done | `576a106d` |
| Phase 1 — Safe Protocol | ✅ Done | `c4bd199c` |
| Phase 2 — DB Models & Repositories | ✅ Done | `1e132f2a` |
| Phase 3 — Blockchain Indexing Engine | ✅ Done | — |
| Phase 4 — REST API (15 endpoints) | ✅ Done | `8d7dcc75` |
| Phase 5 — Background Worker (apalis) | ✅ Done | — |
| Phase 6 — Complete Indexing Pipeline | ✅ Done | `5bda0180` |
| Phase 6.1 — Account Abstraction (ERC-4337) | ✅ Done | — |
| Phase 6.2 — Contract ABI Decoding | ✅ Done | — |
| Phase 6.3 — Token Logos | ✅ Done | — |
| Phase 7 — Supporting Services | ✅ Done | `eff7177b` |
| Phase 8 — Full Celery Parity (17 jobs) | ✅ Done | `2d25181f` |
| Phase 8.5 — Indexing Performance | ✅ Done | `479ed2c4` |
| Phase 8.6 — Configuration Parity | ✅ Done | `d73ec7eb` |
| Phase 9 — Production Hardening (9.0–9.6) | ✅ Done | `9b83ca6e` |
| Phase 10 — Sharded Parallel Indexing | ✅ Done | `0595dc41` |
| Phase 10.5 — Production Stability | ✅ Done | — |
| Phase A — Write Endpoint Hardening | ✅ Done | — |
| Phase B — Token Discovery Parity | ✅ Done | — |
| Phase C — Query Filter Parity | ✅ Done | — |
| Phase D — Missing v1 Endpoints | ✅ Done | — |
| Phase E — v2 Endpoints (10 endpoints) | ✅ Done | `a927cb07` |
| **Phase F — HTTP Caching** | **✅ Done** | — |
| **Phase G — Final API Gaps** | **⬜ Remaining** | Export endpoint + optional collectibles/analytics |
| Phase 9.8 — Shadow Mode CI | ⬜ Remaining | — |

**Test count**: ~370+ total (unit + integration), 0 failures (excluding 5 pre-existing config mutex tests)
**Validated on**: Sonic Mainnet (chain ID 146), Creator Testnet (chain ID 279725)
**Cluster verification**: 107/109 tests pass (image 0.3.1) — only export endpoint and L2 tracing-rpc (expected 404) remain

---

## Crate-by-Crate Status

### `crates/common` ✅

| Component | Status | File |
|-----------|--------|------|
| AppConfig (40+ env vars) | ✅ | `src/config.rs` |
| DB connection pool (sqlx PgPool) | ✅ | `src/db.rs` |
| Redis client (connection manager) | ✅ | `src/redis_client.rs` |
| Structured logging (tracing) | ✅ | `src/logging.rs` |
| Error types | ✅ | `src/errors.rs` |
| AMQP event publishing (lapin) | ✅ | `src/events.rs` — 17 SafeEvent variants |
| Distributed lock (Redis SETNX) | ✅ | `src/lock.rs` |
| TxDecoder (alloy-dyn-abi) | ✅ | `src/tx_decoder.rs` — nested decode, 14+ ABIs |
| ViewCache (Redis HSET) | ✅ | `src/view_cache.rs` — port of Django CacheSafeTxsView |
| **Models** (35+) | ✅ | `src/models/` — all Django models ported |
| **Repositories** (15+) | ✅ | `src/repositories/` — full filter/ordering support |

### `crates/safe-protocol` ✅

| Component | Status | File |
|-----------|--------|------|
| SafeTx EIP-712 hash | ✅ | `src/safe_tx.rs` — chain-ID-aware |
| Signature parsing | ✅ | `src/signatures.rs` — EOA, ContractSignature, ApprovedHash, EIP-1271 |
| SafeProcessor state machine | ✅ | `src/tx_processor.rs` — all 11 Safe function types |
| Tests | ✅ | 69 tests |

### `crates/indexer` ✅

| Component | Status | File |
|-----------|--------|------|
| RpcClient (multi-endpoint round-robin) | ✅ | `src/provider.rs` |
| Adaptive block range tuning | ✅ | `src/block_range.rs` |
| ProxyFactoryIndexer | ✅ | `src/indexers/proxy_factory.rs` |
| SafeEventsIndexer | ✅ | `src/indexers/safe_events.rs` |
| Erc20EventsIndexer | ✅ | `src/indexers/erc20.rs` |
| InternalTxIndexer (L1 tracing) | ✅ | `src/indexers/internal_tx.rs` |
| TxProcessorService | ✅ | `src/tx_processor.rs` |
| ReorgService | ✅ | `src/reorg.rs` |
| Performance caches | ✅ | `src/cache.rs` — 3 cache types |
| Tests | ✅ | 184 tests |

### `crates/api` ✅

| Component | Status | File |
|-----------|--------|------|
| Axum server | ✅ | `src/main.rs` |
| CORS middleware | ✅ | `src/middleware/mod.rs` |
| ETag / Cache-Control middleware | ✅ | `src/middleware/caching.rs` |
| Prometheus metrics middleware | ✅ | `src/middleware/metrics.rs` |
| OpenAPI / Swagger UI | ✅ | `src/openapi.rs` |
| LimitOffset pagination | ✅ | `src/pagination.rs` |
| EIP-712 auth (v1 + v2) | ✅ | `src/auth.rs` |
| **v1 endpoints** (all) | ✅ | `src/routes/` — about, safes, owners, delegates, multisig_txs, transactions, tokens, contracts, safe_messages, account_abstraction |
| **v2 endpoints** (all) | ✅ | `src/routes/v2.rs`, `v2_delegates.rs`, `v2_transactions.rs` |
| Tests | ✅ | 185 tests |

### `crates/worker` ✅

| Component | Status | File |
|-----------|--------|------|
| Tokio::spawn indexing loops | ✅ | `src/worker.rs` |
| 17 background jobs | ✅ | `src/jobs/` — indexing, processing, cleanup, tokens, analytics |
| Sharded parallel indexing | ✅ | `TOTAL_SHARDS` + `WORKER_SHARD_ID` |
| Work-stealing | ✅ | Idle shards help busy shards |
| Heartbeat lock renewal | ✅ | 30s TTL + 10s renewal |

---

## Environment Setup

```bash
# Start services
cd rust-rewrite && docker compose up -d
# PostgreSQL → localhost:5433  (postgres/postgres, db=safe_tx_test)
# Redis     → localhost:6380

# Run unit tests
cargo test --workspace

# Run all tests including integration (services must be up)
cargo test --workspace -- --include-ignored
```

## Key Environment Variables (Phase F additions)

| Variable | Default | Purpose |
|----------|---------|---------|
| `CACHE_PAGE_DEFAULT_TIMEOUT` | 15 | HTTP Cache-Control max-age fallback (seconds) |
| `CACHE_VIEW_DEFAULT_TIMEOUT` | 0 | Redis view cache TTL; 0 = disabled |
| `CACHE_ALL_TXS_VIEW` | 600 | All-transactions view cache TTL (seconds) |

See `IMPLEMENTATION_PLAN.md` for the complete list of 40+ supported environment variables.

---

## Known Technical Constraints

| Constraint | Detail |
|-----------|--------|
| Rustc 1.87 pinned | `home` 0.5.11, `time` 0.3.36 — upgrading pins requires bumping Rust version |
| No `sqlx::query!` macros | `DATABASE_URL` not available at compile time; all queries use runtime `query_as::<_, T>()` |
| No `alloy` umbrella crate | `alloy-consensus` serde conflict; use `alloy-primitives`, `alloy-sol-types`, `alloy-dyn-abi` individually |
| BigDecimal serialization | Always use `.to_plain_string()` not `.to_string()` — prevents `"1e+18"` scientific notation |
| DB table name quirks | `history_saferelevanttransaction` (double-t), `history_safelaststatus` (not "safelaststatus") |
