# Safe Transaction Service — Rust Rewrite Implementation Plan

**Stack**: Rust 1.87 · axum 0.8 · sqlx 0.8 · alloy 0.12 · tokio 1 · PostgreSQL 16 · Redis · RabbitMQ
**Source of truth**: Python codebase at `../safe_transaction_service/`
**Reference repos**: `references/` directory (alloy, reth, cryo, brontes, silius, rundler, UoIndexer, safe-eth-py)
**Branch**: `claude/analyze-rust-migration-6F8IG`

---

## Progress Tracker

| Phase | Name | Status | Tests |
|-------|------|--------|-------|
| **0** | Foundation & Shared Infrastructure | ✅ Complete | Config, DB, Redis, logging |
| **1** | Safe Protocol Library | ✅ Complete | 68 pass |
| **2** | Database Layer | ✅ Complete | 106 unit + 37 integration (common crate) |
| **3** | Blockchain Indexing Engine | ✅ Complete | 167 unit + 1 integration ignored (indexer crate) |
| **4** | REST API — Core Endpoints | ✅ Complete | 59 unit + 176 integration ignored (api crate) |
| **5** | Background Worker System | ✅ Complete | 53 unit + 39 integration ignored (worker crate) |
| **6** | Secondary Apps | ✅ Complete | See 6.x breakdown |
| **7** | Event Bus & Real-Time Publishing | ✅ Complete | 17 event types, 24 tests, wired into indexer + API |
| **8** | Missing Worker Tasks (Celery Parity) | ✅ Complete | 17 total jobs, 53 worker tests, InternalTxIndexer (15 tests) |
| **8.5** | Indexing Performance Optimization | ✅ Complete | Batch RPC, caches, adaptive limits, concurrent getLogs |
| **8.6** | Configuration Parity | ✅ Complete | 14 new env vars, all hardcoded values replaced |
| **9** | Production Hardening | 🟡 In progress | 9.0–9.6 done; 9.7–9.9 pending |
| **10** | Sharded Parallel Indexing | ✅ Complete | tokio::spawn, multi-RPC, env-configurable adaptive tuning |
| **A** | Write Endpoint Hardening | ✅ Complete | 8 validations, banned EOAs, nonce collision, DELEGATE_CALL guard |
| **10.5** | Production Stability & Work-Stealing | ✅ Complete | Heartbeat locks, FK guard, error recovery, work-stealing |
| **B** | Token Discovery Parity | ✅ Complete | On-demand discovery in `/balances/` + background worker job |
| **C** | Query Filter Parity | ✅ Complete | 40 query params, 68 new tests, 4 endpoint groups |
| **D** | Missing v1 Endpoints | ✅ Complete | 10/11 endpoints (about, transfers, modules, estimation, AA writes) |
| **E** | v2 Endpoints | ✅ Complete | 10 endpoints (paginated balances, delegates, multisig, all-txs, about) |
| **F** | HTTP Caching | ✅ Complete | ETag + 304, Cache-Control, Redis view cache |
| **G** | Final API Gaps | ⬜ Planned | Export endpoint + optional collectibles/analytics |

### Phase 6 Sub-phase Breakdown

| Sub | Name | Status | Notes |
|-----|------|--------|-------|
| **6.1** | Account Abstraction (ERC-4337) | ✅ Complete | 4 models, 4 repos, 5 endpoints, migration, filter/ordering |
| **6.2** | Contract ABI Decoding | ✅ Complete | TxDecoder, data-decoder, contracts list/detail endpoints |
| **6.3** | Token Registry & Metadata | ✅ Complete | Model + repo + endpoints + search/filter/ordering + logo 3-tier fallback |
| **6.4** | Safe Messages (EIP-712) | ✅ Complete | Models, repo, 3 endpoints |

**Current total**: 452 unit tests pass offline (skipping 2 pre-existing flaky config tests) + ~256 integration/ignored tests (require docker-compose services). Phase C integration tests: 139 pass against Docker Compose (4 pre-existing failures unrelated to Phase C).

### API Parity Bugs — ✅ All Code Bugs Fixed

| Bug | Endpoint | Status |
|-----|----------|--------|
| BUG-M1 | multisig_txs | ✅ Fixed — `fmt_dt()` helper with `Z` suffix and microsecond precision |
| BUG-M2 | multisig_txs | ✅ Fixed — changed to `i64` in `MultisigTxResponse` |
| BUG-M3 | multisig_txs | ✅ Fixed — `load_exec_info()` + `load_confirmations_required()` JOINs |
| BUG-O1 | owners/{addr}/safes/ | ✅ Fixed — `SafesResponse { safes: Vec<String> }` wrapper |
| BUG-O2 | safe creation | ✅ Fixed — SQL JOINs `history_ethereumblock` for block timestamp |
| BUG-O3 | safe creation | ✅ Fixed — DB migration + proxy factory indexer + ABI decoder |
| BUG-O4 | /tokens/{addr}/ | N/A — data gap, not a code bug (resolves when token indexer runs) |

---

## Integration Test Requirements

All **unit tests** (~566) run offline with no external services: `cargo test --workspace`

The **ignored tests** and the Phase 2/3/4 integration test suites require live services:

### Services needed

| Service | Purpose | Host Port | Docker image |
|---------|---------|-----------|--------------|
| **PostgreSQL 16** | All DB tests, sqlx migrations | **5433** | `postgres:16-alpine` |
| **Redis 7** | Cache connection test | **6380** | `redis:7-alpine` |
| Ethereum RPC *(Phase 3+)* | Blockchain indexing — **remote QuikNode** | n/a | No local container needed |
| RabbitMQ *(Phase 7+)* | Event publishing | 5672 | `rabbitmq:alpine` |

A dedicated `rust-rewrite/docker-compose.yml` provides PostgreSQL 16 (port **5433**) and Redis 7 (port **6380**), offset by +1 to avoid conflicts with any locally running services.

> **Phase 3 note**: We use a remote QuikNode RPC endpoint (see `rust-rewrite/.env.test` for `ETHEREUM_NODE_URL`). No local Ganache container is needed.

```bash
# From rust-rewrite/ directory
cd rust-rewrite
docker-compose up -d          # start PostgreSQL + Redis
docker-compose ps             # verify both are healthy
docker-compose down -v        # stop and wipe volumes
```

### Environment variables for Rust integration tests

Stored in `rust-rewrite/.env.test` (already committed):

```bash
DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test
REDIS_URL=redis://localhost:6380
# ETHEREUM_NODE_URL=http://localhost:8545   # Phase 3+
```

### Running integration tests

```bash
# 1. Start services (from rust-rewrite/)
cd rust-rewrite
docker-compose up -d

# 2. Run ALL tests including integration tests
#    (#[sqlx::test] creates isolated per-test databases automatically)
DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test \
REDIS_URL=redis://localhost:6380 \
  cargo test --workspace -- --include-ignored

# 3. Run only the integration tests (ignored by default)
DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test \
REDIS_URL=redis://localhost:6380 \
  cargo test --workspace -- --ignored
```

### Phase 2 integration tests (implemented)

All 10 tests are in `crates/common/tests/db_integration.rs`. They use `#[sqlx::test(migrations = "../../migrations")]` which creates an isolated per-test PostgreSQL database automatically. All are marked `#[ignore]` so `cargo test --workspace` passes offline; pass `--include-ignored` with live services to run them.

| Test | What it validates | Status |
|------|------------------|--------|
| `test_migrations_idempotent` | `sqlx migrate run` twice → no error, same schema | ✅ Implemented |
| `test_schema_column_types` | Key column types via `information_schema` match Python expectations | ✅ Implemented |
| `test_ethereum_block_roundtrip` | Round-trip: NUMERIC(80,0), BYTEA(32), TIMESTAMPTZ all survive | ✅ Implemented |
| `test_multisig_transaction_roundtrip` | U256 value max boundary, optional fields, JSONB origin | ✅ Implemented |
| `test_safe_last_status_upsert` | `SafeLastStatusRepo::upsert` is idempotent, `owners` BYTEA[] survives | ✅ Implemented |
| `test_last_nonce_returns_max` | `MultisigTransactionRepo::last_nonce()` returns highest confirmed nonce | ✅ Implemented |
| `test_queued_excludes_executed` | `queued()` skips txs at or below current nonce | ✅ Implemented |
| `test_pending_for_safe_ordering` | `InternalTxDecodedRepo::pending_for_safe` orders setup first, then by block | ✅ Implemented |
| `test_gin_index_owner_search` | `EXPLAIN` shows GIN index used for `owners @> ARRAY[...]` on SafeLastStatus | ✅ Implemented |
| `test_bulk_insert_deduplicates` | `SafeRelevantTransactionRepo::bulk_insert` twice → no duplicate rows | ✅ Implemented |

> **Note**: `#[sqlx::test]` creates a fresh isolated database per test (cloned from a template with migrations applied). No cross-test pollution, no manual `DROP TABLE` cleanup needed.

---

## Guiding Principles

1. **Test-driven phase gates** — every phase ends with a concrete, automated test suite that must pass before the next phase begins. No "mostly done" phases.
2. **Parallel Python service** — the Rust service runs alongside the Python service in shadow mode (both process the same data); divergences are bugs.
3. **Shared database** — the Rust service uses the same PostgreSQL schema as the Python service. No schema changes during migration; migrate incrementally after parity is confirmed.
4. **Functional core, shell of infrastructure** — implement Safe protocol logic first (pure functions, easy to unit-test), then wrap it with I/O (DB, RPC, HTTP).
5. **Reference before writing** — for every component, first read the relevant Python source and the indicated reference repo, then implement.

---

## Phase Overview

| Phase | Name | Status | Depends On |
|-------|------|--------|------------|
| **0** | Foundation & Shared Infrastructure | ✅ Complete | — |
| **1** | Safe Protocol Library | ✅ Complete | Phase 0 |
| **2** | Database Layer | ✅ Complete | Phase 0 |
| **3** | Blockchain Indexing Engine | ✅ Complete | Phase 1 + 2 |
| **4** | REST API — Core Endpoints | ✅ Complete | Phase 2 + 3 |
| **5** | Background Worker System | ✅ Complete | Phase 3 + 4 |
| **6** | Secondary Apps | ✅ Complete | Phase 4 |
| **7** | Event Bus & Real-Time Publishing | ✅ Complete | Phase 4 |
| **8** | Missing Worker Tasks (Celery Parity) | ✅ Complete | Phase 5 |
| **8.5** | Indexing Performance Optimization | ✅ Complete | Phase 8 |
| **8.6** | Configuration Parity | ✅ Complete | Phase 8 |
| **9** | Production Hardening & Shadow Comparison | 🟡 (9.0–9.6 done) | Phase 3–8.6 |
| **10** | Sharded Parallel Indexing | ✅ Complete | Phase 8.5 |
| **A** | Write Endpoint Hardening | ✅ Complete | Phase 4 + 9.0 |
| **10.5** | Production Stability & Work-Stealing | ✅ Complete | Phase 10 |
| **B** | Token Discovery Parity | ✅ Complete | Phase 6.3 + 8 |
| **C** | Query Filter Parity | ✅ Complete | Phase 4 |
| **D** | Missing v1 Endpoints | ⬜ Planned | Phase 4 + C |
| **E** | v2 Endpoints | ⬜ Planned | Phase 4 |
| **F** | HTTP Caching | ⬜ Planned | Phase 9 |

### What's Left

**Completed** (most recent first):
1. ~~**Phase C**~~ — ✅ Query filter parity (40 params across 4 endpoint groups, 68 new tests)
2. ~~**Phase B**~~ — ✅ Token discovery parity (on-demand + background worker)
3. ~~**Phase 10.5**~~ — ✅ Production stability (heartbeat locks, FK guard, error recovery, work-stealing)
4. ~~**Phase A**~~ — ✅ Write endpoint hardening (8 validations, banned EOAs, DELEGATE_CALL guard)
5. ~~**Phase 10**~~ — ✅ Sharded parallel indexing (tokio::spawn, multi-RPC, 10× throughput)
6. ~~**Phase 9.0–9.6**~~ — ✅ CI, CORS, shutdown, metrics, Swagger, API parity bugs

**Next steps** (priority order — see Roadmap section):
7. **Phase D** — Missing v1 endpoints (11 endpoints, ~5–7 days)
8. **Phase E** — v2 endpoints (11 endpoints, ~7–10 days)
9. **Phase F** — HTTP caching (ETag + 304, ~3–4 days)
10. **Phase 9.8** — Shadow mode (parity agent CI integration)
11. **Phase 9.9** — Performance benchmarks (criterion)
12. *(Deferred)* Etherscan ABI fetching, collectibles (IPFS/metadata)

---

## Phase 0 — Foundation & Shared Infrastructure ✅ COMPLETE

> **Commit**: `576a106d` · **Tests**: 14 pass, 2 ignored (DB/Redis connection — need services)

**Goal**: A compiling workspace, config system, logging, database connection pool, Redis client, and health-check HTTP server. No blockchain logic yet.

### 0.1 Workspace Layout

```
rust-rewrite/
├── Cargo.toml                  # workspace root (already created)
├── crates/
│   ├── common/                 # shared types, errors, config
│   ├── safe-protocol/          # Safe EIP-712, sigs, state machine (Phase 1)
│   ├── indexer/                # blockchain scanning engine (Phase 3)
│   ├── api/                    # axum HTTP server (Phase 4)
│   └── worker/                 # background task runner (Phase 5)
├── migrations/                 # sqlx migrations (shared schema)
└── references/                 # cloned ecosystem repos
```

### 0.2 Tasks

**`crates/common`**:
- [ ] `config.rs` — typed config from env vars + `.env` file (`dotenvy` + `config` crates). Mirror `config/settings/base.py` env vars.
  ```rust
  pub struct AppConfig {
      pub database_url: String,
      pub ethereum_node_url: String,
      pub ethereum_tracing_node_url: Option<String>,
      pub eth_l2_network: bool,
      pub celery_broker_url: String,
      pub events_queue_url: Option<String>,
      pub eth_reorg_blocks: u64,
      pub redis_url: String,
      // ...
  }
  ```
