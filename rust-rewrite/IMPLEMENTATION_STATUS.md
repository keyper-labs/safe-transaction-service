# Rust Rewrite — Implementation Status

> Last updated: 2026-03-05
> Branch: `claude/analyze-rust-migration-6F8IG`
> Rust version: 1.87 (pinned; home 0.5.11, time 0.3.36 required for 1.87 compat)

---

## Quick Summary

| Milestone | Status | Commit |
|-----------|--------|--------|
| Phase 0 — Foundation | ✅ Done | `576a106d` |
| Phase 1 — Safe Protocol | ✅ Done | `c4bd199c` |
| Phase 2 — DB Models & Repositories | ✅ Done | `1e132f2a` |
| Phase 3 — Blockchain Indexing Engine | ✅ Done | — |
| Phase 4 — REST API (15 endpoints) | ✅ Done | `8d7dcc75` |
| Phase 5 — Background Worker (apalis) | ✅ Done | — |
| Phase 6 — Complete Indexing Pipeline | ✅ Done | `5bda0180` |
| Phase 6 QA fix — schema bug | ✅ Done | `b3ba00bf` |
| **Phase 7 — Supporting Services** | ⬜ Not started | — |
| **Phase 8 — Production Hardening** | ⬜ Not started | — |

**Test count**: ~317 total (237 unit + 80 integration), 0 failures
**Validated on**: Creator Testnet (chainId 279725, zkSync L2), RPC `https://zksync-os-testnet-creator.zksync.dev/`

---

## Crate-by-Crate Status

### `crates/common` ✅

| Component | Status | File |
|-----------|--------|------|
| AppConfig (env vars) | ✅ | `src/config.rs` |
| DB connection pool (sqlx PgPool) | ✅ | `src/db.rs` |
| Redis client (connection manager) | ✅ | `src/redis_client.rs` |
| Structured logging (tracing) | ✅ | `src/logging.rs` |
| Error types | ✅ | `src/errors.rs` |
| AMQP event publishing (lapin) | ✅ | `src/events.rs` — 14 SafeEvent variants, no-op when disabled |
| **Models** (16/18) | ✅ | `src/models/` |
| — EthereumBlock | ✅ | |
| — EthereumTx | ✅ | |
| — InternalTx | ✅ | |
| — InternalTxDecoded | ✅ | |
| — MultisigTransaction | ✅ | |
| — MultisigConfirmation | ✅ | |
| — SafeContract | ✅ | includes `modified` column |
| — SafeContractDelegate | ✅ | |
| — SafeMasterCopy | ✅ | |
| — ProxyFactory | ✅ | |
| — SafeLastStatus | ✅ | |
| — SafeStatus | ✅ | |
| — SafeRelevantTransaction | ✅ | |
| — ModuleTransaction | ✅ | |
| — ERC20Transfer | ✅ | |
| — ERC721Transfer | ✅ | |
| — Token | ❌ Missing | Needed for Phase 7 token metadata |
| — SafeMessage | ❌ Missing | Needed for Phase 7 Safe Messages |
| **Repositories** (10/12) | ✅ | `src/repositories/` |
| — multisig_transaction | ✅ | list, get, create, list_for_safe, count |
| — multisig_confirmation | ✅ | list, create |
| — safe_contract | ✅ | get, list_by_owner, list_by_module |
| — safe_last_status | ✅ | get, upsert |
| — safe_relevant_transaction | ✅ | list_for_safe, create |
| — internal_tx_decoded | ✅ | list_pending, mark_processed |
| — module_transaction | ✅ | list_for_safe |
| — transfer | ✅ | list_for_safe, list_incoming |
| — delegate | ✅ | list, create, delete |
| — indexing | ✅ | get_status, update_status |
| — Token | ❌ Missing | |
| — SafeMessage | ❌ Missing | |

---

### `crates/safe-protocol` ✅

| Component | Status | File |
|-----------|--------|------|
| SafeTx EIP-712 hash | ✅ | `src/safe_tx.rs` — chain-ID-aware (≥1.3.0 vs <1.3.0) |
| Signature parsing | ✅ | `src/signatures.rs` — EOA, ContractSignature, ApprovedHash, EIP-1271 |
| SafeProcessor state machine | ✅ | `src/tx_processor.rs` — applies all 11 Safe function types |
| SafeVersion enum | ✅ | `src/version.rs` — V0_0_1 through V1_4_1 |
| Tests | ✅ | 62 unit tests including golden-value cross-validation |

---

### `crates/indexer` ✅ (L2 complete, L1 missing)

