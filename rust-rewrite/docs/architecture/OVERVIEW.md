# Safe Transaction Service — Rust Rewrite Architecture

**Stack**: Rust 1.87 · axum 0.8 · sqlx 0.8 · alloy 0.12 · tokio 1 · PostgreSQL 16 · Redis · RabbitMQ

---

## Status

| Milestone | Status |
|-----------|--------|
| Phase 0 — Foundation | Done |
| Phase 1 — Safe Protocol | Done |
| Phase 2 — DB Models & Repositories | Done |
| Phase 3 — Blockchain Indexing Engine | Done |
| Phase 4 — REST API (15 endpoints) | Done |
| Phase 5 — Background Worker (apalis) | Done |
| Phase 6 — Secondary Apps (AA, ABI, Tokens, Messages) | Done |
| Phase 7 — Event Bus (RabbitMQ) | Done |
| Phase 8 — Full Celery Parity (17 jobs) | Done |
| Phase 8.5 — Indexing Performance | Done |
| Phase 8.6 — Configuration Parity | Done |
| Phase 9 — Production Hardening (9.0–9.6) | Done |
| Phase 10 — Sharded Parallel Indexing | Done |
| Phase 10.5 — Production Stability | Done |
| Phase A — Write Endpoint Hardening | Done |
| Phase B — Token Discovery Parity | Done |
| Phase C — Query Filter Parity | Done |
| Phase D — Missing v1 Endpoints | Done |
| Phase E — v2 Endpoints | Done |
| Phase F — HTTP Caching | Done |
| **Phase G — Final API Gaps** | **Remaining** — Export endpoint + optional collectibles/analytics |
| **Phase 9.8 — Shadow Mode CI** | **Remaining** |

**Tests**: ~370+ total, 0 failures (excluding 5 pre-existing config mutex tests)
**Validated on**: Sonic Mainnet (chain ID 146), Creator Testnet (chain ID 279725)

---

## Workspace Layout

```
/
├── Cargo.toml              # workspace root
├── crates/
│   ├── common/             # shared types, config, DB, models, repos
│   ├── safe-protocol/      # Safe EIP-712, sigs, state machine (re-export)
│   ├── indexer/             # blockchain scanning engine
│   ├── api/                 # axum HTTP server
│   └── worker/              # background task runner + CLI
├── vendor/safe-protocol/    # vendored safe-eth-rs crate
├── migrations/              # 8 SQL migration files
├── admin-panel/             # React 19 + TypeScript admin UI
├── k8s/                     # Kubernetes manifests
├── scripts/                 # parity checking, DB setup
└── docs/                    # documentation
```

## Crate Architecture

| Crate | Purpose | Key Features |
|-------|---------|-------------|
| **common** | Shared infrastructure | Config (40+ env vars), DB pool, Redis, AMQP events (17 types), distributed locks, TxDecoder (14+ ABIs), ViewCache, 35+ models, 15+ repositories |
| **safe-protocol** | Safe protocol logic | EIP-712 hashing, signature parsing (EOA/Contract/ApprovedHash/EIP-1271), SafeProcessor state machine (11 function types), 69 tests |
| **indexer** | Blockchain scanning | Multi-RPC round-robin, adaptive block ranges, ProxyFactory/SafeEvents/ERC20/InternalTx indexers, TxProcessor, ReorgService, 3 cache types, 184 tests |
| **api** | HTTP API server | Axum, CORS, ETag/Cache-Control middleware, Prometheus metrics, Swagger UI, LimitOffset pagination, EIP-712 auth, all v1+v2+admin endpoints, 185 tests |
| **worker** | Background jobs + CLI | tokio::spawn indexing loops, 17 background jobs, sharded parallel indexing, work-stealing, heartbeat lock renewal, 10 CLI commands |

## Key Architectural Decisions

| Decision | Detail |
|----------|--------|
| Shared PostgreSQL schema | Identical table/column names as Django (including typos like `history_saferelevanttransaction`) |
| `BYTEA` storage | Addresses (20 bytes) and hashes (32 bytes) stored as raw bytes, not hex strings |
| `NUMERIC(80,0)` for U256 | Uses `BigDecimal`; always `.to_plain_string()` to avoid scientific notation |
| No `sqlx::query!` macros | DATABASE_URL not available at compile time; all queries use runtime `query_as::<_, T>()` |
| No `alloy` umbrella crate | `alloy-consensus` causes serde `__private` conflicts; use individual crates |
| jemalloc allocator | Worker binary uses jemalloc to avoid glibc arena fragmentation |
| Rustc 1.87 pins | `home` 0.5.11, `time` 0.3.36 — upgrading requires bumping Rust version |

---

## Environment Variables

### Core

| Variable | Default | Description |
|----------|---------|-------------|
| `DATABASE_URL` | — | PostgreSQL connection string |
| `ETHEREUM_NODE_URL` | — | Comma-separated RPC endpoints (round-robin) |
| `ETHEREUM_TRACING_NODE_URL` | — | OpenEthereum tracing node (tracing mode only) |
| `ETH_L2_NETWORK` | `false` | Enable L2/event mode (auto-set if no tracing URL) |
| `REDIS_URL` | — | Redis connection string |
| `CELERY_BROKER_URL` | — | RabbitMQ/Redis broker URL |
| `EVENTS_QUEUE_URL` | — | RabbitMQ URL for publishing Safe events |
| `EVENTS_QUEUE_EXCHANGE_NAME` | `amq.fanout` | RabbitMQ exchange name |

### Indexing

| Variable | Default | Description |
|----------|---------|-------------|
| `ETH_REORG_BLOCKS` | `200` | Confirmations before a block is considered final |
| `ETH_EVENTS_BLOCK_PROCESS_LIMIT` | `50000` | Safe events batch size |
| `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX` | `50000` | Safe events max adaptive limit |
| `ETH_ERC20_BLOCK_PROCESS_LIMIT` | `5000` | ERC20 events batch size |
| `ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX` | `10000` | ERC20 events max adaptive limit |

### Sharding

| Variable | Default | Description |
|----------|---------|-------------|
| `TOTAL_SHARDS` | `1` | Number of shards for parallel indexing |
| `WORKER_SHARD_ID` | `0` | This worker's shard ID (0-based) |
| `SHARD_INITIAL_BATCH` | `5000` | Initial adaptive batch size |

### Caching

| Variable | Default | Description |
|----------|---------|-------------|
| `CACHE_PAGE_DEFAULT_TIMEOUT` | `15` | HTTP Cache-Control max-age (seconds) |
| `CACHE_VIEW_DEFAULT_TIMEOUT` | `0` | Redis view cache TTL; 0 = disabled |
| `CACHE_ALL_TXS_VIEW` | `600` | All-transactions view cache TTL (seconds) |

### Admin

| Variable | Default | Description |
|----------|---------|-------------|
| `ADMIN_API_KEY` | — | Key for admin API endpoints (X-Admin-Key header) |

---

## Development Setup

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

## Remaining Work

1. **Phase G** — Export endpoint + optional collectibles/analytics
2. **Phase 9.8** — Shadow mode CI (parity_agent.py in GitHub Actions)
3. **BUG-23** — No ABI fetcher from Etherscan (~80 parity LOWs)
4. **BUG-23** — Missing `gasUsed`/`fee` from receipts (needs `eth_getTransactionReceipt`)