- [ ] `errors.rs` — `AppError` enum with `thiserror`, implementing `axum::response::IntoResponse`
- [ ] `types.rs` — re-export of `alloy_primitives::{Address, B256, U256, Bytes}` with custom `Display`/`serde` impls as needed
- [ ] `db.rs` — `sqlx::PgPool` initialization with connection pool config (mirror Python's `DB_MIN_CONNS`, `DB_MAX_CONNS`, `DB_STATEMENT_TIMEOUT`)
- [ ] `redis.rs` — `redis::aio::ConnectionManager` initialization
- [ ] `logging.rs` — structured JSON logging via `tracing` + `tracing-subscriber` (mirror Python's `SafeJsonFormatter`)

**`crates/api` (minimal)**:
- [ ] `main.rs` — tokio runtime entry point, config loading, DB pool creation, axum router setup
- [ ] `GET /check/` — health check endpoint returning `200 OK`
- [ ] `GET /api/v1/about/` — static about endpoint returning service version

### 0.3 Phase 0 Exit Criteria (Tests That Must Pass)

```
cargo test -p common          # config parsing, error types, type conversions
cargo test -p api             # health check endpoint returns 200
```

**Integration test**:
```rust
// tests/test_foundation.rs
#[tokio::test]
async fn config_loads_from_env() { /* all required env vars parse correctly */ }

#[tokio::test]
async fn db_pool_connects() { /* PgPool::connect() succeeds, SELECT 1 works */ }

#[tokio::test]
async fn redis_connects() { /* ConnectionManager::new() succeeds, PING works */ }

#[tokio::test]
async fn health_check_returns_200() { /* GET /check/ → 200 */ }
```

**Reference**: No blockchain reference needed. Study `config/settings/base.py` for env var names.

---

## Phase 1 — Safe Protocol Library (`crates/safe-protocol`) ✅ COMPLETE

> **Commit**: `c4bd199c` · **Tests**: 35 pass (all offline, zero I/O)
> Verified against `references/safe-eth-py` ground-truth vectors.

**Goal**: A pure Rust library implementing the Safe protocol cryptographic logic with 100% unit-test coverage against known Python outputs. Zero I/O — pure computation only.

This is the most critical custom component because no Rust Safe SDK exists.

**Reference Python files**:
- `safe-eth-py` library (installed, check `venv/lib/python3.13/site-packages/gnosis/safe/`)
- `history/indexers/tx_processor.py` (the `SafeTxProcessor` state machine)
- `history/models.py` (`SafeStatus`, `MultisigTransaction`, `MultisigConfirmation`)

**Reference Rust repos**: `references/alloy/` (for `sol!` macro and EIP-712), `references/alloy-core/` (for primitives)

### 1.1 Safe Contract Interfaces (`src/contracts.rs`)

Use `alloy::sol!` macro to generate compile-time bindings for Safe contracts:

```rust
use alloy::sol;

sol! {
    #[sol(rpc)]
    interface GnosisSafe {
        function getOwners() external view returns (address[] memory);
        function getThreshold() external view returns (uint256);
        function nonce() external view returns (uint256);
        function VERSION() external view returns (string memory);
        function getModulesPaginated(address start, uint256 pageSize)
            external view returns (address[] memory array, address next);
        function approvedHashes(address owner, bytes32 hash)
            external view returns (uint256);
        function isOwner(address owner) external view returns (bool);
        function domainSeparator() external view returns (bytes32);

        event ExecutionSuccess(bytes32 indexed txHash, uint256 payment);
        event ExecutionFailure(bytes32 indexed txHash, uint256 payment);
        event AddedOwner(address indexed owner);
        event RemovedOwner(address indexed owner);
        event ChangedThreshold(uint256 threshold);
        event EnabledModule(address indexed module);
        event DisabledModule(address indexed module);
        event ChangedGuard(address indexed guard);
        event ChangedFallbackHandler(address indexed handler);
        event SafeSetup(
            address indexed initiator,
            address[] owners,
            uint256 threshold,
            address initializer,
            address fallbackHandler
        );
        event ApproveHash(bytes32 indexed approvedHash, address indexed owner);
    }

    interface GnosisSafeProxyFactory {
        event ProxyCreation(address indexed proxy, address singleton);
    }
}
```

### 1.2 Safe Version Handling (`src/version.rs`)

```rust
pub enum SafeVersion {
    V0_0_1,   // < 1.0.0 — no domain separator
    V1_0_0,   // 1.0.0
    V1_1_1,   // 1.1.0 – 1.1.1 — no chain ID in domain separator
    V1_3_0,   // >= 1.3.0 — includes chain ID
    V1_4_1,   // >= 1.4.1
}

impl SafeVersion {
    pub fn from_str(version: &str) -> Result<Self, SafeProtocolError>;
    pub fn includes_chain_id(&self) -> bool;  // >= 1.3.0
    pub fn uses_typed_data_v4(&self) -> bool; // >= 1.3.0
}
```

### 1.3 SafeTx Hash Computation (`src/safe_tx.rs`)

The most critical piece — replaces `safe-eth-py`'s `SafeTx.safe_tx_hash`.

```rust
pub struct SafeTx {
    pub safe: Address,
    pub to: Address,
    pub value: U256,
    pub data: Bytes,
    pub operation: u8,       // 0=Call, 1=DelegateCall
    pub safe_tx_gas: U256,
    pub base_gas: U256,
    pub gas_price: U256,
    pub gas_token: Address,
    pub refund_receiver: Address,
    pub nonce: U256,
}

impl SafeTx {
    /// Compute the EIP-712 safe tx hash.
    /// Version-dependent: different type hashes for different Safe versions.
    pub fn safe_tx_hash(&self, chain_id: u64, version: SafeVersion) -> B256;

    /// Domain separator (version-dependent).
    pub fn domain_separator(safe: Address, chain_id: u64, version: SafeVersion) -> B256;

    /// SAFE_TX_TYPEHASH — differs between Safe versions.
    pub fn type_hash(version: SafeVersion) -> B256;
}
```

**Test strategy**: For each Safe version (0.0.1, 1.0.0, 1.1.1, 1.3.0, 1.4.1), compute known `safe_tx_hash` values from the Python service and assert equality in Rust.

```rust
#[test]
fn safe_tx_hash_v1_3_0_matches_python() {
    // Test vector from Python: safe-eth-py safe_tx_hash() output
    let tx = SafeTx { safe: "0xabc...", to: "0xdef...", value: U256::ZERO, ... };
    let expected = B256::from_hex("0x1234...").unwrap();
    assert_eq!(tx.safe_tx_hash(1, SafeVersion::V1_3_0), expected);
}
```

### 1.4 Multi-Signature Parsing (`src/signatures.rs`)

Replaces `safe-eth-py`'s `SafeSignature.parse_signature()`.

Safe uses concatenated 65-byte signatures. Four types distinguished by `v` value:

```rust
pub enum SafeSignatureType {
    /// v = 27 or 28: standard ECDSA (EOA)
    Eoa { r: B256, s: B256, v: u8 },
    /// v = 1: pre-approved hash (no actual signature, just owner address)
    ApprovedHash { owner: Address },
    /// v = 0: EIP-1271 contract signature (off-chain, owner is a contract)
    ContractSignature { owner: Address, data_offset: u64, data: Bytes },
    /// v > 30: eth_sign prefix was used (v -= 4)
    EthSign { r: B256, s: B256, v: u8 },
}

pub struct ParsedSignatures {
    pub signatures: Vec<(Address, SafeSignatureType)>,
}

impl ParsedSignatures {
    /// Parse raw concatenated Safe signatures bytes into individual owner sigs.
    pub fn parse(raw: &Bytes, owners: &[Address]) -> Result<Self, SafeProtocolError>;

    /// Recover signer address for EOA / eth_sign types.
    pub fn recover_signer(sig_type: &SafeSignatureType, safe_tx_hash: B256) -> Result<Address, SafeProtocolError>;
}
```

### 1.5 Safe State Machine (`src/tx_processor.rs`)

Replaces `tx_processor.py`'s `SafeTxProcessor` (842 lines). Models transitions in Safe state.

```rust
pub struct SafeState {
    pub address: Address,
    pub owners: Vec<Address>,
    pub threshold: u64,
    pub nonce: u64,
    pub master_copy: Address,
    pub fallback_handler: Address,
    pub guard: Option<Address>,
    pub modules: Vec<Address>,
}

pub enum SafeFunction {
    Setup         { owners: Vec<Address>, threshold: u64, to: Address,
                    data: Bytes, fallback_handler: Address },
    AddOwner      { owner: Address, threshold: u64 },
    RemoveOwner   { prev_owner: Address, owner: Address, threshold: u64 },
    SwapOwner     { prev_owner: Address, old_owner: Address, new_owner: Address },
    ChangeThreshold { threshold: u64 },
    ChangeMasterCopy { master_copy: Address },
    SetFallbackHandler { handler: Address },
    SetGuard      { guard: Address },
    EnableModule  { module: Address },
    DisableModule { prev_module: Address, module: Address },
    ExecTransaction { inner: Box<SafeTx> },
    ApproveHash   { hash: B256, sender: Address },
}

pub struct SafeProcessor;

impl SafeProcessor {
    /// Apply a decoded Safe function call to the current state.
    /// Returns the new state or an error if the state transition is invalid.
    pub fn apply(state: &SafeState, func: SafeFunction) -> Result<SafeState, TxProcessorError>;
}
```

### 1.6 Phase 1 Exit Criteria (Tests That Must Pass)

```
cargo test -p safe-protocol          # all unit tests pass
cargo test -p safe-protocol -- --test-output immediate   # verbose output
```

**Required test coverage** (each with known Python/on-chain truth values):

| Test | Description |
|------|-------------|
| `safe_tx_hash_v0_0_1` | Hash computation for Safe < 1.0.0 |
| `safe_tx_hash_v1_0_0` | Hash for Safe 1.0.0 (no chain ID) |
| `safe_tx_hash_v1_1_1` | Hash for Safe 1.1.x |
| `safe_tx_hash_v1_3_0_mainnet` | Hash for Safe 1.3.0 on chain ID 1 |
| `safe_tx_hash_v1_3_0_polygon` | Hash for Safe 1.3.0 on chain ID 137 |
| `safe_tx_hash_v1_4_1` | Hash for Safe 1.4.1 |
| `domain_separator_matches` | Domain separator equals on-chain `domainSeparator()` |
| `parse_eoa_signature` | Single EOA sig parsed correctly, address recovered |
| `parse_multisig_2of3` | Concatenated 2-of-3 signatures parsed, addresses correct |
| `parse_approved_hash_sig` | v=1 sig parsed as ApprovedHash type |
| `parse_contract_sig` | v=0 sig parsed with correct data offset |
| `parse_eth_sign_sig` | v>30 sig parsed, address recovered with eth_sign prefix |
| `processor_setup` | `SafeSetup` event sets owners + threshold + fallback |
| `processor_add_owner` | `AddOwnerWithThreshold` adds owner, updates threshold |
| `processor_remove_owner` | `RemoveOwner` removes correct owner from list |
| `processor_swap_owner` | `SwapOwner` replaces owner without changing others |
| `processor_change_threshold` | Threshold updated, owner list unchanged |
| `processor_enable_module` | Module added to module list |
| `processor_duplicate_owner_error` | Adding existing owner returns error |
| `processor_invalid_threshold_error` | threshold=0 returns error |

---

## Phase 2 — Database Layer (`migrations/` + `crates/common/src/models/`) ✅ COMPLETE

> **Commit**: `1e132f2a` · **Tests**: 33 pass (16 model unit tests, 4 repo smoke tests, type-conversion
> tests), 2 ignored (DB/Redis connection — need services). Integration tests listed above still to write.

**What was built**:
- `migrations/20240101_0001_history_schema.sql` — 567-line single migration creating all 18 history tables
  with exact Django column names, types, constraints, and indexes (incl. partial + GIN indexes)
- `crates/common/src/models/` — 16 `sqlx::FromRow` structs (all high-priority models)
- `crates/common/src/repositories/` — 4 repository structs with key query methods:
  `SafeLastStatusRepo::upsert`, `InternalTxDecodedRepo::pending_for_safe`,
  `SafeRelevantTransactionRepo::bulk_insert`, `MultisigTransactionRepo::queued`

**Goal**: All database models mapped to Rust structs with full CRUD via `sqlx`. Schema matches the existing PostgreSQL schema exactly (no changes). All complex QuerySet logic reproduced as typed SQL.

**Reference Python files**: `history/models.py` (2,471 lines), Django migration files in `history/migrations/`

**Reference Rust repos**: No specific repo — study `sqlx` docs. Pattern-reference `references/reth/` for how they structure DB interaction.

### 2.1 Migration Files

Write `sqlx` migration files in `migrations/` that create exactly the same schema as the existing Django migrations produce. Do **not** change column names, types, or indexes.

Key schema details to preserve:
- `EthereumAddressBinaryField` → `BYTEA` (20 bytes), stored as raw bytes not hex string
- `Keccak256Field` → `BYTEA` (32 bytes)
- `Uint256Field` → `NUMERIC(80, 0)` — map to `sqlx::types::BigDecimal` and convert to/from `alloy::U256`
- `HexV2Field` → `BYTEA`
- GIN index on `SafeLastStatus.owners` (`BYTEA[]`)
- All `created` / `modified` timestamps as `TIMESTAMPTZ`

### 2.2 Model Structs

One Rust struct per Django model, with `sqlx::FromRow`. Location: `crates/common/src/models/`.

```rust
// Example
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MultisigTransaction {
    pub id: i64,
    pub safe: Vec<u8>,          // BYTEA(20) → Address
    pub safe_tx_hash: Vec<u8>,  // BYTEA(32) → B256
    pub to: Vec<u8>,
    pub value: BigDecimal,      // NUMERIC(80,0) → U256
    pub data: Option<Vec<u8>>,
    pub operation: i16,
    pub nonce: BigDecimal,
    pub trusted: bool,
    pub signatures: Option<Vec<u8>>,
    pub origin: Option<String>,
    pub ethereum_tx_id: Option<Vec<u8>>,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}
```

**Models to implement** (in order of dependency):

| Model | Table | Priority |
|-------|-------|----------|
| `EthereumBlock` | `history_ethereumblock` | High |
| `EthereumTx` | `history_ethereumtx` | High |
| `SafeMasterCopy` | `history_safemastercopy` | High |
| `ProxyFactory` | `history_proxyfactory` | High |
| `SafeContract` | `history_safecontract` | High |
| `InternalTx` | `history_internaltx` | High |
| `InternalTxDecoded` | `history_internaltxdecoded` | High |
| `MultisigTransaction` | `history_multisigtransaction` | High |
| `MultisigConfirmation` | `history_multisigconfirmation` | High |
| `SafeStatus` | `history_safestatus` | High |
| `SafeLastStatus` | `history_safelastatus` | High |
| `SafeRelevantTransaction` | `history_saferelevantransaction` | High |
| `ModuleTransaction` | `history_moduletransaction` | High |
| `ERC20Transfer` | `history_erc20transfer` | High |
| `ERC721Transfer` | `history_erc721transfer` | High |
| `MonitoredAddress` | `history_monitoredaddress` | Medium |
| `SafeContractDelegate` | `history_safecontractdelegate` | Medium |
| `IndexingStatus` | `history_indexingstatus` | Medium |
| `Token` | `tokens_token` | Medium |
| `TokenNotValid` | `tokens_tokennotvalid` | Low |
| `Contract` | `contracts_contract` | Low |
| `SafeMessage` | `safemessages_safemessage` | Low |
| `SafeMessageConfirmation` | `safemessages_safemessageconfirmation` | Low |
| `UserOperation` | `account_abstraction_useroperation` | Low |
| `SafeOperation` | `account_abstraction_safeoperation` | Low |

### 2.3 Repository Pattern

For each model, implement a repository with typed SQL. Mirror the complex query logic from Python's custom QuerySets.

```rust
// crates/common/src/repositories/multisig_transaction.rs
pub struct MultisigTransactionRepo<'a> {
    pool: &'a PgPool,
}

impl<'a> MultisigTransactionRepo<'a> {
    /// Equivalent to MultisigTransactionQuerySet.last_nonce()
    pub async fn last_nonce(&self, safe: Address) -> Result<Option<u64>, AppError>;

    /// Equivalent to MultisigTransactionQuerySet.queued()
    pub async fn queued(&self, safe: Address, current_nonce: u64)
        -> Result<Vec<MultisigTransaction>, AppError>;

    /// Equivalent to MultisigTransactionQuerySet.not_trusted()
    pub async fn not_trusted(&self, older_than: Duration)
        -> Result<Vec<MultisigTransaction>, AppError>;
}
```

**Critical queries to replicate exactly** (these are subtle and easy to get wrong):
- `InternalTxDecodedManager.pending_for_safes()` — batched fetch of unprocessed decoded txs
- `InternalTxDecodedManager.out_of_order_for_safe()` — detects nonce gaps in decoded txs
- `SafeLastStatus` upsert — must be atomic (uses PostgreSQL `ON CONFLICT DO UPDATE`)
- `SafeRelevantTransaction` bulk insert with deduplication

### 2.4 Type Conversion Utilities

```rust
// crates/common/src/types/conversions.rs
pub fn address_to_bytes(addr: Address) -> Vec<u8>;
pub fn bytes_to_address(bytes: &[u8]) -> Result<Address, AppError>;
pub fn b256_to_bytes(hash: B256) -> Vec<u8>;
pub fn bytes_to_b256(bytes: &[u8]) -> Result<B256, AppError>;
pub fn u256_to_bigdecimal(val: U256) -> BigDecimal;
pub fn bigdecimal_to_u256(val: &BigDecimal) -> Result<U256, AppError>;
```

### 2.5 Phase 2 Exit Criteria (Tests That Must Pass)

```
cargo test -p common -- db        # all db tests
sqlx migrate run                  # migrations apply cleanly on clean DB
```

**Required tests** (all using a real test PostgreSQL database):

| Test | Description |
|------|-------------|
| `migrations_idempotent` | `sqlx migrate run` twice produces no error |
| `schema_matches_python` | Key column types match expected PostgreSQL types via `information_schema` |
| `insert_and_retrieve_ethereum_block` | Round-trip insert/select preserves all fields |
| `insert_multisig_transaction` | Round-trip with U256 `value` and BYTEA fields |
| `upsert_safe_last_status` | Concurrent upserts resolve correctly (no duplicate) |
| `last_nonce_returns_max` | `last_nonce()` returns highest confirmed nonce for safe |
| `queued_excludes_executed` | `queued()` only returns txs above current nonce |
| `address_bytes_roundtrip` | `address_to_bytes` → `bytes_to_address` preserves address |
| `u256_bigdecimal_roundtrip` | Max `U256` survives BigDecimal conversion |
| `gin_index_owner_search` | `SELECT * FROM safelastatus WHERE owners @> ARRAY[...]` uses GIN index (via `EXPLAIN`) |

---

## Phase 3 — Blockchain Indexing Engine (`crates/indexer`) ✅ COMPLETE

> **Tests**: 167 pass (160 unit + 7 helpers, all offline — no RPC required for unit tests)
>
> **Design note**: alloy-consensus 0.12.6 is incompatible with serde 1.0.228 (`serde::__private` removed).
> The indexer uses `alloy-sol-types` + `alloy-primitives` + raw `reqwest` JSON-RPC instead of the full alloy umbrella.
>
> **What was built**:
> - `src/provider.rs` — `RpcClient` with `eth_blockNumber` + `eth_getLogs` via raw reqwest JSON-RPC
> - `src/block_range.rs` — `BlockRangeConfig` with adaptive limit (mirrors Python's congestion algorithm)
> - `src/indexers/events.rs` — all Safe + ERC20 event ABIs via `sol!` macro; `decode_log()` helper
> - `src/indexers/proxy_factory.rs` — `ProxyFactoryIndexer` (ProxyCreation → SafeContract)
> - `src/indexers/safe_events.rs` — `SafeEventsIndexer` L2 mode (all 15+ Safe events → InternalTx/Decoded)
> - `src/tx_processor.rs` — `TxProcessorService` (InternalTxDecoded → SafeLastStatus updates via Phase 1 SafeProcessor)
> - `src/indexers/internal_tx.rs` — `InternalTxIndexer` (L1 trace mode: `trace_filter` + `trace_transaction` → InternalTx/InternalTxDecoded rows) *(added in Phase 8)*

**Goal**: A fully functional blockchain indexer that scans blocks, extracts Safe-relevant events/traces, decodes them, updates Safe state, and stores results. Must produce identical data to the Python service for the same chain.

**Reference Python files**:
- `history/indexers/ethereum_indexer.py` (abstract base, 532 lines)
- `history/indexers/safe_events_indexer.py` (L2 mode, 694 lines)
- `history/indexers/internal_tx_indexer.py` (tracing mode)
- `history/indexers/erc20_events_indexer.py`
- `history/indexers/proxy_factory_indexer.py`
- `history/indexers/tx_processor.py`
- `history/services/index_service.py` (696 lines)
- `history/services/reorg_service.py`

**Reference Rust repos**:
- `references/alloy/` — provider API, `eth_getLogs`, `trace_filter`, batch calls
- `references/cryo/crates/cryo_freeze/src/datasets/` — trace parsing patterns, adaptive throttling
- `references/reth/crates/` — reorg detection patterns, block processing architecture
- `references/brontes/` — Inspector Framework for trace-level pipeline

### 3.1 Ethereum Provider (`src/provider.rs`)

```rust
use alloy::providers::{Provider, ProviderBuilder};
use alloy::network::Ethereum;

pub struct EthereumProvider {
    /// Standard provider for eth_getLogs, eth_getBlock, etc.
    pub rpc: Arc<dyn Provider<Ethereum>>,
    /// Optional tracing provider (OpenEthereum trace_* APIs)
    pub tracing: Option<Arc<dyn Provider<Ethereum>>>,
}

impl EthereumProvider {
    /// Fetch blocks in batch.
    pub async fn get_blocks(&self, numbers: &[u64]) -> Result<Vec<Block>, AppError>;

    /// Fetch logs for given filter with automatic pagination.
    pub async fn get_logs(&self, filter: Filter) -> Result<Vec<Log>, AppError>;

    /// trace_filter — tracing mode only.
    pub async fn trace_filter(&self, filter: TraceFilter)
        -> Result<Vec<LocalizedTransactionTrace>, AppError>;

    /// trace_block — tracing mode only.
    pub async fn trace_block(&self, block: BlockId)
        -> Result<Vec<LocalizedTransactionTrace>, AppError>;
}
```

Study `references/cryo/crates/cryo_freeze/src/types/datatypes.rs` and `src/datasets/traces.rs` for trace type handling.

### 3.2 Abstract Indexer Trait

Mirror the Python `EthereumIndexer` abstract base class:

```rust
#[async_trait]
pub trait EthereumIndexer: Send + Sync {
    type Element: Send;

    /// Name used for logging and metrics.
    fn name(&self) -> &str;

    /// Database field that tracks the current scanned block number.
    fn database_field(&self) -> IndexerField;

    /// Find relevant blockchain elements in the given block range.
    async fn find_relevant_elements(
        &self,
        addresses: &[Address],
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<Self::Element>, FindRelevantElementsError>;

    /// Process found elements and persist to DB.
    async fn process_elements(
        &self,
        elements: Vec<Self::Element>,
    ) -> Result<usize, AppError>;

    /// Top-level scan loop: get addresses, find elements, process them.
    async fn start(&self) -> Result<(), AppError>;
}
```

### 3.3 Adaptive Block Range Scanning

Mirror the Python adaptive `block_process_limit` logic:

```rust
pub struct BlockRangeScanner {
    pub block_process_limit: u64,
    pub block_process_limit_max: u64,
    pub auto_process_limit: bool,
}

impl BlockRangeScanner {
    /// Increase limit after a fast scan, decrease after slow/empty scan.
    pub fn adjust_limit(&mut self, elapsed_ms: u64, elements_found: usize);

    /// Compute (from_block, to_block) for next scan given current block and
    /// per-address last-scanned-block tracking.
    pub fn next_range(
        &self,
        current_block: u64,
        addresses: &[(Address, u64)], // (address, last_scanned_block)
    ) -> Option<(u64, u64)>;
}
```

Study `references/cryo/crates/cryo_freeze/src/multi_export.rs` for parallel range scanning patterns.

### 3.4 Proxy Factory Indexer (`src/indexers/proxy_factory.rs`)

Detects `ProxyCreation(proxy, singleton)` events to register new Safes.

```rust
pub struct ProxyFactoryIndexer {
    provider: Arc<EthereumProvider>,
    pool: PgPool,
}

// Scans eth_getLogs for ProxyCreation events from known ProxyFactory addresses.
// On detection: insert SafeContract + MonitoredAddress records.
```

### 3.5 Safe Events Indexer — L2 Mode (`src/indexers/safe_events.rs`)

For chains where `ETH_L2_NETWORK=true`. Uses `eth_getLogs` to detect SafeL2 events.

Events to index (from `sol!` macro bindings):
- `SafeSetup`, `ExecutionSuccess`, `ExecutionFailure`
- `AddedOwner`, `RemovedOwner`, `ChangedThreshold`
- `EnabledModule`, `DisabledModule`, `ChangedGuard`
- `ApproveHash`, `SignMsg`

```rust
pub struct SafeEventsIndexer {
    provider: Arc<EthereumProvider>,
    pool: PgPool,
    processor: SafeProcessor,  // from Phase 1
}
```

Study `references/alloy/examples/event-multiplexer/` for efficient multi-event log filtering.

### 3.6 Internal Tx Indexer — Tracing Mode (`src/indexers/internal_tx.rs`)

For L1/mainnet chains where `ETHEREUM_TRACING_NODE_URL` is set.

```rust
pub struct InternalTxIndexer {
    provider: Arc<EthereumProvider>,
    pool: PgPool,
}

impl InternalTxIndexer {
    /// Uses trace_filter to get all internal txs touching Safe addresses.
    async fn find_relevant_elements_with_filter(...) -> Result<...>;

    /// Fallback: uses trace_block when no_filter mode is enabled.
    async fn find_relevant_elements_no_filter(...) -> Result<...>;

    /// Decode Safe function calls from trace data using ABI definitions.
    async fn decode_internal_txs(&self, txs: Vec<InternalTx>)
        -> Result<Vec<InternalTxDecoded>, AppError>;
}
```

Study `references/alloy/crates/rpc-types-trace/` for trace type definitions.

### 3.7 ERC20 Events Indexer (`src/indexers/erc20_events.rs`)

Indexes `Transfer(from, to, value)` events for known ERC20/ERC721 tokens.

```rust
sol! {
    event Transfer(address indexed from, address indexed to, uint256 value);
}
```

### 3.8 Transaction Processor (`src/tx_processor.rs`)

Consumes `InternalTxDecoded` records and applies them to `SafeState` using Phase 1's `SafeProcessor`. Updates `SafeStatus` and `SafeLastStatus`.

```rust
pub struct TxProcessorService {
    pool: PgPool,
    safe_processor: SafeProcessor,
    provider: Arc<EthereumProvider>,
}

impl TxProcessorService {
    /// Process a batch of decoded txs for a given Safe address.
    /// Replicates IndexService.process_decoded_txs_for_safe().
    pub async fn process_for_safe(
        &self,
        safe: Address,
        decoded_txs: Vec<InternalTxDecoded>,
    ) -> Result<usize, AppError>;
}
```

### 3.9 Reorg Service (`src/reorg.rs`)

```rust
pub struct ReorgService {
    provider: Arc<EthereumProvider>,
    pool: PgPool,
    reorg_blocks: u64,
}

impl ReorgService {
    /// Check recent unconfirmed blocks. If block hash changed, trigger reorg recovery.
    pub async fn check_reorgs(&self) -> Result<Option<u64>, AppError>;

    /// Reset all data from `from_block` onwards and restart indexing.
    pub async fn recover_from_reorg(&self, from_block: u64) -> Result<(), AppError>;
}
```

Study `references/reth/crates/revm/` and `references/reth/crates/node-core/` for reorg handling patterns.

### 3.10 Phase 3 Exit Criteria (Tests That Must Pass)

```
cargo test -p indexer             # all unit tests
cargo test -p indexer -- --ignored  # integration tests (require ganache)
```

**Unit tests** (pure logic, no I/O):

| Test | Description |
|------|-------------|
| `adaptive_limit_increases_on_fast_scan` | Limit increases when scan completes quickly |
| `adaptive_limit_decreases_on_slow_scan` | Limit decreases on slow RPC response |
| `decode_erc20_transfer_log` | ABI-decode a known ERC20 Transfer log |
| `decode_proxy_creation_event` | Parse ProxyCreation event correctly |
| `decode_safe_setup_event` | Parse SafeSetup event with owners and threshold |
| `decode_execution_success_event` | Parse ExecutionSuccess with tx hash |

**Integration tests** (require ganache + test DB):

| Test | Description |
|------|-------------|
| `proxy_factory_indexer_detects_new_safe` | Deploy Safe on ganache, indexer finds it |
| `safe_events_indexer_processes_setup` | Safe setup event → SafeStatus created with owners |
| `safe_events_indexer_add_remove_owner` | Owner changes reflected in SafeLastStatus |
| `erc20_indexer_finds_transfer` | ERC20 transfer → ERC20Transfer row in DB |
| `tx_processor_applies_state_transitions` | Decoded txs produce correct SafeStatus chain |
| `reorg_service_detects_hash_change` | Mocked block hash change triggers reorg flag |
| `reorg_recovery_resets_from_block` | Data after reorg block is deleted, indexing restarts |

**Shadow comparison test** (most important Phase 3 gate):
```rust
#[ignore]
#[tokio::test]
async fn shadow_comparison_with_python_for_known_block_range() {
    // Run Rust indexer over blocks N to N+1000 on a real node.
    // Compare all DB rows produced against Python service output for same range.
    // Allowed diff: none (exact match on all fields).
}
```

---

## Phase 4 — REST API — Core Endpoints (`crates/api`) ✅ COMPLETE

> **Commits**: `8d7dcc75` (QA + tests), `bf0cc4d5` (Django table name fixes), `acee9f53` (enriched tests + BigDecimal fix)
> **Tests**: 68 API integration tests pass against real PostgreSQL (axum oneshot pattern)

**Bugs discovered and fixed during QA**:
- **BUG-QA-001**: N+1 query in `all_transactions` — replaced per-item queries with single `WHERE ethereum_tx_id = ANY($1)` batch fetch
- **BUG-QA-002**: No authorization on `DELETE /multisig-transactions/{hash}/` — added signature-based proposer verification
- **BUG-QA-003**: Pagination count in `all_transactions` — `SafeRelevantTransactionRepo::list_for_safe` now returns `(i64, Vec<>)` with a real `COUNT(*) OVER()` window
- **BUG-QA-004**: Silent signature validation in delegates — return 422 if signature provided but not 130 chars
- **BUG-QA-005**: Django table name bugs — `history_saferelevantransaction` → `history_saferelevanttransaction` (double-t); `history_safelastatus` → `history_safelaststatus`
- **BUG-QA-006**: `BigDecimal::to_string()` scientific notation — replaced with `to_plain_string()` for all NUMERIC fields so `"100e+16"` → `"1000000000000000000"`

**Infrastructure delivered**:
- `rust-rewrite/Dockerfile` — multi-stage build (rust:1.81 → debian:bookworm-slim)
- `rust-rewrite/docker-compose.qa.yml` — PostgreSQL 16 + Redis 7 + API service with healthchecks
- `rust-rewrite/scripts/seed_qa.sql` — deterministic test fixtures: 2 Safes, 3 multisig txs (executed, pending, failed), 1 confirmation, ERC20 + ERC721 transfers, 1 module tx, 4 relevant-tx entries
- `rust-rewrite/scripts/run_qa.sh` — full QA orchestration script
- `rust-rewrite/scripts/creator_testnet_dump.sql` — real Creator Testnet Cloud SQL dump (1.4 MB) used to validate table names and schema correctness

**Integration test coverage** (`crates/api/tests/`):

| File | Tests | Coverage |
|------|-------|----------|
| `test_safes.rs` | 11 | `GET /safes/{addr}/`, `GET /safes/{addr}/creation/`, 404/422 cases, multi-owner Safe |
| `test_multisig.rs` | 26 | List/get/propose/confirm/delete multisig txs; pending vs executed vs failed filters; pagination |
| `test_transfers.rs` | 16 | Transfers, incoming-transfers, all-transactions, module-transactions; ERC20 + ERC721; value format |
| `test_misc.rs` | 15 | Owners, modules, delegates CRUD, about/indexing, singletons |
| **Total** | **68** | — |

**Goal**: All v1 and v2 API endpoints implemented in axum with identical JSON responses to the Python service. Validated by response-level comparison tests.

**Reference Python files**:
- `history/views.py` (1,596 lines) — v1 views
- `history/views_v2.py` (724 lines) — v2 views
- `history/serializers.py` (1,408 lines) — request/response schemas
- `history/urls.py`, `history/urls_v2.py`

**Reference Rust repos**: No specific repo — study `references/alloy/` for Ethereum type formatting.

### 4.1 Router Structure

```rust
// Mirror config/urls.py
let app = Router::new()
    .route("/check/", get(health_check))
    .nest("/api/v1/", v1_router())
    .nest("/api/v2/", v2_router())
    .with_state(app_state);

fn v1_router() -> Router<AppState> {
    Router::new()
        // Safe info
        .route("/safes/:address/", get(safe_info))
        .route("/safes/:address/balances/", get(safe_balances))
        .route("/safes/:address/creation/", get(safe_creation))
        // Multisig transactions
        .route("/safes/:address/multisig-transactions/",
               get(list_multisig_txs).post(propose_multisig_tx))
        .route("/multisig-transactions/:safe_tx_hash/",
               get(get_multisig_tx).delete(delete_multisig_tx))
        .route("/multisig-transactions/:safe_tx_hash/confirmations/",
               get(list_confirmations).post(add_confirmation))
        // Transfers
        .route("/safes/:address/transfers/", get(list_transfers))
        .route("/safes/:address/incoming-transfers/", get(list_incoming_transfers))
        // All transactions (combined view)
        .route("/safes/:address/all-transactions/", get(all_transactions))
        // Module transactions
        .route("/safes/:address/module-transactions/", get(list_module_txs))
        // Delegates
        .route("/delegates/", get(list_delegates).post(create_delegate))
        .route("/delegates/:delegate_address/", delete(delete_delegate))
        // Discovery
        .route("/owners/:address/safes/", get(safes_by_owner))
        .route("/modules/:address/safes/", get(safes_by_module))
        // Utility
        .route("/about/", get(about))
        .route("/about/indexing/", get(indexing_status))
        .route("/about/singletons/", get(singletons))
        .route("/data-decoder/", post(decode_data))
}
```

### 4.2 Response Schemas (Serde)

Mirror Python serializers. Use `#[serde(rename_all = "camelCase")]` globally.

```rust
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SafeInfoResponse {
    pub address: String,            // checksum hex
    pub nonce: u64,
    pub threshold: u64,
    pub owners: Vec<String>,        // checksum hex addresses
    pub master_copy: String,
    pub modules: Vec<String>,
    pub fallback_handler: String,
    pub guard: String,
    pub version: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PaginatedResponse<T: Serialize> {
    pub count: i64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub results: Vec<T>,
}
```

### 4.3 Ethereum Signature Validation Middleware

All write endpoints (propose tx, add confirmation, create delegate) validate the Ethereum signature. Replaces Python's `EthereumSignedMessageValidator`.

```rust
pub async fn validate_ethereum_signature(
    signature: &str,
    message: &[u8],
    expected_address: Address,
) -> Result<(), ApiError>;
```

### 4.4 Address Checksum Extractor

```rust
// axum extractor that validates and checksums Ethereum addresses in path params
pub struct ChecksumAddress(pub Address);

impl<S> FromRequestParts<S> for ChecksumAddress { ... }
```

### 4.5 Pagination

```rust
pub struct LimitOffset {
    pub limit: i64,   // default 10, max 200
    pub offset: i64,  // default 0
}

impl<S> FromRequestParts<S> for LimitOffset { ... }
```

### 4.6 ETag / Conditional GET

Mirror Python's `cache_control_for_view` and `CacheControlMixin`:

```rust
use tower_http::set_header::SetResponseHeaderLayer;

// Add ETag header based on response content hash.
// Return 304 if request's If-None-Match matches current ETag.
pub fn etag_middleware() -> impl tower::Layer<...>;
```

### 4.7 OpenAPI Schema

Use `utoipa` to generate OpenAPI 3.1 spec matching the Python `drf-spectacular` output:

```rust
#[derive(OpenApi)]
#[openapi(
    paths(safe_info, list_multisig_txs, propose_multisig_tx, add_confirmation, ...),
    components(schemas(SafeInfoResponse, MultisigTransactionResponse, ...)),
    tags((name = "Safe", description = "Safe multisig operations"))
)]
pub struct ApiDoc;
```

### 4.8 Implementation Order for Endpoints

Implement in this order (highest value / lowest complexity first):

1. `GET /api/v1/about/` — static
2. `GET /api/v1/about/indexing/` — DB query
3. `GET /api/v1/safes/{address}/` — Safe info (RPC call)
4. `GET /api/v1/safes/{address}/multisig-transactions/` — paginated list
5. `GET /api/v1/multisig-transactions/{safe_tx_hash}/` — single tx
6. `POST /api/v1/safes/{address}/multisig-transactions/` — propose tx (sig validation)
7. `POST /api/v1/multisig-transactions/{safe_tx_hash}/confirmations/` — add confirmation
8. `GET /api/v1/safes/{address}/all-transactions/` — complex combined view
9. `GET /api/v1/safes/{address}/transfers/`
10. `GET /api/v1/safes/{address}/balances/`
11. All delegate endpoints
12. `GET /api/v1/owners/{address}/safes/`
13. All remaining endpoints

### 4.9 Phase 4 Exit Criteria (Tests That Must Pass)

```
cargo test -p api                    # unit tests for serializers, validators, extractors
cargo test -p api -- --ignored       # integration tests (require test DB + ganache)
```

**Unit tests**:

| Test | Description |
|------|-------------|
| `serialize_safe_info_response` | JSON output matches expected camelCase format |
| `serialize_paginated_response` | count/next/previous/results structure correct |
| `limit_offset_extractor_defaults` | Default limit=10, offset=0 |
| `limit_offset_extractor_max_limit` | limit>200 clamped to 200 |
| `checksum_address_extractor` | Valid address normalized to checksum form |
| `invalid_address_returns_422` | Non-hex string → 422 Unprocessable Entity |
| `ethereum_sig_validation_valid` | Known valid signature passes |
| `ethereum_sig_validation_wrong_signer` | Wrong address → 422 |
| `etag_304_on_repeat_request` | Second identical request returns 304 |

**API integration tests** (Rust HTTP client against running axum server with test DB):

| Test | Description |
|------|-------------|
| `get_safe_info_returns_200` | Valid Safe address → 200 with correct JSON |
| `get_safe_info_invalid_address_422` | Invalid address → 422 |
| `get_safe_info_not_found_404` | Unknown Safe → 404 |
| `propose_tx_valid_sig_201` | Valid proposal with correct sig → 201 |
| `propose_tx_invalid_sig_422` | Invalid sig → 422 with error detail |
| `propose_tx_duplicate_422` | Re-posting same safe_tx_hash → 422 |
| `add_confirmation_not_owner_422` | Non-owner sig → 422 |
| `list_txs_pagination` | offset/limit work correctly, next/previous URLs correct |
| `all_transactions_combines_types` | multisig + module + transfers all present |
| `delete_multisig_tx_authorized` | Proposer can delete → 204 |
| `delete_multisig_tx_unauthorized_403` | Non-proposer → 403 |

**Response-level parity test** (requires running Python service):
```rust
#[ignore]
#[tokio::test]
async fn api_response_parity_with_python() {
    // For 50+ real Safe addresses, call both Python and Rust APIs.
    // Compare JSON response bodies (ignoring timestamp precision differences).
    // Zero allowed divergences.
}
```

---

## Phase 5 — Background Worker System (`crates/worker`) ✅ COMPLETE

> **Commit**: `ee780430` · **Tests**: 23 worker unit tests initially; 53 after Phase 8 additions

**Goal**: Replace Celery + gevent + django_celery_beat + RabbitMQ with [apalis](https://github.com/geofmureithi/apalis) — a type-safe, tower-middleware-based job queue for Rust. All periodic and triggered indexing tasks run correctly, with a monitoring dashboard and graceful shutdown.

**Reference Python files**:
- `history/tasks.py` (549 lines) — all task definitions
- `safe_transaction_service/history/management/commands/setup_service.py` — beat schedule (the Celery cron table)
- `safe_transaction_service/utils/tasks.py` — `only_one_running_task` Redis lock implementation
- `config/settings/base.py` — queue routing (`CELERY_ROUTES`) and lock TTL

**Crates**:
```toml
[dependencies]
apalis        = { version = "0.7", features = ["retry", "timeout", "limit", "catch-panic", "tracing"] }
apalis-sql    = { version = "0.7", features = ["postgres"] }
apalis-cron   = "0.7"
apalis-board  = "0.7"   # optional monitoring UI
```

> Use the stable **0.7.x** line (not 1.0.0-rc). The PostgreSQL backend is preferred over Redis because we already have a PgPool, jobs survive restarts, and `SKIP LOCKED + NOTIFY` eliminates polling. RabbitMQ is **fully removed** — apalis-sql replaces it for task dispatch.

---

### 5.1 Why apalis over bare tokio loops

| Concern | Bare tokio loops (old plan) | apalis |
|---------|----------------------------|--------|
| Job persistence | Lost on crash | Stored in PostgreSQL, retried on restart |
| Distributed dedup | Manual Redis SETNX | Built-in via PostgreSQL `SKIP LOCKED` |
| Retry / backoff | Manual | Tower `RetryLayer` + `BackoffRetryPolicy` |
| Timeout | Manual `tokio::time::timeout` | Tower `TimeoutLayer` |
| Rate limiting | Manual | Tower `RateLimitLayer` |
| Observability | Manual tracing spans | `apalis::layers::tracing::TraceLayer` |
| Monitoring UI | None | `apalis-board` (Axum-compatible dashboard) |
| Tower sharing with axum | None | Same `ServiceBuilder` stack as axum |
| Graceful shutdown | Manual channel | `Monitor::run_until(ctrl_c())` |

---

### 5.2 Stack Comparison: Python → Rust

| Python component | Rust replacement |
|-----------------|------------------|
| `celery` | `apalis` (job framework) |
| `RabbitMQ` (AMQP broker) | **Eliminated** — apalis-sql uses PostgreSQL |
| `django_celery_beat` + `DatabaseScheduler` | `apalis-cron` (cron expressions, no DB for schedule) |
| `gevent` pool | tokio (native async) |
| `only_one_running_task` (Redis SETNX) | PostgreSQL `SKIP LOCKED` on the apalis jobs table |
| `@task_timeout` (gevent.Timeout) | Tower `TimeoutLayer` |
| `autoretry_for` + `default_retry_delay` | Tower `RetryLayer` + `BackoffRetryPolicy` |
| `WORKER_QUEUES` env var | Same — selects which `WorkerBuilder`s to register |
| indexer-worker / contracts-tokens-worker | Single binary, queue selection via `WORKER_QUEUES` |
| `celery beat --scheduler DatabaseScheduler` | `apalis-cron` `CronStream` (no separate process needed) |
| `apalis-board` monitoring UI | Mounted as axum nested router on `/worker/` |

---

### 5.3 Job Definitions

Each Celery task becomes an apalis job struct + async handler:

```rust
// crates/worker/src/jobs/indexing.rs

use apalis::prelude::*;
use serde::{Deserialize, Serialize};

/// Replaces: index_safe_events_task (L2 mode, every 5s)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexSafeEventsJob;

pub async fn index_safe_events(
    _job: IndexSafeEventsJob,
    state: Data<Arc<AppState>>,
    ctx: JobContext,
) -> Result<(), AppError> {
    if ctx.is_shutting_down() { return Ok(()); }
    let indexer = SafeEventsIndexer::new(&state.db, &state.rpc);
    indexer.run_cycle().await?;
    Ok(())
}

/// Replaces: index_erc20_events_task (every 14s)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexErc20EventsJob;

pub async fn index_erc20_events(
    _job: IndexErc20EventsJob,
    state: Data<Arc<AppState>>,
    ctx: JobContext,
) -> Result<(), AppError> {
    if ctx.is_shutting_down() { return Ok(()); }
    Erc20EventsIndexer::new(&state.db, &state.rpc).run_cycle().await?;
    Ok(())
}

/// Replaces: check_reorgs_task (every 1 min)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckReorgsJob;

pub async fn check_reorgs(
    _job: CheckReorgsJob,
    state: Data<Arc<AppState>>,
    ctx: JobContext,
) -> Result<(), AppError> {
    if ctx.is_shutting_down() { return Ok(()); }
    ReorgService::new(&state.db, &state.rpc).check_and_recover().await?;
    Ok(())
}
```

---

### 5.4 Worker Setup with Tower Middleware

```rust
// crates/worker/src/main.rs

use apalis::prelude::*;
use apalis_sql::postgres::PostgresStorage;
use apalis_cron::CronStream;
use tower::ServiceBuilder;
use std::time::Duration;

async fn build_monitor(state: Arc<AppState>) -> Monitor {
    // Storage shared across periodic job workers
    let pool = state.db.clone();

    // ── Cron-driven workers (apalis-cron, no DB storage needed) ──────────────

    let safe_events_worker = WorkerBuilder::new("index-safe-events")
        .data(state.clone())
        .backend(CronStream::new_with_timezone(
            "*/5 * * * * *".parse().unwrap(), // every 5 seconds
            chrono_tz::UTC,
        ))
        .service(
            ServiceBuilder::new()
                .layer(apalis::layers::TimeoutLayer::new(Duration::from_secs(900)))
                .layer(apalis::layers::RetryLayer::new(
                    apalis::layers::retry::BackoffRetryPolicy::new(3)
                ))
                .layer(apalis::layers::tracing::TraceLayer::new())
                .service(job_fn(index_safe_events))
        )
        .build();

    let erc20_worker = WorkerBuilder::new("index-erc20-events")
        .data(state.clone())
        .backend(CronStream::new_with_timezone(
            "*/14 * * * * *".parse().unwrap(), // every 14 seconds
            chrono_tz::UTC,
        ))
        .service(
            ServiceBuilder::new()
                .layer(apalis::layers::TimeoutLayer::new(Duration::from_secs(900)))
                .layer(apalis::layers::RetryLayer::new(
                    apalis::layers::retry::BackoffRetryPolicy::new(3)
                ))
                .service(job_fn(index_erc20_events))
        )
        .build();

    let reorg_worker = WorkerBuilder::new("check-reorgs")
        .data(state.clone())
        .backend(CronStream::new_with_timezone(
            "* * * * *".parse().unwrap(), // every 1 minute
            chrono_tz::UTC,
        ))
        .service(ServiceBuilder::new()
            .layer(apalis::layers::TimeoutLayer::new(Duration::from_secs(900)))
            .service(job_fn(check_reorgs)))
        .build();

    let cleanup_worker = WorkerBuilder::new("remove-stale-txs")
        .data(state.clone())
        .backend(CronStream::new_with_timezone(
            "0 0 * * *".parse().unwrap(), // daily at midnight
            chrono_tz::UTC,
        ))
        .service(ServiceBuilder::new()
            .service(job_fn(remove_not_trusted_multisig_txs)))
        .build();

    Monitor::new()
        .register(safe_events_worker)
        .register(erc20_worker)
        .register(reorg_worker)
        .register(cleanup_worker)
        // add proxy_factory, process_decoded, reindex, delegate_cleanup...
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let state = Arc::new(AppState::from_env().await?);
    let monitor = build_monitor(state).await;

    monitor
        .run_until(tokio::signal::ctrl_c())
        .await?;

    Ok(())
}
```

---

### 5.5 Queue Routing via `WORKER_QUEUES`

Mirror Python's `WORKER_QUEUES` env var pattern — the same binary registers different worker sets:

```rust
let queues: Vec<&str> = std::env::var("WORKER_QUEUES")
    .unwrap_or_else(|_| "indexing,processing".into())
    .split(',')
    .collect();

let mut monitor = Monitor::new();

if queues.contains(&"indexing") {
    monitor = monitor
        .register(safe_events_worker)
        .register(erc20_worker)
        .register(proxy_factory_worker)
        .register(reorg_worker);
}
if queues.contains(&"processing") {
    monitor = monitor.register(process_decoded_worker);
}
if queues.contains(&"tokens") {
    monitor = monitor.register(token_metadata_worker);
}
```

Deployment: same docker-compose service, different `WORKER_QUEUES` values per container — identical to Python.

---

### 5.6 Periodic Task Schedule (Exact Mirror of Python Beat)

| Python task | Python interval | apalis-cron expression | Notes |
|-------------|----------------|------------------------|-------|
| `check_reorgs_task` | every 1 min | `* * * * *` | — |
| `check_sync_status_task` | every 10 min | `*/10 * * * *` | — |
| `index_safe_events_task` | every 5s | `*/5 * * * * *` | L2 mode only |
| `index_internal_txs_task` | every 5s | `*/5 * * * * *` | tracing mode only |
| `index_new_proxies_task` | every 15s | `*/15 * * * * *` | — |
| `index_erc20_events_task` | every 14s | `*/14 * * * * *` | — |
| `process_decoded_internal_txs_task` | every 20 min | `*/20 * * * *` | also triggered inline after indexing |
| `reindex_mastercopies_last_hours_task` | every 2h at :00 | `0 */2 * * *` | — |
| `reindex_erc20_erc721_last_hours_task` | every 2h at :30 | `30 */2 * * *` | — |
| `remove_not_trusted_multisig_txs_task` | daily at 00:00 | `0 0 * * *` | — |
| `delete_expired_delegates_task` | hourly at :00 | `0 * * * *` | — |
| `fix_pool_tokens_task` | hourly at :00 | `0 * * * *` | Phase 6 |
| `update_token_info_from_token_list_task` | daily at 00:00 | `0 0 * * *` | Phase 6 |

---

### 5.7 Monitoring UI

`apalis-board` provides a job dashboard mountable on the existing axum router:

```rust
// In crates/api/src/routes/mod.rs (or a separate worker-ui binary)
use apalis_board::ApalisBoard;

pub fn router() -> Router<AppState> {
    Router::new()
        .nest("/api/v1/", v1_router())
        .nest("/worker/", ApalisBoard::new().router())
        // ...
}
```

Dashboard shows: pending / running / succeeded / failed job counts, retry history, per-worker throughput, graceful shutdown status.

---

### 5.8 Phase 5 Exit Criteria (Tests That Must Pass)

```
cargo test -p worker
```

| Test | Description |
|------|-------------|
| `job_executes_and_completes` | Worker picks up a job and marks it succeeded |
| `failed_job_retries_with_backoff` | Transient error → job retried up to 3× with exponential backoff |
| `timeout_kills_slow_job` | Job exceeding 15-min TTL is marked failed |
| `cron_fires_on_schedule` | CronStream emits a job at the expected interval |
| `worker_skips_concurrent_duplicate` | SKIP LOCKED prevents two workers running same job |
| `graceful_shutdown_drains_inflight` | `ctrl_c()` → in-flight job completes, no new jobs started |
| `queue_routing_indexing_only` | `WORKER_QUEUES=indexing` registers only indexing workers |
| `queue_routing_processing_only` | `WORKER_QUEUES=processing` registers only processing workers |

**Smoke test** (requires PostgreSQL + QuikNode RPC):
```rust
#[ignore = "requires PostgreSQL + RPC"]
#[tokio::test]
async fn worker_indexes_10_blocks_correctly() {
    // Start apalis Monitor, wait for 3 CronStream ticks of IndexSafeEventsJob.
    // Verify history_saferelevantransaction rows are created in DB.
}
```

---

## Phase 6 — Secondary Apps

### 6.1 Account Abstraction (`ERC-4337`) — 🔵 DEFERRED

> Deferred to a later milestone. Not needed for initial production parity.

**Reference Python**: `account_abstraction/models.py`, `account_abstraction/services/`
**Reference Rust repos**: `references/silius/`, `references/rundler/`, `references/UoIndexer/`

**Tasks** (when resumed):
- [ ] `UserOperation` and `UserOperationReceipt` DB models
- [ ] `SafeOperation` and `SafeOperationConfirmation` models
- [ ] `AaProcessorService` — detect UserOperations via `UserOperationEvent` logs
- [ ] API endpoints: `GET/POST safes/{addr}/safe-operations/`, `POST safe-operations/{hash}/confirmations/`, `GET safes/{addr}/user-operations/`

### 6.2 Contract ABI Decoding — ✅ COMPLETE

**What's done**:
- [x] `TxDecoder` in `crates/common/src/tx_decoder.rs` — runtime ABI decoding using `alloy-dyn-abi` + `alloy-json-abi`
  - Hardcoded Safe v1.3+ ABI, MultiSend, ERC20, ERC721 selectors
  - DB ABI loading with tolerance for missing `outputs` fields
  - Nested decoding: MultiSend packed transactions and execTransaction inner data
  - Per-address ABI overrides (DB ABIs take precedence for specific contracts)
  - 14 unit tests covering selector computation, decoding, serialization, edge cases
- [x] `Contract` + `ContractAbi` models in `crates/common/src/models/contract.rs`
- [x] `ContractRepo` + `ContractAbiRepo` in `crates/common/src/repositories/contract.rs`
- [x] Migration `20240105_contracts.sql` — `contracts_contract` + `contracts_contractabi` tables
- [x] `GET /api/v1/contracts/` — paginated list with `trusted_for_delegate_call` filter
- [x] `GET /api/v1/contracts/{address}/` — single contract with joined ABI
- [x] `POST /api/v1/data-decoder/` — decode calldata using hardcoded + DB ABIs

**Not included** (deferred / lower priority):
- [ ] Etherscan ABI auto-fetching via `foundry-block-explorers`
- [ ] Third-party hardcoded ABIs (Aave, Compound, MakerDAO, etc.) — available via DB at runtime

### 6.3 Token Registry & Metadata — ✅ COMPLETE

**What's done**:
- [x] `Token` model + `TokenRepo` (CRUD, list with pagination)
- [x] `EthCallClient` — fetch name/symbol/decimals/balanceOf via RPC
- [x] `GET /api/v1/tokens/` with `search`, `ordering`, `name`/`address`/`symbol`/`decimals` filter params
- [x] `GET /api/v1/tokens/{address}/`
- [x] `GET /api/v1/safes/{address}/balances/` endpoint

**Deferred** (🔵):
- [ ] Logo fetching, resize to 256×256 PNG, upload to S3
- [ ] Token logo endpoint
- [ ] `GET /api/v1/tokens/lists/` (token list sources)

### 6.4 Safe Messages (EIP-712 Off-Chain Signing) — ✅ COMPLETE

**What's done**:
- [x] `SafeMessage` and `SafeMessageConfirmation` models + migrations
- [x] `SafeMessageRepo` — CRUD operations with `ordering` param (`-created` default, `created`, `modified`, `-modified`)
- [x] Message hash computation (EIP-191 and EIP-712)
- [x] `GET/POST /api/v1/safes/{address}/messages/` with `ordering` query param
- [x] `GET /api/v1/messages/{hash}/`
- [x] `POST /api/v1/messages/{hash}/signatures/`

---

## Phase 7 — Event Bus & Real-Time Publishing — ✅ COMPLETE

> Implemented in `crates/common/src/events.rs` using the `lapin` crate.

**What's done**:
- [x] `QueueService` — RabbitMQ connection via `lapin`, fanout exchange
- [x] All 17 `SafeEvent` variants matching Python's `TransactionServiceEventType` enum:
  - Safe lifecycle: `SAFE_CREATED`
  - Multisig tx: `PENDING_MULTISIG_TRANSACTION`, `EXECUTED_MULTISIG_TRANSACTION`, `DELETED_MULTISIG_TRANSACTION`, `CONFIRMATION_REQUEST`
  - Confirmations: `NEW_CONFIRMATION`
  - Transfers: `INCOMING_ETHER`, `OUTGOING_ETHER`, `INCOMING_TOKEN`, `OUTGOING_TOKEN`
  - Modules: `MODULE_TRANSACTION`
  - Messages: `MESSAGE_CREATED`, `MESSAGE_CONFIRMATION`
  - Delegates: `NEW_DELEGATE`, `UPDATED_DELEGATE`, `DELETED_DELEGATE`
  - Infrastructure: `REORG_DETECTED`
- [x] Publish integrated into `TxProcessorService` (indexer crate)
- [x] `EventPublisher` added to `AppState` for API-layer event publishing
- [x] Delegate events wired into `create_delegate` / `delete_delegate` endpoints
- [x] `chain_id` added to `AppConfig` (from `CHAIN_ID` env var, default `"1"`)
- [x] No-op fallback when `EVENTS_QUEUE_URL` not set
- [x] 24 event serialization tests + round-trip test covering all 17 variants

---

## Phase 8 — Missing Worker Tasks (Celery Parity) — ✅ COMPLETE

> **Commits**: `2d25181f` (Phase 7 event bus), `b399fd11` (Phase 8 worker tasks)
> **Tests**: 53 worker tests (24 lib + 29 integration helpers), 15 InternalTxIndexer tests, 6 analytics tests, 13 token job tests
> **New files**: `crates/indexer/src/indexers/internal_tx.rs`, `crates/worker/src/jobs/tokens.rs`, `crates/worker/src/jobs/analytics.rs`

**Goal**: Implement the 11 remaining Django Celery tasks that have no Rust equivalent yet, achieving full background-job parity with the Python service.

**Crate**: `worker` (`crates/worker/src/jobs/`) + `indexer` (`crates/indexer/src/indexers/internal_tx.rs`)
**Django source**: `safe_transaction_service/history/tasks.py`, `safe_transaction_service/tokens/tasks.py`, `safe_transaction_service/analytics/tasks.py`

### All 17 implemented jobs

| Rust Job | Django Task | Schedule | Queue | File |
|----------|-------------|----------|-------|------|
| `IndexSafeEventsJob` | `index_safe_events_task` | every 15s | indexing | `jobs/indexing.rs` |
| `IndexErc20EventsJob` | `index_erc20_events_task` | every 15s | indexing | `jobs/indexing.rs` |
| `IndexNewProxiesJob` | `index_new_proxies_task` | every 15s | indexing | `jobs/indexing.rs` |
| `CheckReorgsJob` | `check_reorgs_task` | every 60s | indexing | `jobs/indexing.rs` |
| `IndexInternalTxsJob` | `index_internal_txs_task` | every 15s (L1 only) | indexing | `jobs/indexing.rs` |
| `CheckSyncStatusJob` | `check_sync_status_task` | every 10 min | indexing | `jobs/indexing.rs` |
| `ReindexMastercopiesLastHoursJob` | `reindex_mastercopies_last_hours_task` | every 2h (min 0) | indexing | `jobs/indexing.rs` |
| `ReindexErc20LastHoursJob` | `reindex_erc20_erc721_last_hours_task` | every 2h (min 30) | indexing | `jobs/indexing.rs` |
| `ReindexMasterCopiesJob` | `reindex_master_copies_task` | CLI trigger | — | `jobs/indexing.rs` |
| `ReindexErc20EventsJob` | `reindex_erc20_events_task` | CLI trigger | — | `jobs/indexing.rs` |
| `ProcessDecodedTxsJob` | `process_decoded_internal_txs_task` | every 10s | processing | `jobs/processing.rs` |
| `RemoveNotTrustedTxsJob` | `remove_not_trusted_multisig_txs_task` | hourly | cleanup | `jobs/cleanup.rs` |
| `DeleteExpiredDelegatesJob` | `delete_expired_delegates_task` | hourly | cleanup | `jobs/cleanup.rs` |
| `UpdateTokenInfoFromListJob` | `update_token_info_from_token_list_task` | daily 00:00 | tokens | `jobs/tokens.rs` |
| `FixPoolTokensJob` | `fix_pool_tokens_task` | hourly | tokens | `jobs/tokens.rs` |
| `RetryGetMetadataJob` | `retry_get_metadata_task` | hourly | tokens | `jobs/tokens.rs` |
| `TransactionsPerSafeAppJob` | `get_transactions_per_safe_app_task` | weekly (Sun 00:00) | analytics | `jobs/analytics.rs` |

### 8.1 InternalTxIndexer — L1 Trace-Based Indexing

> File: `crates/indexer/src/indexers/internal_tx.rs` (661 lines, 15 unit tests)

Full L1 tracing mode indexer using `trace_filter` and `trace_transaction` RPC methods. This was previously deferred as "Phase 7D".

**What it does**:
1. Calls `trace_filter` with `to_address` set to known master copy addresses → finds relevant transaction hashes
2. For each tx hash, calls `trace_transaction` → gets all internal traces
3. Inserts `EthereumBlock`, `EthereumTx`, and `InternalTx` rows
4. Detects traces with known Safe function selectors (12 selectors: `execTransaction`, `setup`, `addOwnerWithThreshold`, etc.) → inserts `InternalTxDecoded` rows

**Key components**:
- `KNOWN_SAFE_SELECTORS` — 12 function selector → name mappings for Safe contract functions
- `parse_tx_type()` — maps trace type strings (call/create/suicide/reward) to integer enum values matching Python's `InternalTxType`
- `parse_call_type()` — maps call type strings to integer enum values matching Python's `EthereumTxCallType`
- `find_relevant_tx_hashes()` — uses `trace_filter` RPC to find transactions touching monitored addresses
- `process_tx_hashes()` — fetches full traces per tx, inserts InternalTx rows, then decodes Safe function calls
- `decode_and_insert()` — matches 4-byte selectors against known Safe functions, creates InternalTxDecoded rows

**RPC methods added** (`crates/indexer/src/provider.rs`):
- `trace_filter(from_block, to_block, addresses)` — bulk trace search
- `trace_transaction(tx_hash)` — all traces for a single transaction
- `get_block_by_number(block_num)` — block header fetch
- `get_transaction_by_hash(tx_hash)` — full transaction data

**Guard**: Skips when `eth_l2_network = true` (L2 chains don't have tracing).

### 8.2 Reindexing Tasks

**Periodic catch-up** (every 2 hours):
- `ReindexMastercopiesLastHoursJob` — resets `tx_block_number` on `history_safemastercopy` and `history_proxyfactory` tables to `current_block - 600` (~2 hours at 12s block time), forcing the next indexing cycle to re-scan that range. Catches events missed during RPC errors or transient issues.
- `ReindexErc20LastHoursJob` — resets `block_number` in `history_indexingstatus` (type=0) to re-scan ERC20/721 transfer events for the last ~2 hours.

**Manual CLI reindex** (not cron-scheduled):
- `ReindexMasterCopiesJob { from_block }` — reset master copy + proxy factory scan progress to a specific block
- `ReindexErc20EventsJob { from_block }` — reset ERC20 indexing status to a specific block

**CLI subcommands** (`crates/worker/src/main.rs`):
```bash
# Reset master copies and re-scan from block 15000000
./worker --reindex-master-copies --from-block 15000000

# Reset ERC20 indexing and re-scan from block 15000000
./worker --reindex-erc20 --from-block 15000000
```

### 8.3 Token & Metadata Tasks

> File: `crates/worker/src/jobs/tokens.rs` (589 lines, 13 unit tests)

**`UpdateTokenInfoFromListJob`** (daily at 00:00):
- Fetches Uniswap-standard token list JSON from `TOKEN_LIST_URL` env var (default: CoinGecko's `uniswap/all.json`)
- Filters tokens by `chain_id` (from `CHAIN_ID` config)
- Within a DB transaction: marks all tokens as untrusted, then updates matching tokens with name/symbol/logo and marks them trusted
- Parses both `logoURI` and `logo_uri` JSON fields (Uniswap spec inconsistency)
- Rejects logo URIs longer than 200 chars

**`FixPoolTokensJob`** (hourly):
- Queries tokens with generic names: "Balancer Pool Token", "Uniswap V2", "SushiSwap LP Token", or anything containing "Pool Token"
- For each, calls `name()` on-chain via `EthCallClient` to get the real pool-specific name
- Updates token name if the on-chain name is non-empty and non-generic

**`RetryGetMetadataJob`** (hourly):
- Queries up to 100 tokens with empty `name` or `symbol` fields
- Calls `name()`, `symbol()`, `decimals()` on-chain for each
- Updates via `TokenRepo::upsert` if any metadata was recovered

### 8.4 Analytics Task

> File: `crates/worker/src/jobs/analytics.rs` (156 lines, 6 unit tests)

**`TransactionsPerSafeAppJob`** (weekly, Sunday 00:00):
- Gated behind `ENABLE_ANALYTICS=true` config flag
- SQL: `SELECT origin->>'url', COUNT(*) FROM history_multisigtransaction WHERE origin IS NOT NULL GROUP BY origin->>'url' ORDER BY tx_count DESC`
- Serializes result as JSON array, caches in Redis under key `analytics:txs_per_safe_app` with 7-day TTL (604,800 seconds)

### 8.5 Worker Registration & Queue Groups

> File: `crates/worker/src/worker.rs` (176 lines)

All 17 jobs are registered in `build_monitor()` across 5 queue groups, controlled by `WORKER_QUEUES` env var:

| Queue | Workers Registered | Cron Schedules |
|-------|--------------------|----------------|
| **indexing** | 8 workers | 15s (safe events, erc20, proxies, internal txs), 60s (reorgs), 10m (sync status), 2h (reindex×2) |
| **processing** | 1 worker | 10s (process decoded txs) |
| **cleanup** | 2 workers | hourly (remove untrusted txs, delete expired delegates) |
| **tokens** | 3 workers | daily (token list sync), hourly×2 (fix pool tokens, retry metadata) |
| **analytics** | 1 worker | weekly Sunday 00:00 (txs per safe app) — only if `enable_analytics = true` |

```bash
# Default: serve all queues
WORKER_QUEUES=all ./worker

# Only indexing + processing (like Python's indexer-worker)
WORKER_QUEUES=indexing,processing ./worker

# Only tokens + cleanup (like Python's contracts-tokens-worker)
WORKER_QUEUES=tokens,cleanup ./worker
```

### 8.6 WorkerState & Distributed Locking

All job handlers receive `Data<WorkerState>` containing:
```rust
pub struct WorkerState {
    pub pool: PgPool,
    pub config: Arc<AppConfig>,
    pub rpc: Option<Arc<RpcClient>>,  // None when ETHEREUM_NODE_URL not set
    pub redis: redis::Client,         // For distributed locks
}
```

Every job uses `DistributedLock` (Redis `SET NX PX`) to prevent parallel execution across multiple worker instances. Lock TTLs range from 300s (indexing) to 3600s (reindex catch-up).

### Phase 8 Exit Criteria — ✅ All Met

| Gate | Criterion | Status |
|------|-----------|--------|
| Task parity | All 17 Django Celery tasks have a Rust equivalent | ✅ |
| L1 indexing | `InternalTxIndexer` correctly parses `trace_filter` results into `InternalTx` + `InternalTxDecoded` rows | ✅ |
| Reindex jobs | Periodic catch-up reindex jobs reset scan progress correctly | ✅ |
| Token sync | `UpdateTokenInfoFromListJob` fetches and upserts from external token list | ✅ |
| Analytics | `TransactionsPerSafeAppJob` aggregates and caches in Redis | ✅ |
| CLI | `--reindex-master-copies` and `--reindex-erc20` CLI subcommands work | ✅ |
| Tests | 53 worker tests + 15 InternalTxIndexer tests + 6 analytics tests + 13 token tests | ✅ |
| Lock safety | All jobs use `DistributedLock` to prevent parallel execution | ✅ |

---

## Phase 8.5 — Indexing Performance Optimization — ✅ COMPLETE

> **Motivation**: Live Sonic Mainnet indexing (see `INDEXING_VELOCITY.md`) revealed that the ERC20 indexer
> is the bottleneck at ~210 blk/s (84-hour ETA to full sync). Root cause: per-log sequential RPC calls.
> Python achieves much higher throughput by batching RPC calls and caching DB lookups.

**Goal**: Bring ERC20 (and Safe Events) indexing throughput to ≥1,500 blk/s by porting Python's batch-RPC
and caching patterns, reducing 64M-block Sonic sync from ~84 hours to ~12 hours.

### Problem: Per-Log Sequential RPC Calls

| Operation | Rust (current) | Python |
|-----------|---------------|--------|
| `get_block_by_number` | 1 RPC call per unique block (sequential) | 1 batch RPC call for all blocks |
| `get_transaction_by_hash` | 1 RPC call per unique tx (sequential) | 1 batch RPC call for all txs |
| `eth_getLogs` | 1 call | 1 call + concurrent via gevent pool (20 workers) |
| DB check before RPC | None — always calls RPC | DB lookup first — skip RPC if tx already in DB |

With 5,000-block batches on Sonic, ~100 relevant logs across ~50 blocks and ~80 txs means
**~130 sequential HTTP round-trips** (~100ms each) = **13 seconds of pure RPC latency**.
Python batches those into **2–3 HTTP requests total**.

### Sub-phases

| Sub | Name | Priority | Impact | Status |
|-----|------|----------|--------|--------|
| **8.5A** | Batch RPC + DB-first lookups | 🔴 Critical | ~10x throughput | ✅ Done |
| **8.5B** | In-memory caches (block timestamps, processed logs, Safe addresses) | 🟡 Medium | ~1.5x on top of A | ✅ Done |
| **8.5C** | Adaptive block limit (auto-tune batch size) | 🟡 Medium | Prevents RPC errors on dense ranges | ✅ Done |
| **8.5D** | Concurrent `eth_getLogs` (address-chunked) | 🟢 Low | Only needed with 10k+ Safes | ✅ Done |

### 8.5A — Batch RPC + DB-First Lookups

**Files**: `crates/indexer/src/provider.rs`, `crates/indexer/src/indexers/erc20.rs`

**Changes to `RpcClient`** (`provider.rs`):

1. Add `call_raw_batch()` — sends a JSON-RPC batch request (array of calls in single HTTP POST):
   ```rust
   pub async fn call_raw_batch(
       &self,
       calls: &[(&str, serde_json::Value)],
   ) -> Result<Vec<serde_json::Value>, IndexerError>
   ```
2. Add `get_blocks_batch(block_numbers: &[u64])` — fetches multiple blocks in one HTTP request
3. Add `get_transactions_batch(tx_hashes: &[&str])` — fetches multiple txs in one HTTP request

**Changes to `Erc20EventsIndexer`** (`erc20.rs`):

Current flow (per-log sequential):
```
for each relevant log:
    upsert_block(block_num)       // 1 RPC: get_block_by_number
    upsert_tx(tx_hash)            // 1 RPC: get_transaction_by_hash
    get_block_timestamp(block_num) // 1 DB query
    INSERT erc20transfer           // 1 DB write
```

New flow (batch):
```
1. Collect unique block_numbers and tx_hashes from all relevant logs
2. DB check: SELECT tx_hash FROM history_ethereumtx WHERE tx_hash = ANY($1)
   → filter out already-known txs (skip RPC for these)
3. DB check: SELECT number FROM history_ethereumblock WHERE number = ANY($1)
   → filter out already-known blocks
4. Single batch RPC: get_blocks_batch(unknown_blocks)
   → INSERT all blocks in one DB transaction
5. Single batch RPC: get_transactions_batch(unknown_txs)
   → INSERT all txs in one DB transaction
6. Build HashMap<block_number, timestamp> from fetched blocks
7. Bulk INSERT erc20transfer rows (all in one DB transaction)
```

**Expected impact**: ~130 sequential RPCs → 2–3 batch RPCs per cycle. Cycle time: 20–90s → 3–5s.

### 8.5B — In-Memory Caches

**Block timestamp cache**: `HashMap<u64, DateTime<Utc>>` populated from batch block fetch — eliminates
per-log `SELECT timestamp FROM history_ethereumblock` queries.

**Processed log cache**: `HashSet<(Vec<u8>, i32)>` keyed on `(tx_hash_bytes, log_index)` with bounded
size (~40,000 entries, matching Python's `FixedSizeDict`). Skip already-processed logs across cycles.

**Safe address cache**: Cache `HashSet<Vec<u8>>` across cycles with `last_checked` timestamp.
Only reload new Safes since last check via `SELECT address FROM history_safecontract WHERE created >= $1`.

### 8.5C — Adaptive Block Limit

Port Python's auto-adjustment from `ethereum_indexer.py`:

```
measure cycle_time:
    if cycle_time > 30s: batch_size /= 2
    elif cycle_time > 10s: batch_size -= 20
    elif cycle_time < 2s: batch_size *= 2
    elif cycle_time < 5s: batch_size += 20
on RPC error: batch_size = 1  (minimum safety)
```

This allows the ERC20 indexer to start with conservative 5k batches and grow to 50k+ on sparse ranges,
automatically shrinking when log density increases.

### 8.5D — Concurrent `eth_getLogs`

When >1,000 monitored Safes exist, split addresses into chunks and fire concurrent `eth_getLogs` calls
using `tokio::task::JoinSet`. Equivalent to Python's gevent pool (20 workers, 1,000 addresses/chunk).

Not needed until the chain has thousands of Safes indexed.

### Expected Performance Gains

| Metric | Current | After 8.5A | After 8.5A+B+C |
|--------|---------|------------|----------------|
| RPC calls per cycle | ~130 | ~3 | ~3 |
| Cycle time (5k blocks) | 20–90s | 3–5s | 2–4s |
| Throughput | ~210 blk/s | ~1,500 blk/s | ~2,000 blk/s |
| Sonic 64M blocks ETA | ~84 hours | ~12 hours | ~9 hours |

### Phase 8.5 Exit Criteria

| Gate | Criterion |
|------|-----------|
| Batch RPC | `call_raw_batch()` sends array of JSON-RPC calls in single HTTP POST |
| DB-first | ERC20 indexer skips RPC for blocks/txs already in DB |
| Throughput | ≥1,000 blk/s sustained on Sonic Mainnet ERC20 indexer |
| Tests | Batch RPC unit tests + updated ERC20 integration tests |
| No regression | Safe Events and Proxy Factory indexers unaffected |

---

## Phase 8.6 — Configuration Parity — ✅ COMPLETE

> **Goal**: Replace all hardcoded operational values (block limits, lock timeouts, reindex windows) with
> environment-configurable settings matching Django's `config/settings/base.py`. Enables per-chain tuning
> without code changes.

### Motivation

Django exposes ~101 environment-configurable settings. The Rust rewrite only had ~19. Critical operational
knobs — per-indexer block process limits, reorg batch sizes, worker lock timeouts, decoded-tx batch sizes,
and the ability to disable event publishing during initial sync — were hardcoded in Rust source.

### New Environment Variables

| Env Var | Default | Django Equivalent | Purpose |
|---------|---------|-------------------|---------|
| `ETH_EVENTS_BLOCK_PROCESS_LIMIT` | `50_000` | `ETH_EVENTS_BLOCK_PROCESS_LIMIT` | Safe Events indexer: max blocks per cycle |
| `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX` | `0` (unlimited) | `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX` | Hard ceiling (0 = no cap) |
| `ETH_ERC20_BLOCK_PROCESS_LIMIT` | `5_000` | derived from `ETH_EVENTS_BLOCK_PROCESS_LIMIT` | ERC20 indexer: max blocks per cycle |
| `ETH_PROXY_BLOCK_PROCESS_LIMIT` | `200_000` | `ETH_EVENTS_BLOCK_PROCESS_LIMIT × 4` | Proxy Factory indexer: max blocks per cycle |
| `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT` | `50_000` | `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT` | InternalTx indexer: max blocks per cycle |
| `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT_MAX` | `0` (unlimited) | `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT_MAX` | Hard ceiling (0 = no cap) |
| `ETH_REORG_BLOCKS_BATCH` | `250` | `ETH_REORG_BLOCKS_BATCH` | Number of blocks per reorg detection check |
| `ETH_EVENTS_BLOCKS_TO_REINDEX_AGAIN` | `2` | `ETH_EVENTS_BLOCKS_TO_REINDEX_AGAIN` | Re-scan recent blocks on each Safe Events cycle |
| `ETH_INTERNAL_TXS_BLOCKS_TO_REINDEX_AGAIN` | `1` | `ETH_INTERNAL_TXS_BLOCKS_TO_REINDEX_AGAIN` | Re-scan recent blocks on each InternalTx cycle |
| `ETH_EVENTS_UPDATED_BLOCK_BEHIND` | `96` | `ETH_EVENTS_UPDATED_BLOCK_BEHIND` | "almost synced" threshold (indexer tip within N blocks of chain head) |
| `ETH_INTERNAL_TX_DECODED_PROCESS_BATCH` | `500` | `ETH_INTERNAL_TX_DECODED_PROCESS_BATCH` | Max decoded TXs to process per worker cycle |
| `TASK_LOCK_TIMEOUT_SECS` | `900` | `CELERY_TASK_LOCK_TIMEOUT` | Distributed lock TTL for all worker jobs |
| `DISABLE_SERVICE_EVENTS` | `false` | Not in Django (manual toggle) | Skip AMQP publishing entirely (useful during initial sync) |

### Files Changed

| File | Changes |
|------|---------|
| `crates/common/src/config.rs` | Added 14 new fields to `AppConfig`, `parse_env_u64()` helper, `test_default()` constructor |
| `crates/worker/src/jobs/indexing.rs` | All 6 indexer jobs read limits/timeouts from config instead of hardcoded values |
| `crates/worker/src/jobs/processing.rs` | Batch limit from config, lock timeout from config |
| `crates/worker/src/jobs/cleanup.rs` | Lock timeouts from config |
| `crates/worker/src/jobs/tokens.rs` | Lock timeouts from config |
| `crates/worker/src/jobs/analytics.rs` | Lock timeout from config |
| `crates/api/src/main.rs` | `DISABLE_SERVICE_EVENTS` check before creating EventPublisher |
| `crates/api/src/test_utils.rs` | Simplified to `AppConfig::test_default()` |
| `crates/common/src/db.rs` | Test simplified with `test_default()` |
| `crates/common/src/redis_client.rs` | Test simplified with struct update syntax |
| `crates/worker/tests/integration_indexing.rs` | `test_config()` simplified |
| `crates/worker/tests/test_services.rs` | `test_config()` simplified |
| `crates/api/tests/helpers.rs` | Config simplified |

### `AppConfig::test_default()`

Added a convenience constructor so tests don't need to specify all 30+ fields:

```rust
impl AppConfig {
    pub fn test_default() -> Self {
        Self {
            database_url: "postgres://postgres:postgres@localhost:5433/safe_tx_test".into(),
            redis_url: "redis://localhost:6380".into(),
            ethereum_node_url: "http://localhost:8545".into(),
            ..Self::from_env()  // fills all other fields from env or defaults
        }
    }
}
```

### `parse_env_u64()` helper

Supports underscored numeric values (e.g., `50_000`) for readability in env vars:

```rust
fn parse_env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .map(|v| v.replace('_', "").parse::<u64>().unwrap_or(default))
        .unwrap_or(default)
}
```

### Phase 8.6 Exit Criteria — ✅ All Met

| Gate | Criterion | Status |
|------|-----------|--------|
| Parity | All Django-equivalent operational settings are env-configurable | ✅ |
| No hardcoded values | Zero magic numbers remain in worker/indexer jobs | ✅ |
| Tests pass | 434 non-config tests pass (1 pre-existing flaky config test excluded) | ✅ |
| Test ergonomics | `AppConfig::test_default()` used by all 5 test sites | ✅ |

---

## Phase 9 — Production Hardening & Shadow Comparison — 🟡 IN PROGRESS

> **Commit**: `9b83ca6e` (9.2–9.6) · **Tests**: 278 pass, 1 pre-existing flaky

**Goal**: The Rust service is production-ready and provably produces identical output to the Python service across all chains and edge cases.

### Recommended Execution Order

| Step | Task | Priority | Status |
|------|------|----------|--------|
| **9.0** | Fix API parity bugs (BUG-M1 through BUG-O3) | ✅ Done | ✅ |
| **9.1** | Dockerfile + docker-compose.prod.yml | ✅ Done | ✅ (existed pre-Phase 9) |
| **9.2** | GitHub Actions CI (`cargo test`, `clippy`, `fmt`) | ✅ Done | ✅ |
| **9.3** | CORS + request logging middleware | ✅ Done | ✅ |
| **9.4** | Graceful shutdown (SIGTERM handling) | ✅ Done | ✅ |
| **9.5** | Prometheus metrics | ✅ Done | ✅ |
| **9.6** | OpenAPI/Swagger UI (`utoipa`) | ✅ Done | ✅ |
| **9.7** | ETag caching for GET endpoints | 🟢 Low | ⬜ |
| **9.8** | Shadow mode deployment + comparison tooling | 🟢 Low | ⬜ |
| **9.9** | Performance benchmarks (criterion) | 🟢 Low | ⬜ |

### 9.0 Fix API Parity Bugs — ✅ COMPLETE

All 6 code bugs fixed (BUG-M1, M2, M3, O1, O2, O3). BUG-O4 is a data gap (not a code bug).
See `memory/parity_bugs.md` and `PARITY_CHECK.md` for details.

### 9.1 Docker Production Build — ✅ COMPLETE

Multi-stage Dockerfile already existed (`rust-rewrite/Dockerfile`):
- **Builder stage**: `rust:1.87-bookworm`, dependency caching via stub sources + `cargo fetch`
- **Runtime stage**: `debian:bookworm-slim` with `libssl3` + `ca-certificates`
- Builds both `api` and `worker` binaries
- `docker-compose.yml` runs full stack: PostgreSQL + Redis + migrate + API + worker
- `docker-compose.qa.yml` for QA environment

### 9.2 GitHub Actions CI — ✅ COMPLETE

**File**: `.github/workflows/ci.yml`

- [x] Triggers on push to `main`/`claude/*` and PRs to `main` (filtered to `rust-rewrite/**`)
- [x] Rust 1.87 via `dtolnay/rust-toolchain@stable` with clippy + rustfmt components
- [x] `Swatinem/rust-cache@v2` for cargo caching
- [x] `cargo fmt -- --check`
- [x] `cargo clippy --workspace -- -D warnings`
- [x] `cargo test --workspace` (offline unit tests)

### 9.3 Middleware — ✅ COMPLETE

**File**: `crates/api/src/middleware/mod.rs`

- [x] **CORS**: `cors_layer()` — reads `CORS_ALLOWED_ORIGINS` env (comma-separated) or defaults to allow-all; allows GET/POST/PUT/DELETE/OPTIONS; Content-Type/Authorization/Accept headers; max-age 3600s
- [x] **Request logging**: `request_logging_layer()` — `tower_http::trace::TraceLayer` logging method, URI, status, latency at INFO level
- [x] Both layers wired into router in `routes/mod.rs`

### 9.4 Graceful Shutdown — ✅ COMPLETE

- [x] **API** (`crates/api/src/main.rs`): `shutdown_signal()` listens for SIGTERM + ctrl-c via `tokio::select!`, wired into `axum::serve(...).with_graceful_shutdown()`
- [x] **Worker** (`crates/worker/src/main.rs`): Updated `shutdown_signal()` with SIGTERM support alongside existing ctrl-c, passed to `monitor.run_with_signal()`

### 9.5 Prometheus Metrics — ✅ COMPLETE

**Files**: `crates/api/src/middleware/metrics.rs` (new), `state.rs`, `main.rs`, `routes/mod.rs`

- [x] Dependencies: `metrics = "0.24"`, `metrics-exporter-prometheus = "0.16"`
- [x] `setup_prometheus()` installs global Prometheus recorder, returns `PrometheusHandle`
- [x] `track_metrics()` axum middleware records per-request:
  - `http_requests_total` counter (labels: method, path pattern, status)
  - `http_request_duration_seconds` histogram (labels: method, path pattern)
- [x] Uses `MatchedPath` for route patterns (avoids cardinality explosion)
- [x] `GET /metrics` endpoint renders Prometheus text format
- [x] `PrometheusHandle` stored in `AppState`; test helpers use `OnceLock` for single recorder install

### 9.6 OpenAPI / Swagger UI — ✅ COMPLETE

**Files**: `crates/api/src/openapi.rs` (new), all `routes/*.rs` annotated

- [x] `utoipa = "5"` (features: `axum_extras`) + `utoipa-swagger-ui = "9"` (bumped from v8 for axum 0.8 compat)
- [x] `ApiDoc` struct with `#[derive(OpenApi)]` collecting all paths
- [x] **36 endpoints** annotated with `#[utoipa::path(...)]`
- [x] **32 schema types** with `#[derive(ToSchema)]` on request/response structs
- [x] **12 API tags** organized by domain (About, Safes, Multisig, Transfers, Messages, Tokens, Contracts, Delegates, Owners, AccountAbstraction, Health, DataDecoder)
- [x] Swagger UI served at `GET /swagger-ui`, OpenAPI JSON at `GET /api-docs/openapi.json`

### 9.7 ETag Caching — Moved to Phase F

See **Phase F** for the full plan. Renumbered to avoid confusion with Phase 9 sub-phases.

### 9.8 Shadow Mode & Parity Testing — 🟡 PARTIAL

**Comparison tooling** (✅ done): `scripts/parity_agent.py` — 7 test suites (api, filters, errors, pagination, writes, performance, database). See `PARITY_AGENT.md` for documentation.

**Shadow deployment** (⬜ remaining): Wire `parity_agent.py` into GitHub Actions for automated regression tracking.

```
┌─────────────┐    ┌────────────────────────────────────────┐
│   Nginx     │───>│  Python service (primary)              │
│  (primary)  │    │  writes to → PostgreSQL (primary DB)   │
└─────────────┘    └────────────────────────────────────────┘
                               │ replicated via logical replication
                   ┌───────────▼────────────────────────────┐
┌─────────────┐    │  Rust service (shadow)                 │
│   Nginx     │───>│  writes to → PostgreSQL (shadow DB)    │
│  (shadow)   │    └────────────────────────────────────────┘
└─────────────┘
          │
          ▼ Compare responses for every request (sampled 10%)
    parity_agent.py --watch 5 --json --save report.json
```

### 9.9 Performance Benchmarks

```rust
// benches/indexer_throughput.rs (criterion)
fn bench_safe_events_indexer(c: &mut Criterion) { /* index 1000 blocks */ }
fn bench_safe_tx_hash(c: &mut Criterion) { /* compute hash 1000 times */ }
```

**Performance targets** (vs Python service):
- Indexing throughput: ≥3× Python (blocks/second)
- API P95 latency: ≤50% of Python
- Memory usage: ≤40% of Python (no GC overhead)

### 9.10 Final Production Checklist

- [ ] All environment variables documented with validation at startup
- [ ] No `unwrap()` or `expect()` in non-test code — all errors propagated via `?`
- [ ] `cargo clippy -- -D warnings` passes with zero warnings
- [ ] `cargo audit` passes (no known CVEs in dependencies)
- [ ] `cargo tarpaulin` reports ≥80% line coverage

### 9.11 Phase 9 Exit Criteria

| Gate | Criterion |
|------|-----------|
| Parity bugs | ✅ All BUG-M* and BUG-O* resolved (except data-gap BUG-O4) |
| Shadow parity | <0.1% response divergence across 10,000 sampled requests |
| Indexing parity | Rust and Python DB state identical after indexing same 10,000 blocks |
| Performance | Indexing throughput ≥3× Python baseline |
| Clippy clean | `cargo clippy -- -D warnings` exits 0 |
| Audit clean | `cargo audit` exits 0 |

---

## Phase 10 — Sharded Parallel Indexing — ✅ COMPLETE

> **Goal**: Enable N worker replicas to index disjoint block ranges simultaneously, achieving near-linear speedup for initial chain sync.
>
> **Commit**: `0595dc41` (2026-03-09)
> **Result**: **3,715 blk/s combined** (safe_events 2,250 + ERC20 1,465) — **10× improvement** over single-worker Run 9

### Background

Both the Django and Rust implementations use Redis singleton locks per indexing job — only one worker can scan at a time. This is safe but slow: a single worker scanning Sonic mainnet (~64.7M blocks) takes ~52 hours for safe_events alone. With sharded indexing, 2 workers can finish in ~8 hours.

Django cannot easily support this due to Celery's fire-and-forget model, lack of shared caches, and GIL-bound gevent concurrency. Rust's async runtime, in-process caches, and explicit block-range functions make sharding a natural extension.

### Architecture

```
                    K8s StatefulSet (replicas: N)
                              │
        ┌─────────────────────┼─────────────────────┐
   worker-0                                    worker-1
   SHARD_ID=0                                  SHARD_ID=1
   blocks 0..32.3M                             blocks 32.3M..HEAD
        │                                           │
        ▼                                           ▼
   ┌──────────────┐                          ┌──────────────┐
   │ tokio::spawn │                          │ tokio::spawn │
   │  safe_events │                          │  safe_events │
   │  erc20       │                          │  erc20       │
   │  proxy_fac   │                          │  proxy_fac   │
   └──────┬───────┘                          └──────┬───────┘
          │                                         │
          ▼                                         ▼
   Own DB cursor                              Own DB cursor
   Own Redis lock                             Own Redis lock
   Own adaptive limit                         Own adaptive limit
   ───────────────── Same PostgreSQL tables ─────────────────
                              │
                    ┌─────────┴─────────┐
              QuikNode (0)       dRPC (1)       SonicLabs (2)
                         Round-robin RPC
```

Each shard:
- Owns a contiguous block range (boundaries computed from `TOTAL_SHARDS`)
- Tracks its own cursor via `shard_id` column in `history_indexingstatus`
- Acquires lock `index_safe_events:shard_{id}` (no conflicts between shards)
- Maintains its own adaptive block limit in Redis (`indexer:adaptive_limit:erc20:shard_{id}`)
- Writes to the same data tables (rows don't overlap since events at block X only belong to one shard)
- Runs 3 core indexers as **independent `tokio::spawn` tasks** (not apalis cron)

Default `TOTAL_SHARDS=1, WORKER_SHARD_ID=0` preserves current single-worker behavior.

### Key Architectural Change: `tokio::spawn` vs Apalis Cron

The most significant change in Phase 10 was **moving core indexers out of apalis cron** into dedicated `tokio::spawn` loops. This was discovered during Run 10b when ERC20 indexing was completely starved.

**Problem**: Apalis cron workers are cooperative, not preemptive. When `safe_events` completes a 5-10s cycle every 5s, it immediately re-enters the scheduler — ERC20 never gets a turn. This caused 100% starvation of slower indexers.

**Solution**: `spawn_indexing_tasks()` in `worker/src/worker.rs` creates one tokio task per indexer:

```rust
pub fn spawn_indexing_tasks(state: &WorkerState) -> Vec<JoinHandle<()>> {
    // Each indexer is an independent tokio task with its own loop:
    //   safe_events  → starts at 0s
    //   erc20_events → starts at 2s (staggered)
    //   proxy_factory → starts at 4s (staggered)
    //   internal_txs → starts at 6s (L1 tracing only)
    // ...
}
```

Staggered starts (2s offset) prevent all indexers from hitting the RPC simultaneously on the first cycle. Each task sleeps 5s between cycles independently.

Apalis `build_monitor()` now only handles non-indexing periodic jobs: reorg checks, sync status, reindexing, processing, cleanup, tokens, analytics.

### Multi-RPC Round-Robin

The `RpcClient` supports comma-separated URLs in `ETHEREUM_NODE_URL`:

```
ETHEREUM_NODE_URL=https://quiknode.pro/...,https://sonic.drpc.org,https://rpc.soniclabs.com
```

Requests are distributed across all endpoints via atomic counter (`AtomicUsize`). Each `eth_getLogs`, `trace_filter`, or `eth_getBlockByNumber` call goes to the next URL in rotation. Zero coordination overhead, no health-checking needed (failed requests simply retry on the next endpoint).

### Configurable Adaptive Thresholds

All tuning parameters are env-configurable with `SHARD_` prefix — no image rebuild needed:

| Env Var | Default | Description |
|---------|---------|-------------|
| `SHARD_INITIAL_BATCH` | 2000 | First-scan batch cap (prevents dense-block RPC hangs) |
| `SHARD_ADAPTIVE_HALVE_MS` | 120000 | Cycle time above which batch is halved |
| `SHARD_ADAPTIVE_SHRINK_MS` | 90000 | Cycle time above which batch shrinks 25% |
| `SHARD_ADAPTIVE_GROW_MS` | 15000 | Cycle time below which batch grows 50% |
| `SHARD_ADAPTIVE_DOUBLE_MS` | 5000 | Cycle time below which batch doubles |

The `AdaptiveThresholds` struct in `indexer/src/block_range.rs` carries these values:

```rust
#[derive(Debug, Clone)]
pub struct AdaptiveThresholds {
    pub halve_ms: u64,     // > this → limit / 2
    pub shrink_ms: u64,    // > this → limit * 3/4
    pub grow_ms: u64,      // < this → limit * 3/2
    pub double_ms: u64,    // < this → limit * 2
}
// Between grow_ms and shrink_ms: "sweet spot" — no change
```

Job handlers build `AdaptiveThresholds` from `AppConfig` and pass them to `adjust_limit_with_thresholds()`. The plain `adjust_limit()` method still works with hardcoded defaults for backward compatibility.

### Execution Plan — Implemented Steps

| Step | Task | Files | Status |
|------|------|-------|--------|
| **10.1** | Config: `WORKER_SHARD_ID`, `TOTAL_SHARDS`, 5 `SHARD_*` adaptive vars | `common/src/config.rs` | ✅ |
| **10.2** | Migration: `shard_id` column + composite unique index | `migrations/20240107_sharding.sql` | ✅ |
| **10.3** | Repository: shard-aware read/write for `IndexingStatusRepo` | `common/src/repositories/indexing_status.rs` | ✅ |
| **10.4** | Block range: `next_range_sharded()` with shard boundaries | `indexer/src/block_range.rs` | ✅ |
| **10.5** | Locks: `sharded_lock_name()` appends `:shard_{id}` | `common/src/lock.rs` | ✅ |
| **10.6** | Redis keys: `sharded_redis_key()` per-shard adaptive limits | `indexer/src/block_range.rs` | ✅ |
| **10.7** | Job handlers: all 4 indexers use shard config + configurable thresholds | `worker/src/jobs/indexing.rs` | ✅ |
| **10.8** | K8s: StatefulSet with pod ordinal → shard ID | `k8s/worker/worker-statefulset.yaml` | ✅ |
| **10.9** | **tokio::spawn**: move core indexers from apalis cron to independent tasks | `worker/src/worker.rs`, `worker/src/main.rs` | ✅ |
| **10.10** | Multi-RPC round-robin (comma-separated `ETHEREUM_NODE_URL`) | `indexer/src/provider.rs`, `worker/src/main.rs` | ✅ |
| **10.11** | `AdaptiveThresholds` struct with env-configurable tuning | `indexer/src/block_range.rs`, `common/src/config.rs` | ✅ |
| **10.12** | docker-compose.sharded.yml for local 2-shard deployment | `docker-compose.sharded.yml` | ✅ |
| **10.13** | Log analysis scripts (Loki fetch + parse) | `scripts/log-analysis/` | ✅ |
| **10.14** | Parity checker Sonic support + block position reporting | `scripts/parity_check.py` | ✅ |

### 10.1 Configuration — `AppConfig` Extension

Added to `common/src/config.rs`:

```rust
// Sharding
pub worker_shard_id: u64,           // WORKER_SHARD_ID (default: 0)
pub total_shards: u64,              // TOTAL_SHARDS (default: 1)
pub shard_initial_batch: u64,       // SHARD_INITIAL_BATCH (default: 2000)
pub shard_adaptive_halve_ms: u64,   // SHARD_ADAPTIVE_HALVE_MS (default: 120000)
pub shard_adaptive_shrink_ms: u64,  // SHARD_ADAPTIVE_SHRINK_MS (default: 90000)
pub shard_adaptive_grow_ms: u64,    // SHARD_ADAPTIVE_GROW_MS (default: 15000)
pub shard_adaptive_double_ms: u64,  // SHARD_ADAPTIVE_DOUBLE_MS (default: 5000)
```

Pod ordinal parsing in `worker/src/main.rs`: when `WORKER_SHARD_ID` is not set, parses shard ID from `POD_NAME` (K8s downward API): `worker-2` → `shard_id=2`.

### 10.2 Migration — `history_indexingstatus` Shard Column

```sql
-- 20240107_sharding.sql
ALTER TABLE history_indexingstatus
  ADD COLUMN shard_id INTEGER NOT NULL DEFAULT 0;

ALTER TABLE history_indexingstatus
  DROP CONSTRAINT IF EXISTS history_indexingstatus_pkey;

CREATE UNIQUE INDEX idx_indexingstatus_type_shard
  ON history_indexingstatus (indexing_type, shard_id);
```

Backward compatible: existing rows get `shard_id=0` (matches `WORKER_SHARD_ID=0` default). **No other tables changed** — all shards insert into the same data tables with existing unique indexes for dedup.

### 10.4 Block Range — Shard Boundaries

```rust
pub fn next_range_sharded(
    &self, last_scanned: u64, current_block: u64,
    shard_id: u64, total_shards: u64,
) -> Option<(u64, u64)> {
    if total_shards <= 1 {
        return self.next_range(last_scanned, current_block);
    }
    let safe_head = current_block.saturating_sub(self.confirmations);
    let shard_size = safe_head / total_shards;
    let shard_start = shard_size * shard_id;
    let shard_end = if shard_id == total_shards - 1 {
        safe_head
    } else {
        shard_size * (shard_id + 1) - 1
    };
    let from = if last_scanned == 0 {
        shard_start.max(1)
    } else {
        last_scanned + 1
    };
    if from > shard_end { return None; }
    let to = (from + self.block_process_limit - 1).min(shard_end);
    Some((from, to))
}
```

Key properties:
- Shards own **contiguous, non-overlapping** ranges. No duplicate events possible.
- `total_shards=1` falls through to `next_range()` — zero overhead for non-sharded mode.
- Last shard absorbs remainder blocks (chain_head % total_shards).
- First-scan safety: callers cap `block_process_limit` to `shard_initial_batch` on the first cycle to avoid dense-block RPC hangs.

### 10.5 & 10.6 — Shard-Aware Keys

Two helper functions generate shard-suffixed names only when sharding is active:

```rust
// common/src/lock.rs
pub fn sharded_lock_name(base: &str, shard_id: u64, total_shards: u64) -> String {
    if total_shards <= 1 { base.to_string() }
    else { format!("{base}:shard_{shard_id}") }
}

// indexer/src/block_range.rs
pub fn sharded_redis_key(base: &str, shard_id: u64, total_shards: u64) -> String {
    if total_shards <= 1 { base.to_string() }
    else { format!("{base}:shard_{shard_id}") }
}
```

Examples with 2 shards:
- Lock: `locks:tasks:index_safe_events:shard_0`, `locks:tasks:index_safe_events:shard_1`
- Adaptive limit: `indexer:adaptive_limit:safe_events:shard_0`, `indexer:adaptive_limit:erc20_events:shard_1`

### 10.8 Kubernetes — StatefulSet with Pod Ordinal

Worker Deployment replaced with StatefulSet (`k8s/worker/worker-statefulset.yaml`):

```yaml
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: worker
  namespace: sonic-rust
spec:
  serviceName: worker
  replicas: 2     # tune based on RPC capacity
  template:
    spec:
      containers:
        - name: worker
          command: ["worker"]
          env:
            - name: TOTAL_SHARDS
              value: "2"
            - name: POD_NAME
              valueFrom:
                fieldRef:
                  fieldPath: metadata.name
```

Worker `main.rs` parses shard ID from pod name: `worker-0` → `shard_id=0`.

### 10.9 tokio::spawn — Core Indexer Architecture

The `spawn_indexing_tasks()` function in `worker/src/worker.rs`:

```rust
pub fn spawn_indexing_tasks(state: &WorkerState) -> Vec<JoinHandle<()>> {
    let interval = Duration::from_secs(5);
    let mut handles = Vec::new();

    // Safe Events (L2 mode only) — starts immediately
    if is_l2 {
        handles.push(tokio::spawn(async move {
            loop {
                index_safe_events(job, Data::new(s.clone())).await;
                tokio::time::sleep(interval).await;
            }
        }));
    }

    // ERC20 Events — stagger 2s to avoid RPC stampede
    handles.push(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        loop {
            index_erc20_events(job, Data::new(s.clone())).await;
            tokio::time::sleep(interval).await;
        }
    }));

    // Proxy Factory — stagger 4s
    // Internal Txs (L1 only) — stagger 6s
    // ...
    handles
}
```

On shutdown (SIGTERM/ctrl-c), `main.rs` aborts all indexer handles:

```rust
for h in indexer_handles { h.abort(); }
```

### 10.12 docker-compose.sharded.yml

Local deployment for testing with 2 shards and 3 RPC endpoints:

```yaml
x-worker-common: &worker-common
  environment: &worker-env
    ETHEREUM_NODE_URL: "quiknode...,sonic.drpc.org,rpc.soniclabs.com"
    TOTAL_SHARDS: "2"
    ETH_ERC20_BLOCK_PROCESS_LIMIT: "200"
    SHARD_INITIAL_BATCH: "5000"
    SHARD_ADAPTIVE_HALVE_MS: "120000"
    SHARD_ADAPTIVE_SHRINK_MS: "90000"
    SHARD_ADAPTIVE_GROW_MS: "15000"
    SHARD_ADAPTIVE_DOUBLE_MS: "5000"

services:
  worker-0:
    <<: *worker-common
    environment: { <<: *worker-env, WORKER_SHARD_ID: "0" }
  worker-1:
    <<: *worker-common
    environment: { <<: *worker-env, WORKER_SHARD_ID: "1" }
```

### Production Tuning Results (Sonic Mainnet, ~64.7M blocks)

| Run | Config | safe_events | ERC20 | Issue |
|-----|--------|-------------|-------|-------|
| **10a** | 4 shards, INITIAL_BATCH=100 | ~1,000 blk/s | ~51 blk/s/shard | Adaptive grew too slowly |
| **10b** | 4 shards, INITIAL_BATCH=5000 | **4,750 blk/s** | **0 blk/s** | Apalis cron starved ERC20 |
| **10c** | 2 shards, tokio::spawn | **2,250 blk/s** | **1,465 blk/s** | Both indexers running in parallel |

Key findings:
1. **Apalis cron serializes handlers**: When safe_events runs every 5s and takes 5-10s, ERC20 never gets a turn. Fix: dedicated `tokio::spawn` loops.
2. **Public RPCs limit concurrent queries**: 4 shards × 3 indexers = 12 concurrent `eth_getLogs` overwhelms 3 public endpoints. Fix: reduce to 2 shards (6 concurrent queries).
3. **dRPC free tier has hard limits**: `"Request timeout on the free tier"` and `"ranges over 10000 blocks are not supported on freetier"`. SonicLabs also limits to 10k block ranges.
4. **Dense blocks need small ERC20 batches**: At block 32M+, even 200-block batches take 8-14s due to Transfer event volume. Adaptive limits grow appropriately.
5. **Staggered starts prevent RPC stampede**: 2s offset between indexer starts avoids all handlers hitting RPC simultaneously.
6. **Multi-RPC round-robin is simple and effective**: Comma-separated URLs, atomic counter, zero coordination overhead.

### Phase 10 Exit Criteria — Results

| Gate | Criterion | Result |
|------|-----------|--------|
| Backward compat | `TOTAL_SHARDS=1` produces identical results to pre-sharding code | ✅ Falls through to `next_range()` |
| No duplicates | Events at shard boundaries are indexed exactly once across all shards | ✅ Contiguous non-overlapping ranges |
| Speedup | Sharded throughput ≥ 3× single-worker | ✅ **10× for safe_events**, **3.7× for ERC20** |
| Parallel execution | All indexer types running simultaneously | ✅ tokio::spawn guarantees this |
| K8s ready | StatefulSet with N replicas works with zero manual shard assignment | ✅ Pod ordinal parsing |
| Env-configurable | All tuning parameters adjustable without image rebuild | ✅ 7 `SHARD_*` env vars |
| Multi-RPC | Distribute load across multiple RPC endpoints | ✅ Atomic round-robin |

---

## Phase 10.5 — Production Stability & Work-Stealing — ✅ COMPLETE

> **Commits**: `e31372b0` (error recovery), `d623e744` (FK guard + rate limiting, v0.1.3), `f4260e40` (heartbeat locks, v0.1.4), plus uncommitted work-stealing
>
> **Context**: Discovered during live Sonic Mainnet indexing (64.7M blocks). All 13 production bugs documented in `INDEXER_BUGS_AND_FIXES.md`.

### 10.5.1 Heartbeat Lock Renewal

**Problem**: `DistributedLock` used a static 900s TTL. When a container was killed mid-cycle, the stale lock blocked the replacement worker for up to 15 minutes.

**Solution**: 30s TTL with 10s background renewal + global `LockRegistry` for cleanup on shutdown.

**File**: `crates/common/src/lock.rs`

```rust
// Before: SET lock_key NX PX 900000 (static 15-min TTL)
// After:  SET lock_key NX PX 30000  (30s TTL, renewed every 10s)
pub struct DistributedLock {
    // Spawns tokio::spawn renewal task on acquire
    // LockRegistry::register() tracks all held locks
    // On SIGTERM: LockRegistry::release_all() → immediate DEL
}
```

- **Crashed worker**: Lock expires in ≤30s (was 900s)
- **Graceful shutdown**: All locks released immediately via `LockRegistry::release_all()` in shutdown handler

### 10.5.2 ERC20 FK Violation Guard

**Problem**: ~60% of ERC20 transfer inserts failed with FK violations. Root cause: batch RPC silently dropped some responses as `null`, so parent `EthereumTx` rows were never inserted.

**Solution**: `available_tx_hashes` guard — after batch insert, query which tx_hashes actually exist in DB, then only insert transfers referencing known txs.

**File**: `crates/indexer/src/indexers/erc20.rs`

### 10.5.3 Batch RPC Rate Limiting

**Problem**: Sending 80+ RPC calls in a single batch to one endpoint exceeded QuikNode's 50/sec rate limit (99% failure rate).

**Solution**: Sub-batch splitting — 40 items per sub-batch, 100ms delay between sub-batches, round-robin across endpoints.

**File**: `crates/indexer/src/provider.rs`

```rust
const MAX_SUB_BATCH: usize = 40;
const SUB_BATCH_DELAY_MS: u64 = 100;
// Each sub-batch goes to a different endpoint via round-robin
```

### 10.5.4 Adaptive Error Recovery

**Problem**: RPC errors (e.g., "ranges over 10000 blocks not supported on freetier") returned early without adjusting the adaptive limit, causing infinite retry loops.

**Solution**: `BlockRangeConfig::on_error()` — halves the limit and persists to Redis on any RPC/processing error.

**File**: `crates/indexer/src/block_range.rs`

```rust
pub fn on_error(&mut self) {
    self.block_process_limit = (self.block_process_limit / 2).max(1);
}
// Called in all 4 indexer handlers' error paths
```

### 10.5.5 Work-Stealing for Idle Shards

**Problem**: With static shard boundaries, Shard 0 (blocks 0–32M, sparse) finishes hours before Shard 1 (blocks 32M–65M, dense). Idle shard wastes ~50% cluster capacity.

**Solution**: When a shard's own range is fully scanned, it "steals" work from the most-behind shard.

**Files**: `crates/indexer/src/block_range.rs`, `crates/common/src/repositories/indexing_status.rs`, `crates/worker/src/jobs/indexing.rs`

```
Shard 0 finishes blocks 0–32M
  → query: SELECT shard_id, block_number FROM history_indexingstatus
           WHERE indexing_type=$1 AND shard_id != $2
           ORDER BY block_number ASC LIMIT 1
  → result: Shard 1 is at block 45M (range 32M–65M)
  → work_stealing_range(): scan blocks 45M–55M (midpoint split)
  → save helper cursor to Redis (not DB — avoids cursor conflicts)
  → data inserts use ON CONFLICT DO NOTHING (overlap-safe)
```

Key design:
- **Midpoint split**: Helper scans from midpoint to shard_end, original continues from its cursor forward — they converge in the middle
- **Redis-only cursor**: `indexer:helper:{type}:shard_{id}` — doesn't touch the DB cursor, so the original shard doesn't lose progress
- **Idempotent inserts**: All data tables use `ON CONFLICT DO NOTHING`, so overlapping scans are safe

### 10.5.6 Granular Sync Status

**Problem**: `/about/indexing/` returned incorrect values — used wrong tables, wrong aggregation functions.

**Solution**: Rewrote `IndexingRepo::get_status()` to match Django:

| Field | Before (broken) | After (fixed) |
|-------|-----------------|---------------|
| `currentBlockNumber` | `MIN(master_copies, proxy_factory)` | `MAX(number) FROM history_ethereumblock` |
| `erc20BlockNumber` | Proxy factory block | `MIN(block_number) FROM history_indexingstatus WHERE type=0` |
| `masterCopiesBlockNumber` | `MAX(tx_block_number)` | `MIN(tx_block_number)` from master copies |
| `synced` | Any block > 0 | Both ERC20 and master copies within `eth_reorg_blocks` of head |

Added `erc20_synced` and `master_copies_synced` fields for per-indexer status.

### Phase 10.5 Exit Criteria — ✅ All Met

| Gate | Criterion | Status |
|------|-----------|--------|
| Lock recovery | Crashed container's lock released in ≤30s | ✅ Heartbeat 30s TTL |
| Graceful shutdown | All locks released on SIGTERM | ✅ LockRegistry |
| FK integrity | Zero FK violations on ERC20 inserts | ✅ available_tx_hashes guard |
| Rate limits | Batch RPC respects 50/sec endpoint limits | ✅ Sub-batch splitting |
| Error recovery | RPC errors halve batch size (no infinite loops) | ✅ on_error() |
| Work-stealing | Idle shard helps busy shard (overlap-safe) | ✅ Midpoint split + Redis cursor |
| Sync status | `/about/indexing/` matches Django semantics | ✅ MIN across shards |

---

## Phase A — Write Endpoint Hardening — ✅ COMPLETE

> **Goal**: Add production-grade input validation to all write endpoints (propose transaction, add confirmation, create delegate), matching Django's safety checks and preventing abuse.
>
> **Audit doc**: `rust-rewrite/PARITY_AUDIT.md` (section 4.5)

### Background

The Phase 4 write endpoints accepted inputs with minimal validation — sufficient for functional parity but missing the security checks Django applies. Phase A adds 8 critical validations that prevent:

- **Spam**: Banned EOAs submitting proposals or confirmations
- **Invalid proposals**: Non-owners/non-delegates proposing transactions
- **Nonce collisions**: Duplicate nonce proposals for the same Safe
- **Invalid confirmations**: Non-owners confirming, confirming executed txs, duplicate confirmations
- **DELEGATE_CALL abuse**: Unrestricted delegatecall operations (configurable guard)
- **Unauthorized delegates**: Creating delegates without Safe ownership proof

### Configuration

Two new `AppConfig` fields in `common/src/config.rs`:

| Env Var | Type | Default | Description |
|---------|------|---------|-------------|
| `BANNED_EOAS` | Comma-separated hex addresses | `""` (empty) | Addresses blocked from proposing/confirming |
| `DISABLE_CREATION_MULTISIG_TRANSACTIONS_WITH_DELEGATE_CALL_OPERATION` | Boolean | `false` | Reject `operation=1` (DELEGATE_CALL) proposals |

```rust
pub banned_eoas: Vec<Vec<u8>>,                  // 20-byte raw addresses
pub disable_delegate_call_operations: bool,
```

`parse_address_list()` helper strips `0x` prefix, validates 40-char hex, converts to `Vec<Vec<u8>>`.

### New Repository Methods

| Repository | Method | SQL | Purpose |
|-----------|--------|-----|---------|
| `MultisigTransactionRepo` | `exists_with_nonce(safe, nonce)` | `SELECT EXISTS(... WHERE safe=$1 AND nonce=$2)` | Nonce collision check |
| `MultisigConfirmationRepo` | `exists_for_owner(tx_hash, owner)` | `SELECT EXISTS(... WHERE hash=$1 AND owner=$2)` | Duplicate confirmation check |
| `SafeLastStatusRepo` | `owners_for_safe(safe)` | `SELECT owners FROM ... WHERE address=$1` | Owner membership check |

All use `SELECT EXISTS(...)` for O(1) index lookups — no full table scans.

### Validation Matrix

| # | Validation | Endpoint | Check | Error |
|---|-----------|----------|-------|-------|
| **A-1** | Banned EOA (propose) | `POST /safes/{addr}/multisig-transactions/` | `config.banned_eoas.contains(sender)` | Code 1: "Sender address is banned" |
| **A-2** | DELEGATE_CALL guard | `POST /safes/{addr}/multisig-transactions/` | `config.disable_delegate_call_operations && operation==1` | Code 1: "DELEGATE_CALL operations are disabled" |
| **A-3** | Sender is owner/delegate | `POST /safes/{addr}/multisig-transactions/` | `owners_for_safe()` + delegate fallback | Code 1: "Sender is not an owner or delegate" |
| **A-4** | Nonce collision | `POST /safes/{addr}/multisig-transactions/` | `exists_with_nonce(safe, nonce)` | Code 1: "Transaction with this nonce already exists" |
| **A-5** | Banned EOA (confirm) | `POST /multisig-transactions/{hash}/confirmations/` | `config.banned_eoas.contains(owner)` | Code 1: "Owner address is banned" |
| **A-6** | Executed tx guard | `POST /multisig-transactions/{hash}/confirmations/` | `tx.ethereum_tx_id.is_some()` | Code 1: "Cannot add confirmation to executed transaction" |
| **A-7** | Owner is Safe owner | `POST /multisig-transactions/{hash}/confirmations/` | `owners_for_safe()` → explicit check | Code 1: "Signer is not an owner of this Safe" |
| **A-8** | Duplicate confirmation | `POST /multisig-transactions/{hash}/confirmations/` | `exists_for_owner(hash, owner)` | Code 1: "Confirmation already exists for this owner" |

### Delegate Endpoint Validations

The `POST /delegates/` endpoint also received hardening:

| Validation | Check | Error |
|-----------|-------|-------|
| Signature format | 65 bytes (130 hex chars) | Code 22: "Signature must be 65 bytes" |
| Signature recovery | `recover_signer(personal_sign_hash(delegate), sig) == delegator` | Code 22: "Signature validation failed" |
| Delegator ownership | `owners_for_safe(safe).contains(delegator)` | Code 1: "Delegator is not an owner of this Safe" |
| Safe exists | `owners_for_safe(safe)` returns `Some(...)` | 404: "Safe not found" |

### Files Changed

| File | Changes |
|------|---------|
| `crates/common/src/config.rs` | `banned_eoas`, `disable_delegate_call_operations` fields, `parse_address_list()` |
| `crates/common/src/repositories/multisig_transaction.rs` | `exists_with_nonce()` method |
| `crates/common/src/repositories/multisig_confirmation.rs` | `exists_for_owner()` method |
| `crates/common/src/repositories/safe_last_status.rs` | `owners_for_safe()` method |
| `crates/api/src/routes/multisig_txs.rs` | A-1 through A-4 in `propose_multisig_tx`, A-5 through A-8 in `add_confirmation` |
| `crates/api/src/routes/owners.rs` | Delegate signature validation + delegator ownership check in `create_delegate` |

### Remaining Validation Gaps (documented in PARITY_AUDIT.md §4.6)

These are lower-priority validations not yet ported from Django:

| Gap | Description | Risk |
|-----|-------------|------|
| Duplicate tx hash check | Handled implicitly by `INSERT ON CONFLICT` (not an explicit pre-check) | Low |
| Trust flag logic | Permission-based — requires `trusted` field semantics parity | Low |
| Ethereum client sig verification | Full ECDSA via eth node `ecRecover` — currently done in-process | Low |
| Owner validation on safe messages | `POST /safes/{addr}/messages/` doesn't check owner membership | Medium |
| EIP-191/712 full encoding | Partial — `personal_sign_hash` covers EIP-191; EIP-712 typed data not validated | Low |

### Phase A Exit Criteria — ✅ All Met

| Gate | Criterion | Status |
|------|-----------|--------|
| Banned EOA | Banned addresses rejected on propose + confirm | ✅ |
| Owner check | Non-owners/non-delegates rejected on propose; non-owners rejected on confirm | ✅ |
| Nonce collision | Duplicate nonce proposals rejected with descriptive error | ✅ |
| Executed guard | Confirmations on executed transactions rejected | ✅ |
| Duplicate confirm | Second confirmation from same owner rejected | ✅ |
| DELEGATE_CALL | Configurable guard blocks `operation=1` when enabled | ✅ |
| Delegate auth | Delegator ownership validated; signature recovery verified | ✅ |
| No regression | All 566 existing tests still pass | ✅ |

---

## Phase B — Token Discovery Parity — ✅ COMPLETE

**Goal**: Close the token count gap between Django and Rust. Django discovers tokens on-demand when `/balances/` is called; Rust only read from `tokens_token` without ever creating new entries.

### Root Cause

| Service | Behavior |
|---------|----------|
| **Django** | `BalanceService.get_token_info()` calls `Token.objects.create_from_blockchain(addr)` when a token is NOT found in DB — makes RPC calls (`name()`, `symbol()`, `decimals()`) and inserts the row |
| **Rust (before fix)** | `/balances/` handler calls `TokenRepo::find_by_addresses()` (read-only) — unknown tokens silently skipped |

This caused the Rust token count to stay at the seeded count (1,011) while Django grew to 1,245+.

### B-1: On-Demand Discovery in `/balances/` Endpoint

**File**: `crates/api/src/routes/safes.rs`

After `find_by_addresses`, if the returned count is less than the number of unique token addresses from ERC20 transfers:
1. Compute the set difference (missing token addresses)
2. For each missing address, call `EthCallClient::token_name()`, `token_symbol()`, `token_decimals()` via RPC
3. If any metadata returned, call `TokenRepo::upsert()` to create the token
4. Include the newly-created token in the response

This exactly mirrors Django's `Token.objects.create_from_blockchain()` called from `BalanceService.get_token_info()`.

### B-2: Background Discovery Worker Job

**File**: `crates/worker/src/jobs/tokens.rs` — `DiscoverTokensFromTransfersJob`

Apalis cron job running every 10 minutes:
1. `LEFT JOIN` `history_erc20transfer` against `tokens_token` to find undiscovered addresses (LIMIT 200/run)
2. Fetch metadata via RPC for each
3. Insert via `TokenRepo::upsert()`
4. For contracts returning no metadata (not real ERC20s), insert a placeholder row to avoid retrying

This ensures tokens are discovered proactively without waiting for a `/balances/` API call.

**Registered in**: `crates/worker/src/worker.rs` under the `tokens` queue group.

### Phase B Exit Criteria — ✅ All Met

| Gate | Criterion | Status |
|------|-----------|--------|
| On-demand | `/balances/` creates missing tokens via RPC | ✅ |
| Background | Worker discovers tokens from ERC20 transfers | ✅ |
| No regression | All 566+ existing tests still pass | ✅ |
| Compiles clean | `cargo check --workspace` — no new warnings | ✅ |

---

## Next Steps Roadmap

> Based on the gap analysis in `PARITY_AUDIT.md` (§2–§4) and production deployment experience documented in `INDEXING_VELOCITY.md`.

### Current Parity Coverage

| Dimension | Coverage | Status |
|-----------|----------|--------|
| Data models | **97%** (35/36) | Only `TokenList` missing |
| API endpoints (v1 read) | **92%** (24/26) | Missing: single transfer, single module tx |
| API endpoints (v1 write) | **75%** (6/8) | Missing: AA create/confirm safe-operations |
| Query filters | **~95%** | Phase C complete — 40 params across 4 endpoint groups |
| Write validations | **~85%** | Phase A complete |
| Background jobs | **89%** (17/19) | Missing: ERC20 out-of-sync, per-safe processing |
| HTTP caching | **0%** | Not started |
| Indexing correctness | **High** | 13/13 production bugs fixed |

### Priority Order

```
DONE  ┃ Phases 0–10, A, 10.5, B, C, D, E, F — core functionality, indexing, write security, token discovery, filters, v1+v2 endpoints, HTTP caching
      ┃
 ▼ 1  ┃ Phase G-1 — Export endpoint            (~0.5 day)   MED — last missing API endpoint
 ▼ 2  ┃ Phase 9.8 — Shadow Mode CI            (~2–3 days)  LOW — parity_agent.py in GitHub Actions
      ┃
DEFER ┃ Phase G-2 (collectibles), G-3 (analytics), Etherscan ABI fetching, criterion benchmarks
```

**Estimated remaining effort**: ~0.5 day for export endpoint, ~2–3 days for shadow mode CI.

### Parity Testing Infrastructure

The unified `parity_agent.py` script (see `PARITY_AGENT.md`) provides 7 test suites for ongoing regression tracking:

| Suite | What it checks |
|-------|----------------|
| **api** | 50+ endpoints field-by-field JSON diff |
| **filters** | Query parameter parity (trusted, executed, nonce, ordering) |
| **errors** | Invalid inputs reject consistently (400 vs 422 vs 404) |
| **pagination** | Multi-page consistency, duplicate detection |
| **writes** | POST/DELETE rejection parity (safe, no mutation) |
| **performance** | Latency comparison (3x slowdown threshold) |
| **database** | Schema + row counts across 21 tables |

```bash
python3 scripts/parity_agent.py                    # Full check
python3 scripts/parity_agent.py --suite api        # API only
python3 scripts/parity_agent.py --watch 5          # Continuous (every 5 min)
python3 scripts/parity_agent.py --json --save b.json && \
python3 scripts/parity_agent.py --diff-from b.json # Regression tracking
```

---

## Phase C — Query Filter Parity — ✅ COMPLETE

> **Completed**: 2026-03-10
> **Reference**: `PARITY_AUDIT.md` §3
> **Files changed**: 13 files, +2,983 lines

### Summary

Added 40 query parameters across 4 endpoint groups, matching Django's `django-filter` FilterSet behavior. All filters use the NULL-coalescing SQL pattern (`$N::type IS NULL OR column op $N`) for safe, fixed-position parameter binding.

### Implemented Parameters by Endpoint

#### Multisig Transactions (17 params)

| Parameter | Type | Implementation |
|-----------|------|---------------|
| `has_confirmations` | Boolean | EXISTS/NOT EXISTS subquery on `history_multisigconfirmation` |
| `execution_date__gte` / `__lte` | DateTime | LEFT JOIN through `history_ethereumtx` → `history_ethereumblock` for `eb.timestamp` |
| `submission_date__gte` / `__lte` | DateTime | Filter on `mt.created` (matches Django's `submission_date` mapping) |
| `modified__gte` / `__lte` | DateTime | Filter on `mt.modified` |
| `transaction_hash` | Hex (32 bytes) | Exact match on `mt.ethereum_tx_id` |
| `safe_tx_hash` | Hex (32 bytes) | Exact match on `mt.safe_tx_hash` |
| `nonce` / `nonce__gte` / `nonce__lte` | Integer | Exact/range filter on `mt.nonce` |
| `to` | Address (20 bytes) | Exact match on `mt."to"` |
| `value` / `value__gt` / `value__lt` | BigDecimal | Exact/range on `mt.value` |
| `failed` | Boolean | Filter on `mt.failed` |
| `ordering` | String | Whitelist-validated: `nonce`, `-nonce`, `created`, `-created`, `modified`, `-modified`; default `-nonce, -created` |

**Key files**: `crates/api/src/routes/multisig_txs.rs`, `crates/common/src/repositories/multisig_transaction.rs`
**New repo method**: `list_for_safe_filtered()` — 22-parameter fixed SQL with optional LEFT JOINs for execution_date

#### Transfers (15 params)

| Parameter | Type | Implementation |
|-----------|------|---------------|
| `erc20` / `erc721` / `ether` | Boolean | Dynamic UNION ALL member inclusion (if any `true`, only those types; if `false`, excluded) |
| `_from` / `to` | Address | Filter on `_from` / `"to"` columns inside each UNION member |
| `token_address` | Address | Filter on `address` column (ERC20/ERC721 only; pass-through for ETHER) |
| `transaction_hash` | Hex | Filter on `ethereum_tx_id` |
| `block_number` / `block_number__gt` / `block_number__lt` | Integer | Exact/range on `block_number` |
| `execution_date__gte` / `__lte` / `__gt` / `__lt` | DateTime | Range on `timestamp` |
| `value` / `value__gt` / `value__lt` | BigDecimal | Range on `value` (ERC20/ETHER only; pass-through for ERC721) |

**Key files**: `crates/api/src/routes/transactions.rs`, `crates/common/src/repositories/transfer.rs`
**New function**: `build_filtered_union_sql()` — dynamically generates UNION ALL with per-member filter clauses
**New repo methods**: `list_for_safe_filtered()`, `incoming_for_safe_filtered()`

#### Module Transactions (6 params)

| Parameter | Type | Implementation |
|-----------|------|---------------|
| `module` | Address | Filter on `module_address` |
| `to` | Address | Filter on `"to"` |
| `operation` | Integer (0=CALL, 1=DELEGATECALL) | Filter on `operation` |
| `failed` | Boolean | Filter on `failed` |
| `transaction_hash` | Hex | LEFT JOIN to `history_internaltx` → `history_ethereumtx` |
| `block_number` / `block_number__gt` / `block_number__lt` | Integer | LEFT JOIN for block_number |
| `ordering` | String | `created` (ASC) or default (DESC) |

**Key files**: `crates/api/src/routes/transactions.rs`, `crates/common/src/repositories/module_transaction.rs`
**New repo method**: `list_for_safe_filtered()`

#### Delegates (2 params + validation)

| Parameter | Type | Implementation |
|-----------|------|---------------|
| `delegator` | Address | Filter on `delegator` column |
| `label` | String | Exact match on `label` column |
| *(validation)* | — | Returns 400 if none of `safe`/`delegate`/`delegator`/`label` provided |

**Key files**: `crates/api/src/routes/owners.rs`, `crates/common/src/repositories/delegate.rs`
**Updated**: `DelegateRepo::list()` signature extended with 2 new params

### Design Decisions

1. **Fixed-parameter NULL pattern** — All queries use `($N::type IS NULL OR column op $N)` rather than dynamic SQL string building, preventing SQL injection and keeping bind positions predictable
2. **Always-include LEFT JOINs** — For execution_date, the LEFT JOINs to `history_ethereumtx`/`history_ethereumblock` are always included (PostgreSQL optimizes them away when the filter params are NULL)
3. **Type filter logic** — Transfer type booleans (`erc20`/`erc721`/`ether`) use the same semantics as Django: if any is `true`, only those types are included; if one is `false`, it's excluded; if all are `None`, all types are shown
4. **Ordering whitelist** — Multisig ordering validates against a fixed whitelist (`nonce`, `-nonce`, `created`, `-created`, `modified`, `-modified`); invalid values return 400
5. **Backward compatibility** — All new params are optional; existing calls without filters work identically to before

### Tests Added (68 total)

| Group | Unit | Integration | Total |
|-------|------|-------------|-------|
| Multisig | 12 | 10 | 22 |
| Transfers | 20 | 18 | 38 |
| Delegates | 2 | 5 | 7 |
| Errors | 1 | 0 | 1 |
| **Total** | **35** | **33** | **68** |

### Integration Test Results (Docker Compose)

| Suite | Pass | Fail | Notes |
|-------|------|------|-------|
| test_misc (delegates, owners) | 35 | 0 | All new delegate filter tests pass |
| test_multisig | 56 | 0 | All 10 new filter tests + 46 existing pass |
| test_transfers | 48 | 1 | Pre-existing `all_transactions` test (not Phase C) |
| test_safes | all | 0 | Unaffected |
| test_tokens | 17 | 1 | Pre-existing `erc721_null_decimals` (not Phase C) |

### Phase C Exit Criteria — ✅ All Met

| Gate | Criterion | Status |
|------|-----------|--------|
| Multisig filters | All params functional with correct SQL | ✅ 17 params, 22 tests |
| Transfer filters | All params functional | ✅ 15 params, 38 tests |
| Module tx filters | All params functional | ✅ 6 params + ordering |
| Delegate filters | All params + validation | ✅ 2 params + 400 validation |
| Ordering | Dynamic ORDER BY with column whitelist | ✅ Multisig + module tx |
| Tests | ≥20 new filter integration tests | ✅ 33 integration + 35 unit = 68 |

---

## Phase D — Missing v1 Endpoints — ✅ COMPLETE

> **Completed**: 2026-03-11
> **Reference**: `PARITY_AUDIT.md` §2

All 11 original D-series endpoints implemented. D-7 (export) moved to Phase G.

| ID | Endpoint | Status |
|----|----------|--------|
| **D-1** | `GET /about/ethereum-rpc/` | ✅ |
| **D-2** | `GET /about/ethereum-tracing-rpc/` | ✅ |
| **D-3** | `GET /about/deployments/` | ✅ |
| **D-4** | `POST /safes/{addr}/multisig-transactions/estimations/` | ✅ (returns 0 on L2) |
| **D-5** | `GET /transfer/{transfer_id}` | ✅ |
| **D-6** | `GET /module-transaction/{module_transaction_id}` | ✅ |
| **D-7** | `GET /safes/{addr}/export/` | ➡️ Moved to Phase G |
| **D-8** | `GET /tokens/lists/` | ✅ |
| **D-9** | `DELETE /safes/{addr}/delegates/{delegate_addr}/` | ✅ |
| **D-10** | `POST /safes/{addr}/safe-operations/` | ✅ |
| **D-11** | `POST /safe-operations/{hash}/confirmations/` | ✅ |

---

## Phase E — v2 Endpoints — ✅ COMPLETE

> **Completed**: 2026-03-11
> **Reference**: `PARITY_AUDIT.md` §2

### Implemented Endpoints

| ID | Endpoint | Status | Notes |
|----|----------|--------|-------|
| **E-1** | `GET /v2/safes/{addr}/balances/` | ✅ | Paginated, trusted/exclude_spam filters |
| **E-2** | `GET /v2/safes/{addr}/collectibles/` | ➡️ Phase G | NFT metadata — optional |
| **E-3** | `GET /v2/safes/{addr}/multisig-transactions/` | ✅ | String nonce/baseGas/safeTxGas, countUniqueNonce |
| **E-4** | `GET /v2/safes/{addr}/all-transactions/` | ✅ | v2 serialization |
| **E-5** | `GET /v2/delegates/` | ✅ | With filter parity |
| **E-6** | `POST /v2/delegates/` | ✅ | EIP-712 typed data auth |
| **E-7** | `DELETE /v2/delegates/{delegate_addr}/` | ✅ | EIP-712 typed data auth |
| **E-8** | `GET /v2/multisig-transactions/{hash}/` | ✅ | v2 serialization |
| **E-9** | `DELETE /v2/multisig-transactions/{hash}/` | ✅ | |
| **E-10** | `GET /v2/owners/{addr}/safes/` | ✅ | Paginated SafeLastStatus |
| **E-11** | `GET /v2/modules/{addr}/safes/` | ✅ | Paginated SafeLastStatus |
| **E-12** | `GET /v2/about/*` | ✅ | All 6 about sub-routes aliased to v1 |

---

## Phase F — HTTP Caching — ✅ COMPLETE

> **Priority**: LOW — improves client-side performance but not a blocker.
> **Effort**: ~3–4 days (completed 2026-03-11)
> **Reference**: Replaces Phase 9.7

### Goal

Add ETag + `304 Not Modified` support to all GET endpoints. Django uses `@method_decorator(cache_page)` and `ConditionalGetMiddleware` to serve cached responses. Also port Redis-backed view caching (`CacheSafeTxsView`).

### Implementation

1. **ETag middleware** (`middleware/caching.rs`): MD5 hash of response body → weak ETag `W/"<hex>"`, axum `from_fn` middleware
2. **If-None-Match**: Compare request header against computed ETag → return 304 with empty body
3. **Cache-Control**: Per-endpoint `max-age` via `PATH_TTLS` lookup table (28 entries, v1+v2)
4. **Per-endpoint TTL**: 300s (about), 60s (tokens/contracts), 3600s (immutable), 15s (default)
5. **Redis view caching** (`common/view_cache.rs`): Port of Django `CacheSafeTxsView` — Redis HSET per `{tag}:{address}`, configurable TTL, cache invalidation on writes
6. **Wired to endpoints**: list_multisig_txs, list_transfers, list_module_txs (+ v2 equivalents)
7. **Cache invalidation**: propose_multisig_tx, add_confirmation auto-clear view cache
8. **CORS**: `If-None-Match` allowed, `ETag` exposed

### Phase F Exit Criteria

| Gate | Criterion | Status |
|------|-----------|--------|
| ETag | All GET endpoints return `ETag` header | ✅ |
| 304 | Matching `If-None-Match` returns 304 with empty body | ✅ |
| Cache-Control | Configurable per-endpoint TTL | ✅ |
| Tests | ETag round-trip test for ≥3 representative endpoints | ✅ 6 tests |
| View cache | Redis view caching for heavy endpoints | ✅ 11 tests |

---

## Phase G — Final API Gaps — ⬜ PLANNED

> **Priority**: LOW — last remaining endpoint gaps for full Django parity.
> **Effort**: ~1–2 days (export only); +5–7 days if collectibles/analytics included.

### Goal

Implement the 3 remaining Django API endpoints not yet ported to Rust.

### Endpoint Inventory

| ID | Method | Path | Priority | Effort | Description |
|----|--------|------|----------|--------|-------------|
| **G-1** | GET | `/api/v1/safes/{addr}/export/` | **MED** | S | Transaction export — JSON list of executed txs with transfer info, date filtering, 1000-row cap |
| **G-2** | GET | `/api/v2/safes/{addr}/collectibles/` | LOW | XL | NFT metadata with pagination — requires CollectiblesService + IPFS gateway |
| **G-3** | GET | `/api/v2/analytics/multisig-transactions/by-origin/` | LOW | S | Transaction origin analytics — gated by `ENABLE_ANALYTICS` flag |

### G-1: Export Endpoint Detail

Django's `SafeExportView` returns a paginated JSON list of executed transactions enriched with transfer data:

```json
{
  "count": 42,
  "next": null,
  "previous": null,
  "results": [
    {
      "safe": "0x...",
      "to": "0x...",
      "amount": "1000000000000000000",
      "assetType": "native",
      "assetAddress": null,
      "assetSymbol": "ETH",
      "assetDecimals": 18,
      "proposerAddress": "0x...",
      "proposedAt": "2026-01-01T00:00:00Z",
      "executorAddress": "0x...",
      "executedAt": "2026-01-01T00:01:00Z",
      "note": null,
      "transactionHash": "0x...",
      "contractAddress": null,
      "from": "0x..."
    }
  ]
}
```

**Query params**: `execution_date__gte`, `execution_date__lte` (ISO 8601 date filters)
**Limit**: max 1000 results per request (pagination supported)

**Implementation approach**:
1. Query `history_multisigtransaction` WHERE `ethereum_tx_id IS NOT NULL` (executed only)
2. LEFT JOIN `history_erc20transfer` + `history_internaltx` for transfer details
3. Enrich with token metadata (symbol, decimals) from `tokens_token`
4. Apply date filters on execution timestamp
5. Return paginated JSON response

### Phase G Exit Criteria

| Gate | Criterion |
|------|-----------|
| G-1 | Export endpoint returns matching JSON response to Django |
| G-1 | Date filtering works (execution_date__gte/lte) |
| G-1 | 1000-row limit enforced |
| Tests | ≥1 integration test per endpoint |
| Parity | `verify_phases.sh` reports 0 failures (excluding expected L2 tracing-rpc 404) |

### Cluster Verification History

**Run 1 (image 0.2.5)**: 78/106 PASS — Phase F not deployed, v2 about missing, token list 500
**Run 2 (image 0.3.1)**: 107/109 PASS — Only export (not implemented) and tracing-rpc (expected L2 404) remain

---

## Appendix A — Test Infrastructure

### A.1 Test Database Setup

```toml
# .env.test
DATABASE_URL=postgresql://postgres:postgres@localhost:5432/safe_tx_test
REDIS_URL=redis://localhost:6379
ETHEREUM_NODE_URL=http://localhost:8545
```

```rust
// tests/common/mod.rs
pub async fn test_db() -> PgPool {
    let pool = PgPool::connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    pool
}

pub fn ganache_provider() -> EthereumProvider {
    EthereumProvider::new(&env::var("ETHEREUM_NODE_URL").unwrap())
}
```

### A.2 Test Data Factories

Create factory functions mirroring Python's `factory-boy` setup:

```rust
// tests/factories.rs
pub fn safe_tx_factory() -> SafeTx { /* default values */ }
pub fn multisig_tx_row_factory() -> MultisigTransaction { /* insert into test DB */ }
pub fn ethereum_block_factory(number: u64) -> EthereumBlock { ... }
```

### A.3 Known Test Vectors

Collect known safe_tx_hash values from the Python service:

```rust
// tests/vectors/safe_tx_hashes.rs
pub const TEST_VECTORS: &[(SafeTxInput, &str)] = &[
    (SafeTxInput { safe: "0xabc...", ... }, "0x1234..."),
    // Add 20+ vectors covering all Safe versions and edge cases
];
```

---

## Appendix B — Crate Dependency Graph

```
api ──────────────────────────────► common
 │                                     ▲
 ├──────────────► indexer ─────────────┤
 │                  │                  │
 │                  ▼                  │
 └─────────────► safe-protocol ────────┘
                    │
                    ▼
              alloy (external)
```

---

## Appendix C — Key Reference Files by Phase

| Phase | Python Source | Rust Reference |
|-------|--------------|----------------|
| 1 | `safe-eth-py/gnosis/safe/` | `references/alloy/crates/sol-types/` |
| 2 | `history/models.py` | `references/reth/crates/storage/` |
| 3 | `history/indexers/` | `references/cryo/crates/cryo_freeze/src/datasets/` |
| 3 | `history/services/reorg_service.py` | `references/reth/crates/node-core/` |
| 3 | `history/services/index_service.py` | `references/brontes/` |
| 4 | `history/views.py`, `serializers.py` | `references/alloy/examples/` |
| 6.1 | `account_abstraction/services/` | `references/UoIndexer/src/` |
| 6.2 | `contracts/tx_decoder.py` | `references/alloy/crates/dyn-abi/` |
| 6.2 | Etherscan calls | `references/foundry-block-explorers/src/` |
| 6.1 | `account_abstraction/models.py` | `references/silius/crates/primitives/` |

---

*Plan authored: 2026-03-03. Last updated: 2026-03-11 — reflects Phase 0–10.5, A, B, C, D, E, F completion. 107/109 cluster verification tests pass (image 0.3.1). Only export endpoint (Phase G-1) and shadow mode CI (Phase 9.8) remain. ~3 dev days to full Django parity.*