| Component | Status | File |
|-----------|--------|------|
| RpcClient | ✅ | `src/provider.rs` — block_number, get_logs, get_block_by_number, get_transaction_by_hash |
| BlockRangeConfig | ✅ | `src/block_range.rs` — adaptive chunk sizes, confirmations |
| EthereumIndexer trait | ✅ | `src/indexers/mod.rs` |
| ProxyFactoryIndexer | ✅ | `src/indexers/proxy_factory.rs` — v1.1.1/1.3.0/1.4.1 variants, zkSync special case |
| SafeEventsIndexer | ✅ | `src/indexers/safe_events.rs` — all Safe L2 events |
| Erc20EventsIndexer | ✅ | `src/indexers/erc20.rs` — Transfer events, Safe filter, history_indexingstatus tracking |
| Event ABI definitions | ✅ | `src/indexers/events.rs` — topic0 hashes for all Safe + ERC20 events |
| TxProcessorService | ✅ | `src/tx_processor.rs` — decodes InternalTxDecoded → SafeLastStatus, emits AMQP events |
| ReorgService | ✅ | `src/reorg.rs` — hash comparison + cascade recovery |
| **InternalTxIndexer (L1)** | ❌ Missing | `trace_filter` / `trace_block` RPC calls not implemented. Required for L1 chains (Ethereum mainnet, Polygon PoS, BSC, etc.) |

> **Impact of missing L1 indexer**: The Rust service can only run in **L2 event mode** (`ETH_L2_NETWORK=true`). Chains requiring `trace_*` APIs (mainnet, Gnosis Chain in tracing mode) cannot be served until Phase 7.

---

### `crates/api` ✅ (15/22+ endpoints)

| Component | Status | File |
|-----------|--------|------|
| Axum server (PORT env) | ✅ | `src/main.rs` |
| Middleware (CORS, auth, logging) | ⚠️ Placeholder | `src/middleware/mod.rs` — needs real impl |
| LimitOffset pagination | ✅ | `src/pagination.rs` |
| ETag caching | ❌ Missing | — |
| OpenAPI / Swagger UI | ❌ Missing | — |
| Error handling (`{code, message, arguments}`) | ✅ | `src/errors.rs` |
| **Endpoints** | | |
| GET /check/ | ✅ | `src/routes/health.rs` |
| GET /api/v1/about/ | ✅ | `src/routes/about.rs` |
| GET /api/v1/about/indexing/ | ✅ | |
| GET /api/v1/about/singletons/ | ✅ | |
| GET /api/v1/owners/{addr}/safes/ | ✅ | `src/routes/owners.rs` |
| GET /api/v1/modules/{addr}/safes/ | ✅ | |
| GET /api/v1/delegates/ | ✅ | |
| POST /api/v1/delegates/ | ✅ | |
| DELETE /api/v1/delegates/{addr}/ | ✅ | |
| GET /api/v1/safes/{addr}/ | ✅ | `src/routes/safes.rs` |
| GET /api/v1/safes/{addr}/creation/ | ✅ | |
| GET /api/v1/safes/{addr}/multisig-transactions/ | ✅ | `src/routes/multisig_txs.rs` |
| POST /api/v1/safes/{addr}/multisig-transactions/ | ✅ | |
| GET /api/v1/multisig-transactions/{hash}/ | ✅ | |
| DELETE /api/v1/multisig-transactions/{hash}/ | ✅ | |
| GET /api/v1/multisig-transactions/{hash}/confirmations/ | ✅ | |
| POST /api/v1/multisig-transactions/{hash}/confirmations/ | ✅ | |
| GET /api/v1/safes/{addr}/transfers/ | ✅ | `src/routes/transactions.rs` |
| GET /api/v1/safes/{addr}/incoming-transfers/ | ✅ | |
| GET /api/v1/safes/{addr}/all-transactions/ | ✅ | |
| GET /api/v1/safes/{addr}/module-transactions/ | ✅ | |
| GET /api/v1/safes/{addr}/messages/ | ❌ Missing | Phase 7 — Safe Messages |
| POST /api/v1/safes/{addr}/messages/ | ❌ Missing | Phase 7 |
| GET /api/v1/messages/{hash}/ | ❌ Missing | Phase 7 |
| PUT /api/v1/messages/{hash}/ | ❌ Missing | Phase 7 |
| GET /api/v1/safes/{addr}/balances/ | ❌ Missing | Phase 7 — Token balances |
| GET /api/v1/safes/{addr}/collectibles/ | ❌ Missing | Phase 7 — NFT metadata |
| GET /api/v1/tokens/ | ❌ Missing | Phase 7 — Token registry |
| GET /api/v2/analytics/… | ❌ Missing | Phase 8 — Analytics (optional) |
| Account Abstraction endpoints | ❌ Missing | Phase 8 — ERC-4337 |

