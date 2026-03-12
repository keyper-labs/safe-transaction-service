# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Safe Transaction Service — a Django REST API that indexes and tracks transactions from [Safe](https://safe.global/) multisig smart contracts on EVM-compatible chains. It supports two indexing modes:
- **Tracing mode**: Uses OpenEthereum `trace_*` APIs (for mainnet-like chains).
- **Event/L2 mode**: Uses `eth_getLogs` events from `SafeL2` contracts (preferred for L2 chains with low gas fees).

## Development Commands

### Setup
```bash
python -m venv venv && source venv/bin/activate
pip install -r requirements-dev.txt
pre-commit install -f
cp .env.dev .env
```

### Running Tests
```bash
# Full test suite (starts required Docker services automatically)
./run_tests.sh

# Run a specific test file
DJANGO_SETTINGS_MODULE=config.settings.test DJANGO_DOT_ENV_FILE=.env.test pytest safe_transaction_service/history/tests/test_models.py -rxXs

# Run a specific test case
DJANGO_SETTINGS_MODULE=config.settings.test DJANGO_DOT_ENV_FILE=.env.test pytest safe_transaction_service/history/tests/test_models.py::TestClass::test_method -rxXs
```

Tests require Docker services: `db` (PostgreSQL), `redis`, `ganache`, `rabbitmq`. The `run_tests.sh` script starts them automatically.

### Linting
```bash
ruff check .
ruff format .
```

### Type Checking
```bash
mypy safe_transaction_service/
```

### Django Management
```bash
DJANGO_SETTINGS_MODULE=config.settings.local python manage.py <command>

# Useful commands:
python manage.py check_index_problems
python manage.py reindex_master_copies --from-block-number X --addresses 0xABC
python manage.py reindex_erc20 --from-block-number X
python manage.py setup_safe_contracts --force-update-contracts
```

### Docker (Development)
```bash
docker-compose --profile develop up
```

### Docker Registry
All Docker images are pushed to `registry.digitalocean.com/palmera/`. For example, the Rust rewrite uses `registry.digitalocean.com/palmera/safe-tx-service-rust`.

## Architecture

### Django Apps (`safe_transaction_service/`)

| App | Purpose |
|-----|---------|
| `history` | Core app — Safe indexing, transaction storage, API endpoints |
| `account_abstraction` | ERC-4337 UserOperation indexing and endpoints |
| `contracts` | ABI/contract metadata storage and decoding |
| `events` | RabbitMQ event publishing via `queue_service.py` |
| `tokens` | ERC20/ERC721 token metadata indexing |
| `safe_messages` | Off-chain Safe message signing (EIP-712) |
| `analytics` | Optional analytics endpoints (enabled via `ENABLE_ANALYTICS`) |

### Indexing Pipeline (`history/indexers/`)

- `EthereumIndexer` (abstract) — base class defining the scan loop: `find_relevant_elements` → `process_elements`
- `InternalTxIndexer` — trace-based indexer for internal transactions (tracing mode)
- `Erc20EventsIndexer` — ERC20/721 transfer events via `eth_getLogs`
- `SafeEventsIndexer` — SafeL2 events (L2 mode)
- `ProxyFactoryIndexer` — detects new Safe deployments
- `TxProcessor` — decodes indexed `InternalTxDecoded` records and updates the Safe state (owners, threshold, nonce) stored in `SafeStatus` and `SafeLastStatus`

### Key Models (`history/models.py`)

- `SafeContract` — a deployed Safe address
- `SafeMasterCopy` / `ProxyFactory` — tracked contract addresses with their current scan block
- `EthereumBlock` / `EthereumTx` — block/tx data
- `InternalTx` / `InternalTxDecoded` — raw trace data and decoded call data
- `MultisigTransaction` / `MultisigConfirmation` — Safe transactions and off-chain signatures
- `SafeStatus` / `SafeLastStatus` — Safe state at each nonce (owners, threshold, etc.)
- `SafeRelevantTransaction` — junction model linking all tx types for the `all-transactions` endpoint

### Services (`history/services/`)

- `IndexService` — orchestrates indexers; tracks block progress per address
- `ReorgService` — detects chain reorganizations and resets affected data
- `TransactionService` — handles off-chain transaction proposals and confirmations
- `BalanceService` — token balance queries
- `CollectiblesService` — NFT metadata

### Celery Task Queues

Tasks are dispatched across named queues routed in `config/settings/base.py`:
- `indexing` — blockchain scanning tasks (history)
- `processing` — decoded tx processing
- `tokens` — token/NFT metadata retrieval
- `contracts` — contract ABI fetching

Worker types in `docker-compose.yml`:
- `indexer-worker` — handles `default`, `indexing`, `processing`
- `contracts-tokens-worker` — handles `contracts`, `tokens`
- `scheduler` — Celery Beat for periodic tasks

### API Structure

- `GET /api/v1/` — main REST endpoints (history, AA, contracts, tokens, safe_messages)
- `GET /api/v2/` — v2 endpoints (history, optional analytics)
- `GET /` — Swagger UI

API uses camelCase JSON (`djangorestframework-camel-case`), DRF with `LimitOffsetPagination`.

### Event Publishing

When Safe state changes, events are published to RabbitMQ via `events/services/queue_service.py` using a fanout exchange. Configure with `EVENTS_QUEUE_URL` and `EVENTS_QUEUE_EXCHANGE_NAME`.

## Key Environment Variables

| Variable | Description |
|----------|-------------|
| `DATABASE_URL` | PostgreSQL connection string |
| `ETHEREUM_NODE_URL` | RPC endpoint |
| `ETHEREUM_TRACING_NODE_URL` | OpenEthereum tracing node (tracing mode only) |
| `ETH_L2_NETWORK` | Enable L2/event mode (auto-set if no tracing URL) |
| `CELERY_BROKER_URL` | RabbitMQ/Redis broker URL |
| `EVENTS_QUEUE_URL` | RabbitMQ URL for publishing Safe events |
| `ETH_REORG_BLOCKS` | Confirmations before a block is considered final |

## Settings

- `config/settings/base.py` — all environment-configurable settings
- `config/settings/test.py` — test overrides (eager Celery, dummy cache, ganache pk)
- `config/settings/local.py` — local development overrides
- `DJANGO_SETTINGS_MODULE=config.settings.test` is required for tests

## Code Style

- Python 3.13, Django 5, DRF
- Ruff for linting/formatting (line length 88, ignores E501)
- Isort section order: `future → stdlib → django → third-party → gnosis → first-party → local`
- Migrations are excluded from linting
- `safe-eth-py` (`gnosis` section in isort) provides Ethereum utilities, Safe contract interaction, and Django model fields (`EthereumAddressBinaryField`, `Keccak256Field`, etc.)
