![Rust 1.87](https://img.shields.io/badge/Rust-1.87-orange.svg)
![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)

# Safe Transaction Service (Rust)

A high-performance Rust rewrite of the [Safe Transaction Service](https://github.com/safe-global/safe-transaction-service) — a REST API that indexes and tracks transactions from [Safe](https://safe.global/) multisig smart contracts on EVM-compatible chains.

**Stack**: Rust 1.87 | axum 0.8 | sqlx 0.8 | alloy 0.12 | tokio 1 | PostgreSQL 16 | Redis | RabbitMQ

## Features

- Full API parity with the Django/Python service (v1 + v2 endpoints)
- Two indexing modes: **tracing** (OpenEthereum `trace_*`) and **event/L2** (`eth_getLogs`)
- Sharded parallel indexing with adaptive batch sizing
- RabbitMQ event publishing for Safe state changes
- ERC-4337 UserOperation indexing
- Off-chain Safe message signing (EIP-712)
- Admin API with React 19 panel
- Prometheus metrics, ETag/Cache-Control caching, Swagger UI

## Workspace Layout

```
├── Cargo.toml              # workspace root
├── crates/
│   ├── common/             # shared types, config, DB, models, repos
│   ├── indexer/            # blockchain scanning engine
│   ├── api/                # axum HTTP server
│   └── worker/             # background task runner + CLI
├── vendor/safe-protocol/   # vendored safe-eth-rs crate
├── migrations/             # SQL migration files
├── admin-panel/            # React 19 + TypeScript admin UI
├── k8s/                    # Kubernetes manifests
├── scripts/                # parity checking, DB setup
└── docs/                   # architecture & operations docs
```

## Quick Start

### Prerequisites

- Rust 1.87+
- Docker & Docker Compose
- SSH access to `github.com/keyper-labs/safe-eth-rs` (private dependency)

### Development Setup

```bash
# Start backing services (PostgreSQL, Redis, RabbitMQ)
docker compose up -d

# Run unit tests
cargo test --workspace

# Run all tests including integration (services must be up)
cargo test --workspace -- --include-ignored
```

Services started by `docker compose`:

| Service    | Port  | Details                              |
|------------|-------|--------------------------------------|
| PostgreSQL | 5433  | `postgres/postgres`, db=`safe_tx_test` |
| Redis      | 6380  |                                      |
| RabbitMQ   | 5672  |                                      |

### Running Locally

```bash
# API server
cargo run -p api

# Worker (indexer + background jobs)
cargo run -p worker
```

The API serves Swagger UI at `http://localhost:8000/`.

### Docker

```bash
docker compose -f docker-compose.yml up
```

## Configuration

Configuration is via environment variables. Copy `.env.example` to `.env` and edit as needed. See [`.env.example`](.env.example) for the complete list with defaults and descriptions. The most common variables are listed below.

### Core

| Variable | Description |
|----------|-------------|
| `DATABASE_URL` | PostgreSQL connection string |
| `ETHEREUM_NODE_URL` | Comma-separated RPC endpoints (round-robin) |
| `ETHEREUM_TRACING_NODE_URL` | OpenEthereum tracing node (tracing mode only) |
| `ETH_L2_NETWORK` | Enable L2/event mode (`true`/`false`, auto-set if no tracing URL) |
| `REDIS_URL` | Redis connection string |
| `CELERY_BROKER_URL` | RabbitMQ/Redis broker URL |
| `EVENTS_QUEUE_URL` | RabbitMQ URL for publishing Safe events |

### Indexing

| Variable | Default | Description |
|----------|---------|-------------|
| `ETH_REORG_BLOCKS` | `200` | Confirmations before a block is final |
| `ETH_EVENTS_BLOCK_PROCESS_LIMIT` | `50000` | Safe events batch size |
| `ETH_ERC20_BLOCK_PROCESS_LIMIT` | `5000` | ERC20 events batch size |

### Sharding

| Variable | Default | Description |
|----------|---------|-------------|
| `TOTAL_SHARDS` | `1` | Number of shards for parallel indexing |
| `WORKER_SHARD_ID` | `0` | This worker's shard ID (0-based) |

### Caching

| Variable | Default | Description |
|----------|---------|-------------|
| `CACHE_PAGE_DEFAULT_TIMEOUT` | `15` | HTTP Cache-Control max-age (seconds) |
| `CACHE_VIEW_DEFAULT_TIMEOUT` | `0` | Redis view cache TTL; 0 = disabled |

### Admin

| Variable | Description |
|----------|-------------|
| `ADMIN_API_KEY` | Key for admin API endpoints (X-Admin-Key header) |

## Production Deployment

### Event Indexing (L2)

Recommended for L2 chains with low gas fees. Uses `SafeL2` contract events via `eth_getLogs`.

```bash
cp .env.example .env
# Edit .env: set DATABASE_URL, ETHEREUM_NODE_URL, ETH_L2_NETWORK=true
docker compose up
```

### Tracing Mode

For mainnet-like chains using OpenEthereum `trace_*` APIs.

```bash
cp .env.example .env
# Edit .env: set DATABASE_URL, ETHEREUM_NODE_URL, ETHEREUM_TRACING_NODE_URL
docker compose up
```

### Kubernetes

Manifests are in `k8s/`. See `k8s/env-configmap.yaml` for configuration — credentials should be provided via Kubernetes Secrets.

## CLI Commands

The worker binary includes management CLI commands:

```bash
cargo run -p worker -- --help

# Examples:
cargo run -p worker -- reindex-master-copies --from-block-number 1000000
cargo run -p worker -- reindex-erc20 --from-block-number 1000000
cargo run -p worker -- check-index-problems
cargo run -p worker -- setup-safe-contracts
```

## FAQ

### How do you handle reorgs?
Each indexed block is marked as `not confirmed` until it reaches the configured depth (`ETH_REORG_BLOCKS`). Unconfirmed blocks are periodically checked — if the block hash changed, all affected blocks and transactions are deleted and re-indexed from the last confirmed block.

### Why does `/v1/safes/{address}` show a newer nonce than other endpoints?
The `/v1/safes/{address}` endpoint uses `eth_call` for real-time data. Other endpoints rely on indexed data which may lag by a few seconds.

### Shared database schema
This service uses the same PostgreSQL schema as the Django version (including table name quirks like `history_saferelevantransaction`). You can run both services against the same database during migration.

## Documentation

- [Architecture Overview](docs/architecture/OVERVIEW.md)
- [ABI Decoding](docs/architecture/ABI_DECODING.md)
- [Parity Audit](docs/operations/PARITY_AUDIT.md)
- [Indexing Velocity](docs/operations/INDEXING_VELOCITY.md)
- [Bugs & Fixes](docs/operations/BUGS_AND_FIXES.md)

## License

[MIT](LICENSE)