---

### `crates/worker` ✅

| Component | Status | File |
|-----------|--------|------|
| apalis + CronStream setup | ✅ | `src/worker.rs` |
| WORKER_QUEUES env var selection | ✅ | `src/worker.rs` — indexing/processing/cleanup/all |
| index_safe_events (15s cron) | ✅ | `src/jobs/indexing.rs` |
| index_erc20_events (15s cron) | ✅ | `src/jobs/indexing.rs` |
| index_new_proxies (60s cron) | ✅ | `src/jobs/indexing.rs` |
| check_reorgs (60s cron) | ✅ | `src/jobs/indexing.rs` |
| process_decoded_txs (15s cron) | ✅ | `src/jobs/processing.rs` |
| remove_not_trusted_txs (hourly) | ✅ | `src/jobs/cleanup.rs` |
| delete_expired_delegates (hourly) | ✅ | `src/jobs/cleanup.rs` |
| **Distributed Redis locking** | ❌ Missing | No SETNX/RedLock for concurrent worker safety. Risk: multiple worker instances may double-process blocks. |

---

## What's Missing — Phase 7+

### Phase 7A: Safe Messages (Medium complexity)

Python: `safe_transaction_service/safe_messages/`

New files needed:
- `crates/common/src/models/safe_message.rs` — SafeMessage, SafeMessageConfirmation models
- `crates/common/src/repositories/safe_message.rs`
- `crates/api/src/routes/safe_messages.rs` — 4 endpoints

Endpoints:
```
GET  /api/v1/safes/{addr}/messages/
POST /api/v1/safes/{addr}/messages/        (EIP-712 message creation)
GET  /api/v1/messages/{message_hash}/
PUT  /api/v1/messages/{message_hash}/      (add confirmation signature)
```

Key logic: EIP-712 typed data hashing for arbitrary messages (not Safe txs), signature aggregation.

---

### Phase 7B: Token Metadata Service (Medium complexity)

Python: `safe_transaction_service/tokens/`

New files needed:
- `crates/common/src/models/token.rs` — Token model (address, name, symbol, decimals, logo_uri)
- `crates/common/src/repositories/token.rs`
- `crates/indexer/src/token_metadata.rs` — fetches name/symbol/decimals via `eth_call` on ERC20 ABI
- `crates/api/src/routes/tokens.rs` — token list endpoint

Endpoints:
```
GET /api/v1/tokens/               (paginated token registry)
GET /api/v1/tokens/{addr}/        (single token info)
```

Also enriches:
- `GET /safes/{addr}/balances/` — token balances with metadata
- `GET /safes/{addr}/collectibles/` — NFT metadata

---

### Phase 7C: Balance & Collectibles Service (Low-Medium complexity)

Python: `safe_transaction_service/history/services/balance_service.py`, `collectibles_service.py`

New files needed:
- `crates/api/src/routes/balances.rs`
- `crates/indexer/src/eth_call.rs` — `balanceOf` / `ownerOf` RPC calls

Endpoints:
```
GET /api/v1/safes/{addr}/balances/         (ETH + ERC20 token balances)
GET /api/v1/safes/{addr}/collectibles/     (ERC721 / ERC1155 NFTs)
```

---

### Phase 7D: InternalTxIndexer — L1 Tracing (High complexity)

Python: `safe_transaction_service/history/indexers/tx_indexer.py`

Required for: Ethereum mainnet, Gnosis Chain (tracing mode), Polygon PoS, BSC, Arbitrum in non-L2 mode.

New files needed:
- `crates/indexer/src/provider_tracing.rs` — `trace_filter`, `trace_block`, `trace_transaction` RPC methods
- `crates/indexer/src/indexers/internal_tx.rs` — processes trace results into InternalTx rows

Config trigger: `ETHEREUM_TRACING_NODE_URL` is set → use tracing mode.

---

### Phase 7E: Distributed Locking (Low complexity)

Python: `safe_transaction_service/history/tasks.py` — `acquire_task_lock` via Redis SETNX

Required for: safe multi-instance worker deployments.

New file:
- `crates/common/src/lock.rs` — `DistributedLock::acquire(key, ttl_ms)` using Redis SET NX PX

---

### Phase 8: Production Hardening

| Item | Status | Notes |
|------|--------|-------|
| Dockerfile (api binary) | ❌ Missing | Multi-stage: rust:1.87 builder → debian:bookworm-slim |
| Dockerfile (worker binary) | ❌ Missing | Same pattern |
| docker-compose.prod.yml | ❌ Missing | api + worker + postgres + redis |
| GitHub Actions CI | ❌ Missing | `cargo test --workspace`, clippy, fmt check |
| CORS middleware | ❌ Missing | Allow all origins or configurable allowlist |
| Request logging middleware | ❌ Missing | Log method, path, status, latency |
| OpenAPI / Swagger UI | ❌ Missing | `utoipa` crate + `utoipa-swagger-ui` |
| ETag / conditional GET caching | ❌ Missing | `If-None-Match` → 304 |
| Rate limiting | ❌ Missing | Per-IP limits via tower-governor |
| Health/readiness probes | ⚠️ Partial | GET /check/ exists but doesn't verify DB/Redis connectivity |
| Metrics (Prometheus) | ❌ Missing | Request counts, indexing lag, reorg counts |
| Runbook documentation | ❌ Missing | Deployment, migration, rollback procedures |

---

### Phase 9 (Optional): Account Abstraction — ERC-4337

Python: `safe_transaction_service/account_abstraction/`

Scope: Index UserOperation events from EntryPoint contract, expose AA-specific endpoints. Low priority unless explicitly needed for a deployment.

---

## Known Technical Constraints

| Constraint | Detail |
|-----------|--------|
| Rustc 1.87 pinned | `home` 0.5.11, `time` 0.3.36 — upgrading pins requires bumping Rust version |
| No `sqlx::query!` macros | `DATABASE_URL` not available at compile time; all queries use runtime `query_as::<_, T>()` |
| No `alloy` umbrella crate | `alloy-consensus` serde conflict; use `alloy-primitives`, `alloy-sol-types`, `alloy-dyn-abi` individually |
| BigDecimal serialization | Always use `.to_plain_string()` not `.to_string()` — prevents `"1e+18"` scientific notation in API responses |
| API tests — parallel deadlock | `TRUNCATE ... CASCADE` conflicts under concurrency; run with `--test-threads=1` |
| L2 mode only | `ETH_L2_NETWORK=true` required; L1 tracing not yet implemented |
| DB table name quirks | `history_saferelevanttransaction` (double-t), `history_safelaststatus` (not "last**a**status") |

---

## Environment Setup (local development)

```bash
# Start services
cd rust-rewrite && docker compose up -d
# PostgreSQL → localhost:5433  (postgres/postgres, db=safe_tx_test)
# Redis     → localhost:6380

# Env vars pre-set via .cargo/config.toml (no need to export manually):
#   DATABASE_URL    = postgres://postgres:postgres@localhost:5433/safe_tx_test
#   REDIS_URL       = redis://localhost:6380
#   ETHEREUM_NODE_URL = https://zksync-os-testnet-creator.zksync.dev/
#   ETH_L2_NETWORK  = true
#   ETH_REORG_BLOCKS = 5

# Run unit tests (no services needed)
cargo test --workspace

# Run all tests including integration (services must be up)
cargo test --workspace -- --include-ignored

# Run API integration tests (must be serial to avoid TRUNCATE deadlocks)
cargo test --test test_safes -- --include-ignored --test-threads=1

# Seed Creator Testnet ProxyFactory (run once after fresh DB)
psql postgres://postgres:postgres@localhost:5433/safe_tx_test -c \
  "INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number)
   VALUES (decode('4e1dcf7ad4e460cfd30791ccc4f9c8a4f820ec67','hex'), 109000, 109000)
   ON CONFLICT (address) DO NOTHING;"
```

---

## Creator Testnet Reference Data

| Item | Value |
|------|-------|
| Chain ID | 279725 |
| RPC | `https://zksync-os-testnet-creator.zksync.dev/` |
| SafeProxyFactory (v1.4.1) | `0x4e1dcf7ad4e460cfd30791ccc4f9c8a4f820ec67` |
| Safe Singleton (v1.4.1 L2) | `0x560a5e3f516018bfc220d203cb9d2200426aa36f` |
| Test Safe (verified indexed) | `0x41675c099f32341bf84bfc5382af534df5c7461a` (block 109624) |
| ProxyCreation tx | `0x524f4c49109efce3460576b8836445ff6257db8fe2312bd24faabcbaa6aa8770` |
| Event variant | zkSync: `singleton` is indexed (topics[1]), `proxy` is in data |
