# Safe Transaction Service — Rust Migration Deep Technical Analysis

## Table of Contents

1. [Executive Summary](#1-executive-summary)
2. [Current Architecture Overview](#2-current-architecture-overview)
3. [Codebase Metrics](#3-codebase-metrics)
4. [Django Application Breakdown](#4-django-application-breakdown)
5. [Database Schema Analysis](#5-database-schema-analysis)
6. [API Layer Analysis](#6-api-layer-analysis)
7. [Blockchain Indexing Engine](#7-blockchain-indexing-engine)
8. [Background Task System](#8-background-task-system)
9. [External Integrations](#9-external-integrations)
10. [Dependency Mapping to Rust Ecosystem](#10-dependency-mapping-to-rust-ecosystem)
11. [Migration Strategy](#11-migration-strategy)
12. [Risk Assessment](#12-risk-assessment)
13. [Recommended Rust Architecture](#13-recommended-rust-architecture)
14. [Phased Migration Plan](#14-phased-migration-plan)

---

## 1. Executive Summary

The **Safe Transaction Service** is a production-critical backend that tracks multisig transactions for Safe Smart Accounts across 40+ blockchain networks, securing over $100B in digital assets. It is a Django 5.2 / Python application backed by PostgreSQL, Redis, RabbitMQ, and Celery.

### Key Statistics


| Metric                              | Value                             |
| ----------------------------------- | --------------------------------- |
| Python source files (non-migration) | ~323                              |
| Lines of Python (non-migration)     | ~78,261                           |
| Test files                          | 90                                |
| Test lines                          | ~28,289                           |
| Database migrations                 | 140 total (99 in `history` alone) |
| Django apps                         | 7 custom apps                     |
| API endpoints                       | ~50+ REST endpoints across v1/v2  |
| Celery tasks                        | ~15 background tasks              |
| External dependencies               | 30 Python packages                |


### Why Migrate to Rust?

- **Performance**: The indexing engine processes millions of blockchain events per chain. Rust's zero-cost abstractions and async runtime would provide significant throughput improvements.
- **Memory efficiency**: The current Python service requires careful memory management (chunked iteration, generator-based bulk inserts). Rust's ownership model eliminates GC pauses.
- **Concurrency**: Gevent-based concurrency in Python has limitations. Rust's tokio runtime provides true async I/O with predictable performance.
- **Type safety**: The service heavily relies on Ethereum types (addresses, hashes, uint256). Rust's type system can encode these invariants at compile time.

---

## 2. Current Architecture Overview

```
                    ┌─────────────────────────────────────────────────────┐
                    │                   NGINX (Reverse Proxy)              │
                    └──────────────────────┬──────────────────────────────┘
                                           │
                    ┌──────────────────────▼──────────────────────────────┐
                    │        Django REST API (Gunicorn + gevent)           │
                    │   ┌─────────┐ ┌──────────┐ ┌───────────────────┐   │
                    │   │ History │ │ Tokens   │ │ Account           │   │
                    │   │ App     │ │ App      │ │ Abstraction App   │   │
                    │   └─────────┘ └──────────┘ └───────────────────┘   │
                    │   ┌─────────┐ ┌──────────┐ ┌──────┐ ┌──────────┐  │
                    │   │Contracts│ │Safe Msgs │ │Events│ │Analytics │  │
                    │   │ App     │ │ App      │ │ App  │ │ App      │  │
                    │   └─────────┘ └──────────┘ └──────┘ └──────────┘  │
                    └──────────┬───────────┬──────────┬──────────────────┘
                               │           │          │
              ┌────────────────▼──┐   ┌────▼────┐  ┌──▼────────────────┐
              │   PostgreSQL 16   │   │  Redis  │  │   RabbitMQ        │
              │   (psycopg3 pool) │   │ (cache  │  │   (event fanout)  │
              │                   │   │ + locks)│  │                   │
              └───────────────────┘   └─────────┘  └───────────────────┘
                               │
              ┌────────────────▼──────────────────────────────────────────┐
              │               Celery Workers                              │
              │  ┌────────────┐ ┌───────────┐ ┌────────────┐            │
              │  │ indexing   │ │ processing│ │ contracts/ │            │
              │  │ queue      │ │ queue     │ │ tokens q.  │            │
              │  └─────┬──────┘ └─────┬─────┘ └─────┬──────┘            │
              │        │              │              │                   │
              │  ┌─────▼──────────────▼──────────────▼──────┐           │
              │  │     Blockchain RPC Nodes (Web3.py)        │           │
              │  │  • eth_getLogs  • trace_filter             │           │
              │  │  • trace_block  • eth_getTransactionReceipt│          │
              │  └──────────────────────────────────────────┘           │
              └─────────────────────────────────────────────────────────┘
```

### Runtime Components


| Component    | Technology                      | Purpose                                    |
| ------------ | ------------------------------- | ------------------------------------------ |
| Web server   | Gunicorn 23.0 + gevent workers  | Serves REST API                            |
| Task broker  | Redis (default) or RabbitMQ     | Celery task dispatch                       |
| Task workers | Celery 5.5 with gevent pool     | Background indexing & processing           |
| Scheduler    | Celery Beat                     | Periodic task scheduling                   |
| Database     | PostgreSQL 16                   | Primary data store                         |
| Cache        | Redis                           | View caching, distributed locks, temp data |
| Event bus    | RabbitMQ (pika)                 | Real-time event fanout to subscribers      |
| Monitoring   | Flower                          | Celery task monitoring                     |
| Blockchain   | Web3.py 7.14 + safe-eth-py 7.14 | Ethereum RPC interaction                   |


---

## 3. Codebase Metrics

### File Size Distribution (Top Non-Test, Non-Migration Files)


| File                                          | Lines     | Complexity                              |
| --------------------------------------------- | --------- | --------------------------------------- |
| `contracts/decoder_abis/maker_dao.py`         | 17,163    | ABI definitions (data)                  |
| `contracts/decoder_abis/aave.py`              | 2,777     | ABI definitions (data)                  |
| `contracts/decoder_abis/compound.py`          | 2,483     | ABI definitions (data)                  |
| `**history/models.py**`                       | **2,471** | **Core domain models — CRITICAL**       |
| `**history/views.py`**                        | **1,596** | **API views v1 — CRITICAL**             |
| `**history/serializers.py`**                  | **1,408** | **Request/response schemas — CRITICAL** |
| `contracts/decoder_abis/sablier.py`           | 1,096     | ABI definitions (data)                  |
| `**history/indexers/tx_processor.py`**        | **842**   | **Transaction processing — CRITICAL**   |
| `config/settings/base.py`                     | 796       | Configuration                           |
| `**history/views_v2.py`**                     | **724**   | **API views v2 — CRITICAL**             |
| `**history/services/transaction_service.py`** | **697**   | **Business logic — CRITICAL**           |
| `**history/services/index_service.py`**       | **696**   | **Indexing orchestration — CRITICAL**   |
| `**history/indexers/safe_events_indexer.py`** | **694**   | **L2 event indexer — CRITICAL**         |
| `history/services/collectibles_service.py`    | 668       | NFT metadata fetching                   |
| `history/admin.py`                            | 639       | Django admin config                     |
| `contracts/tx_decoder.py`                     | 629       | ABI decoding engine                     |
| `history/tasks.py`                            | 549       | Celery task definitions                 |
| `history/indexers/ethereum_indexer.py`        | 532       | Base indexer abstract class             |


### Test Coverage

- 90 test files with ~28,289 lines
- Largest: `history/tests/test_views.py` (4,986 lines), `test_views_v2.py` (2,806 lines)
- Mock data: `traces.py` (2,178 lines), `blocks.py` (1,972 lines)

---

## 4. Django Application Breakdown

### 4.1 `history` — Core Indexing & Transaction Engine (THE LARGEST APP)

**Purpose**: The backbone of the service. Indexes blockchain data, processes Safe transactions, stores Safe state, and exposes the primary API.

**Models** (in `history/models.py` — 2,471 lines):

- `EthereumBlock` — Cached blockchain blocks with confirmation status
- `EthereumTx` — Cached Ethereum transactions with receipts/logs
- `IndexingStatus` — Tracks ERC20/721 indexing position per-chain
- `MonitoredAddress` — Addresses being indexed for ERC20/721 events
- `SafeMasterCopy` — Known Safe implementation contract addresses with version info
- `SafeContract` — Registered Safe proxy instances
- `SafeContractDelegate` — Delegated signers for Safes (with optional expiry)
- `SafeStatus` — Historical table of Safe configuration snapshots (owners, threshold, modules, guard, nonce)
- `SafeLastStatus` — Latest Safe state (optimized single-row-per-Safe)
- `SafeRelevantTransaction` — Maps ethereum_tx → safe for quick lookups
- `InternalTx` — Indexed internal transactions (traces) from blockchain
- `InternalTxDecoded` — Decoded Safe contract calls from internal transactions
- `MultisigTransaction` — Multisig transactions (both on-chain executed and off-chain queued)
- `MultisigConfirmation` — Owner signatures/confirmations for multisig transactions
- `ModuleTransaction` — Transactions executed through Safe modules
- `ERC20Transfer` — Indexed ERC20 token transfers for monitored addresses
- `ERC721Transfer` — Indexed ERC721 (NFT) transfers for monitored addresses
- `TokenTransfer` — Abstract base for ERC20/ERC721 transfers

**Key Custom QuerySets/Managers** (complex DB logic):

- `SafeMasterCopyManager` — `get_version_for_address()` with LRU cache
- `MultisigTransactionManager` — Complex queries: `last_nonce()`, `with_confirmations_required()`, `queued()`, `not_trusted()`
- `InternalTxDecodedManager` — `pending_for_safes()`, `out_of_order_for_safe()`, `safes_pending_to_be_processed()`
- `EthereumBlockManager` — `oldest_than()`, `from_block_dict()` factory method
- `BulkCreateSignalMixin` — Custom bulk_create that fires Django signals + generator-based batching

**Services** (business logic layer):

- `IndexService` — Orchestrates indexing, reindexing, and decoded tx processing
- `TransactionService` — Builds "all transactions" view combining multisig + module + transfers
- `BalanceService` — Fetches Safe token balances from blockchain
- `CollectiblesService` — Fetches NFT/collectible metadata with retry logic
- `SafeService` — Safe info, creation info, delegates
- `ReorgService` — Blockchain reorganization detection and recovery
- `EventService` — Builds event payloads for RabbitMQ

**Indexers** (blockchain data ingestion):

- `EthereumIndexer` (abstract base) — Block-range scanning with adaptive throttling
- `InternalTxIndexer` — Uses `trace_filter` / `trace_block` / `trace_transaction` RPCs
- `SafeEventsIndexer` — Uses `eth_getLogs` for L2 networks (event-based indexing)
- `Erc20EventsIndexer` — Indexes ERC20/ERC721 Transfer events
- `ProxyFactoryIndexer` — Detects new Safe proxy deployments
- `SafeTxProcessor` — Processes decoded transactions to update Safe state machine

**Celery Tasks** (~15 tasks):

- `check_reorgs_task` — Periodic reorg detection
- `index_erc20_events_task` — ERC20/721 event indexing
- `index_internal_txs_task` — Internal transaction indexing (L1/tracing)
- `index_new_proxies_task` — New Safe proxy detection
- `index_safe_events_task` — Safe events indexing (L2)
- `process_decoded_internal_txs_task` — State machine updates
- `reindex_mastercopies_last_hours_task` — Periodic reindexing safety net
- `reindex_erc20_erc721_last_hours_task` — Periodic ERC20 reindex safety net
- `retry_get_metadata_task` — NFT metadata retry
- `remove_not_trusted_multisig_txs_task` — Cleanup old untrusted transactions
- `delete_expired_delegates_task` — Cleanup expired delegates

**URL Endpoints (v1)**:

- `GET /api/v1/safes/{address}/` — Safe info
- `GET /api/v1/safes/{address}/balances/` — Token balances
- `GET /api/v1/safes/{address}/creation/` — Safe creation info
- `GET /api/v1/safes/{address}/multisig-transactions/` — List multisig txs
- `POST /api/v1/safes/{address}/multisig-transactions/` — Propose multisig tx
- `DELETE /api/v1/multisig-transactions/{safe_tx_hash}/` — Delete proposed tx
- `POST /api/v1/multisig-transactions/{safe_tx_hash}/confirmations/` — Add confirmation
- `GET /api/v1/safes/{address}/module-transactions/` — Module txs
- `GET /api/v1/safes/{address}/incoming-transfers/` — Incoming token transfers
- `GET /api/v1/safes/{address}/transfers/` — All transfers
- `GET /api/v1/safes/{address}/all-transactions/` — Combined view (multisig + module + transfers)
- `GET /api/v1/safes/{address}/collectibles/` — NFT collectibles
- `POST /api/v1/safes/{address}/multisig-transactions/estimations/` — Gas estimation
- `GET /api/v1/owners/{address}/safes/` — Find Safes by owner
- `GET /api/v1/modules/{address}/safes/` — Find Safes by module
- `GET /api/v1/delegates/` — List delegates
- `POST /api/v1/delegates/` — Create delegate
- `DELETE /api/v1/delegates/{delegate_address}/` — Delete delegate
- `GET /api/v1/about/` — Service info
- `GET /api/v1/about/singletons/` — Known Safe master copies
- `GET /api/v1/about/indexing/` — Indexing status
- `GET /api/v1/data-decoder/` — Decode transaction data

**URL Endpoints (v2)** — Updated response formats:

- `GET /api/v2/safes/{address}/balances/` — Paginated balances
- `GET /api/v2/safes/{address}/collectibles/` — Paginated collectibles
- `GET /api/v2/safes/{address}/multisig-transactions/` — Enhanced multisig tx list
- `GET /api/v2/delegates/` — Enhanced delegate list

### 4.2 `account_abstraction` — ERC-4337 Support

**Purpose**: Handles ERC-4337 Account Abstraction (AA) user operations for Safe.

**Models**:

- `UserOperation` — ERC-4337 UserOperation with all fields (sender, nonce, callData, gas params, paymaster, signature, entry_point)
- `UserOperationReceipt` — On-chain execution receipt (gas cost, success, reason)
- `SafeOperation` — Safe-specific operation wrapping a UserOperation (with valid_after/valid_until, module_address)
- `SafeOperationConfirmation` — Owner signatures for Safe operations

**Services**:

- `AaProcessorService` — Detects 4337 UserOperations in executed transactions by parsing EntryPoint events

**Key Endpoints**:

- `GET/POST /api/v1/safes/{address}/safe-operations/` — List/create Safe operations
- `POST /api/v1/safe-operations/{hash}/confirmations/` — Add confirmation
- `GET /api/v1/safes/{address}/user-operations/` — List user operations

### 4.3 `contracts` — ABI Decoding & Contract Metadata

**Purpose**: Decodes transaction data using known ABIs and manages contract metadata.

**Models**:

- `Contract` — Contract metadata (name, display name, logo, ABI, source)
- `ContractAbi` — Reusable ABI definitions shared across contracts

**Key Logic**:

- `TxDecoder` — Decodes arbitrary transaction `data` using a registry of known ABIs
- Hardcoded ABIs for: MakerDAO, Aave, Compound, Sablier, Balancer, OpenZeppelin, Uniswap, etc.
- `get_db_tx_decoder()` and `get_safe_tx_decoder()` — Singleton decoders

**Endpoints**:

- `GET /api/v1/contracts/` — List contracts
- `GET /api/v1/contracts/{address}/` — Contract details

### 4.4 `tokens` — Token Registry & Metadata

**Purpose**: Manages ERC20/ERC721 token metadata, logos, and external token lists.

**Models**:

- `Token` — Token metadata (address, name, symbol, decimals, logo, spam/trusted flags, copy_price)
- `TokenNotValid` — Blacklist of invalid token addresses (avoid re-querying RPC)
- `TokenList` — External token list URLs for bulk import

**Key Logic**:

- `TokenManager.create_from_blockchain()` — Auto-discovers token info via RPC (ERC20.getInfo, ERC721.getInfo)
- `PoolTokenManager` — Fixes generic pool token names (Uniswap V2, Balancer) using Zerion adapter
- Logo storage on S3 or local filesystem with automatic resizing (256x256 PNG)

**External Clients**:

- `ZerionTokenAdapterClient` — Queries Zerion contracts on-chain for LP token metadata
- `BalancerTokenAdapterClient` — Queries Balancer contracts for pool token names

**Endpoints**:

- `GET /api/v1/tokens/` — List tokens
- `GET /api/v1/tokens/{address}/` — Token details

### 4.5 `safe_messages` — Off-chain Message Signing

**Purpose**: Supports off-chain message signing (EIP-191/EIP-712) for Safe accounts.

**Models**:

- `SafeMessage` — Signed message with hash and Safe address
- `SafeMessageConfirmation` — Owner signature for a message

**Endpoints**:

- `GET /api/v1/safes/{address}/messages/` — List messages
- `POST /api/v1/safes/{address}/messages/` — Create signed message
- `POST /api/v1/messages/{hash}/signatures/` — Add signature

### 4.6 `events` — Real-Time Event Bus

**Purpose**: Publishes state-change events to RabbitMQ for downstream consumers.

**Key Logic**:

- `QueueService` — Connection pool management for RabbitMQ (pika)
- `BrokerConnection` — Manages AMQP connections with fanout exchange
- `MockedQueueService` — No-op fallback when RabbitMQ is not configured

**Event Types Published**:

- `PENDING_MULTISIG_TRANSACTION` / `EXECUTED_MULTISIG_TRANSACTION` / `DELETED_MULTISIG_TRANSACTION`
- `NEW_CONFIRMATION` / `MODULE_TRANSACTION`
- `INCOMING_ETHER` / `OUTGOING_ETHER` / `INCOMING_TOKEN` / `OUTGOING_TOKEN`
- `SAFE_CREATED` / `MESSAGE_CREATED` / `MESSAGE_CONFIRMATION`
- `CHAIN_REORG` / `DELEGATE_CREATED_OR_UPDATED` / `DELEGATE_DELETED`

### 4.7 `analytics` — Analytics Endpoints (Optional)

**Purpose**: Provides analytical data about multisig transactions (enabled via feature flag).

**Endpoints**:

- `GET /api/v2/analytics/multisig-transactions/by-origin/` — Transaction breakdown by origin

---

## 5. Database Schema Analysis

### 5.1 Core Entity Relationships

```
EthereumBlock ◄──── EthereumTx ◄──── InternalTx ◄──── InternalTxDecoded
                        │                  │
                        │                  ├──── ModuleTransaction
                        │                  │
                        ▼                  ▼
                  MultisigTransaction   SafeStatus / SafeLastStatus
                        │
                        ▼
                  MultisigConfirmation

SafeContract ──── MonitoredAddress
     │
     └──── SafeContractDelegate

ERC20Transfer ──► EthereumTx    (via ethereum_tx FK)
ERC721Transfer ──► EthereumTx   (via ethereum_tx FK)

UserOperation ──► EthereumTx
     │
     └──── SafeOperation ──── SafeOperationConfirmation

Token (standalone)
Contract ──── ContractAbi
```

### 5.2 Key Fields and Custom Types

The service uses custom Django field types from `safe-eth-py`:


| Custom Field                 | PostgreSQL Type    | Rust Equivalent                       |
| ---------------------------- | ------------------ | ------------------------------------- |
| `EthereumAddressBinaryField` | `bytea` (20 bytes) | `[u8; 20]` / `alloy::Address`         |
| `Keccak256Field`             | `bytea` (32 bytes) | `[u8; 32]` / `alloy::B256`            |
| `Uint256Field`               | `numeric(80, 0)`   | `alloy::U256` / `ruint::Uint<256, 4>` |
| `HexV2Field`                 | `bytea`            | `Vec<u8>` / `Bytes`                   |
| `ArrayField` (addresses)     | `bytea[]`          | `Vec<Address>`                        |


### 5.3 Index Strategy

The schema is heavily indexed for performance:

- **GIN index** on `SafeLastStatus.owners` (PostgreSQL array search)
- **Composite indexes**: `(safe, nonce)`, `(sender, -nonce)`, `(safe, timestamp)`
- **Partial indexes**: `token_spam_idx` (WHERE spam=True), `token_trusted_idx` (WHERE trusted=True)
- **Unique constraints**: `(safe_operation, owner)`, `(safe_tx_hash, owner)` for confirmations

### 5.4 Migration Count by App


| App                   | Migrations | Complexity                               |
| --------------------- | ---------- | ---------------------------------------- |
| `history`             | 99         | Very High — schema evolved significantly |
| `tokens`              | 15         | Moderate                                 |
| `contracts`           | 13         | Moderate                                 |
| `safe_messages`       | 7          | Low                                      |
| `account_abstraction` | 6          | Low                                      |


---

## 6. API Layer Analysis

### 6.1 Framework & Patterns

- **Framework**: Django REST Framework 3.16
- **Serialization**: CamelCase JSON (via `djangorestframework-camel-case`)
- **Pagination**: `LimitOffsetPagination` (page_size=10)
- **Versioning**: Namespace-based (`v1`, `v2`)
- **Schema**: OpenAPI 3.1 via `drf-spectacular`
- **Authentication**: Session + Token auth (most endpoints are `AllowAny`)
- **Caching**: Redis-backed with `django-cache-memoize`, ETag/conditional GET headers

### 6.2 Key API Patterns to Replicate

1. **Ethereum signature validation**: All write endpoints (propose tx, add confirmation, create delegate) validate Ethereum signatures on-chain style. The `EthereumSignedMessageValidator` verifies that the signing address matches the provided signature.
2. **Safe state validation**: Before accepting a multisig transaction proposal, the API validates against the current Safe state (nonce, owners, threshold).
3. **Banned address filtering**: A hardcoded set of ~49 banned EOA addresses (from law enforcement) is checked on all write operations.
4. **Combined transaction views**: The "all transactions" endpoint merges three different model types (MultisigTransaction, ModuleTransaction, token transfers) into a unified timeline sorted by execution date, with complex pagination.
5. **ETag support**: Responses include ETags for conditional caching on client side.

---

## 7. Blockchain Indexing Engine

This is the most performance-critical part of the service and the primary candidate for Rust migration benefits.

### 7.1 Indexer Architecture

The indexing system follows this pipeline:

```
[Blockchain RPC] → [Find Relevant Elements] → [Process Elements] → [Store in DB] → [Django Signals] → [RabbitMQ Events]
```

**Base class**: `EthereumIndexer` provides:

- Adaptive block range management (auto-increase/decrease `block_process_limit` based on processing time)
- Two-phase scanning: "almost updated" addresses first (near chain head), then "not updated" addresses (catching up)
- Reorg protection via confirmation blocks
- Monitored address tracking with per-address block cursor

### 7.2 Indexer Types


| Indexer               | RPC Methods                                        | Data Stored                        | Network Type          |
| --------------------- | -------------------------------------------------- | ---------------------------------- | --------------------- |
| `InternalTxIndexer`   | `trace_filter`, `trace_block`, `trace_transaction` | `InternalTx`, `InternalTxDecoded`  | L1 (Ethereum mainnet) |
| `SafeEventsIndexer`   | `eth_getLogs` (Safe events)                        | `InternalTxDecoded` (from events)  | L2 networks           |
| `Erc20EventsIndexer`  | `eth_getLogs` (Transfer events)                    | `ERC20Transfer`, `ERC721Transfer`  | All networks          |
| `ProxyFactoryIndexer` | `eth_getLogs` (ProxyCreation)                      | `SafeContract`, `MonitoredAddress` | All networks          |


### 7.3 Transaction Processing State Machine

The `SafeTxProcessor` is a complex state machine that processes decoded transactions to update Safe state:

```
InternalTxDecoded → function_name dispatch:
  ├── "setup"                        → Create SafeContract + initial SafeLastStatus
  ├── "addOwnerWithThreshold"        → Add owner, update threshold
  ├── "removeOwner"                  → Remove owner, update threshold, clean confirmations
  ├── "swapOwner"                    → Replace owner, clean old owner's confirmations
  ├── "changeThreshold"              → Update threshold
  ├── "changeMasterCopy"             → Update implementation, invalidate queued txs if version breaks signatures
  ├── "setFallbackHandler"           → Update fallback handler
  ├── "setGuard"                     → Set/unset guard
  ├── "enableModule"                 → Add module to enabled list
  ├── "disableModule"                → Remove module from enabled list
  ├── "execTransaction"              → Record MultisigTransaction, parse signatures, increment nonce
  ├── "execTransactionFromModule"    → Record ModuleTransaction, detect 4337 UserOperations
  └── "approveHash"                  → Record on-chain hash approval
```

Each state change:

1. Updates `SafeLastStatus` (single row per Safe)
2. Via Django signal, creates a `SafeStatus` history entry
3. Via Django signal, publishes event to RabbitMQ

### 7.4 Reorg Detection

The `ReorgService` periodically:

1. Compares stored block hashes with current chain state
2. Detects the oldest reorged block
3. Rolls back all data newer than the reorg point
4. Publishes `CHAIN_REORG` event
5. Re-triggers indexing from the reorg point

### 7.5 Performance-Critical Code Paths

1. `**EthereumIndexer.start()**` — Main indexing loop. Processes blocks in adaptive-sized batches.
2. `**Erc20EventsIndexer.find_relevant_elements()**` — Queries `eth_getLogs` with up to 1,000 addresses per request.
3. `**IndexService.txs_create_or_update_from_tx_hashes()**` — Batch fetches transactions and receipts from RPC, bulk-inserts into DB.
4. `**SafeTxProcessor.process_decoded_transactions()**` — Processes batches of decoded txs within a single DB transaction.
5. `**BulkCreateSignalMixin.bulk_create_from_generator()**` — Memory-efficient bulk insert with signal firing.

---

## 8. Background Task System

### 8.1 Celery Configuration

- **Broker**: Redis (default) or RabbitMQ
- **Serializer**: JSON
- **Result backend**: Disabled (`CELERY_IGNORE_RESULT = True`)
- **Concurrency**: gevent-based workers
- **Priority**: Supports priorities 0-10

### 8.2 Task Queues


| Queue        | Tasks                                                 | Purpose               |
| ------------ | ----------------------------------------------------- | --------------------- |
| `default`    | General tasks                                         | Default fallback      |
| `indexing`   | `index_*_task`, `reindex_*_task`, `check_reorgs_task` | Blockchain indexing   |
| `processing` | `process_decoded_internal_txs_*_task`                 | State machine updates |
| `contracts`  | Contract metadata tasks, analytics                    | Contract data         |
| `tokens`     | `retry_get_metadata_task`, token tasks                | Token metadata        |


### 8.3 Distributed Locking

Tasks use Redis-based distributed locks (`only_one_running_task`) to ensure only one instance of each indexing task runs at a time. Lock timeout is 15 minutes by default.

### 8.4 Periodic Tasks (via Celery Beat)

Managed through `django-celery-beat` with database-backed schedule:

- Reorg checking (frequent)
- Reindexing last 2.5 hours (periodic safety net)
- Expired delegate cleanup
- Old untrusted transaction cleanup
- Sync status checking

---

## 9. External Integrations

### 9.1 Ethereum RPC

Two separate RPC endpoints configured:

- `**ETHEREUM_NODE_URL`** — Standard JSON-RPC for `eth_*` calls
- `**ETHEREUM_TRACING_NODE_URL**` — Trace-capable node for `trace_*` calls (L1 only)

### 9.2 ERC-4337 Bundler

- `**ETHEREUM_4337_BUNDLER_URL**` — Bundler RPC for account abstraction
- Supported entry points and Safe modules configured via env vars

### 9.3 S3/AWS

- Token logo storage via `django-s3-storage`
- Optional CloudFront CDN via `AWS_S3_PUBLIC_URL`

### 9.4 ENS (Ethereum Name Service)

- Subgraph integration for ENS resolution
- Configurable subgraph URL and API key

### 9.5 Slack

- `SLACK_API_WEBHOOK` for operational notifications

### 9.6 IPFS

- `IPFS_GATEWAY` for fetching NFT metadata from IPFS URIs

---

## 10. Dependency Mapping to Rust Ecosystem

### 10.1 Core Framework


| Python                | Purpose        | Rust Equivalent                         | Maturity           |
| --------------------- | -------------- | --------------------------------------- | ------------------ |
| Django 5.2            | Web framework  | **Axum** or Actix-web                   | Production-ready   |
| Django REST Framework | REST API       | Axum + serde + utoipa                   | Production-ready   |
| Gunicorn + gevent     | WSGI server    | Tokio runtime (built-in)                | Production-ready   |
| Celery 5.5            | Task queue     | **Tokio tasks** + Redis/RabbitMQ client | Custom impl needed |
| django-celery-beat    | Periodic tasks | **tokio-cron-scheduler** or custom      | Moderate           |


### 10.2 Database


| Python            | Purpose           | Rust Equivalent                         | Maturity         |
| ----------------- | ----------------- | --------------------------------------- | ---------------- |
| psycopg 3.2       | PostgreSQL driver | **sqlx** (async) or **diesel**          | Production-ready |
| Django ORM        | ORM               | **sqlx** (query-builder) or **sea-orm** | Production-ready |
| Django migrations | Schema migrations | **sqlx-migrate** or **refinery**        | Production-ready |


### 10.3 Blockchain


| Python           | Purpose               | Rust Equivalent                         | Maturity         |
| ---------------- | --------------------- | --------------------------------------- | ---------------- |
| web3.py 7.14     | Ethereum RPC          | **alloy** (successor to ethers-rs)      | Production-ready |
| safe-eth-py 7.14 | Safe protocol         | **Custom implementation** using alloy   | Needs building   |
| eth-abi          | ABI encoding/decoding | **alloy-sol-types** / **alloy-dyn-abi** | Production-ready |
| eth-typing       | Ethereum types        | **alloy-primitives**                    | Production-ready |


### 10.4 Serialization & API


| Python                         | Purpose        | Rust Equivalent                                     | Maturity         |
| ------------------------------ | -------------- | --------------------------------------------------- | ---------------- |
| djangorestframework-camel-case | JSON naming    | **serde** with `#[serde(rename_all = "camelCase")]` | Native support   |
| drf-spectacular                | OpenAPI schema | **utoipa**                                          | Production-ready |
| requests                       | HTTP client    | **reqwest**                                         | Production-ready |


### 10.5 Caching & Messaging


| Python               | Purpose       | Rust Equivalent                 | Maturity         |
| -------------------- | ------------- | ------------------------------- | ---------------- |
| redis 7.1            | Cache + locks | **redis-rs** (with deadpool)    | Production-ready |
| pika 1.3             | RabbitMQ      | **lapin**                       | Production-ready |
| django-cache-memoize | View caching  | Custom middleware with redis-rs | Easy to build    |


### 10.6 Storage & Media


| Python            | Purpose          | Rust Equivalent     | Maturity         |
| ----------------- | ---------------- | ------------------- | ---------------- |
| pillow            | Image processing | **image** crate     | Production-ready |
| boto3             | AWS S3           | **aws-sdk-s3**      | Production-ready |
| django-s3-storage | S3 file backend  | aws-sdk-s3 directly | Production-ready |


---

## 11. Migration Strategy

### 11.1 Approach: Strangler Fig Pattern

**Do NOT rewrite everything at once.** Use the Strangler Fig pattern to gradually replace components:

```
Phase 1: Shared Database     Phase 2: Replace Workers    Phase 3: Replace API     Phase 4: Full Rust
┌─────────────────────┐     ┌──────────────────────┐    ┌──────────────────┐    ┌──────────────────┐
│ Django API (kept)    │     │ Django API (kept)     │    │ Rust API         │    │ Rust API         │
│                     │     │                      │    │                  │    │                  │
│ Celery Workers      │     │ Rust Indexer Workers  │    │ Rust Workers     │    │ Rust Workers     │
│ (kept)              │     │                      │    │                  │    │                  │
│                     │     │                      │    │                  │    │                  │
│ ┌─────────────────┐ │     │ ┌──────────────────┐ │    │ ┌──────────────┐ │    │ ┌──────────────┐ │
│ │ PostgreSQL      │ │     │ │ PostgreSQL       │ │    │ │ PostgreSQL   │ │    │ │ PostgreSQL   │ │
│ │ (shared)        │ │     │ │ (shared)         │ │    │ │ (shared)     │ │    │ │ (owned)      │ │
│ └─────────────────┘ │     │ └──────────────────┘ │    │ └──────────────┘ │    │ └──────────────┘ │
└─────────────────────┘     └──────────────────────┘    └──────────────────┘    └──────────────────┘
```

### 11.2 Why This Order?

1. **Indexers first** — Highest performance gain. The indexing workers are CPU/IO-bound and process millions of events. Rust's async runtime and zero-copy deserialization provide the most value here.
2. **API second** — Large surface area but mostly serialization/deserialization. Benefits from Rust's speed but is less critical than indexing.
3. **Shared database throughout** — The PostgreSQL schema is the contract between components. Both Python and Rust can read/write to the same database during migration.

---

## 12. Risk Assessment

### 12.1 High Risk Areas


| Risk                          | Impact                                                    | Mitigation                                                                                  |
| ----------------------------- | --------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| **Safe protocol correctness** | Critical — incorrect state = lost funds                   | Extensive property-based testing, run Rust & Python in parallel for months, compare outputs |
| **Reorg handling**            | High — data corruption on reorgs                          | Port the exact same algorithm, add integration tests with simulated reorgs                  |
| **Signature validation**      | Critical — accepting invalid signatures = security breach | Use battle-tested alloy signature verification, fuzzing against Python implementation       |
| **99 history migrations**     | High — complex schema evolution                           | Use existing PostgreSQL schema as-is, define Rust types against final schema                |
| **safe-eth-py dependency**    | High — deep integration with Safe protocol                | Must reimplement core Safe primitives (SafeTx hash computation, signature parsing) in Rust  |


### 12.2 Medium Risk Areas


| Risk                    | Impact                                         | Mitigation                                                                             |
| ----------------------- | ---------------------------------------------- | -------------------------------------------------------------------------------------- |
| Django signal system    | Moderate — event dispatch depends on ORM hooks | Replace with explicit event emission in Rust service layer                             |
| CamelCase serialization | Low — API compatibility                        | serde rename_all handles this natively                                                 |
| Celery task locking     | Moderate — distributed coordination            | Reimplement with Redis SETNX in Rust                                                   |
| Admin interface         | Low — operational tool                         | Keep Django admin as a separate lightweight service or replace with a Rust admin panel |


### 12.3 Low Risk Areas


| Risk                    | Impact | Mitigation                              |
| ----------------------- | ------ | --------------------------------------- |
| Token metadata fetching | Low    | Straightforward HTTP client + RPC calls |
| ABI decoding            | Low    | alloy-dyn-abi is well-tested            |
| S3 storage              | Low    | aws-sdk-s3 is mature                    |
| RabbitMQ events         | Low    | lapin is mature                         |


---

## 13. Recommended Rust Architecture

### 13.1 Project Structure

```
safe-transaction-service-rs/
├── Cargo.toml                    # Workspace root
├── crates/
│   ├── api/                      # Axum REST API server
│   │   ├── src/
│   │   │   ├── main.rs
│   │   │   ├── routes/           # Route handlers (grouped by domain)
│   │   │   │   ├── safes.rs
│   │   │   │   ├── transactions.rs
│   │   │   │   ├── delegates.rs
│   │   │   │   ├── tokens.rs
│   │   │   │   ├── contracts.rs
│   │   │   │   ├── messages.rs
│   │   │   │   └── account_abstraction.rs
│   │   │   ├── dto/              # Request/Response types (serde)
│   │   │   ├── middleware/       # Logging, CORS, auth
│   │   │   ├── error.rs
│   │   │   └── pagination.rs
│   │   └── Cargo.toml
│   │
│   ├── indexer/                  # Blockchain indexing workers
│   │   ├── src/
│   │   │   ├── main.rs           # Tokio runtime + task spawning
│   │   │   ├── ethereum_indexer.rs  # Base indexer trait
│   │   │   ├── internal_tx_indexer.rs
│   │   │   ├── safe_events_indexer.rs
│   │   │   ├── erc20_events_indexer.rs
│   │   │   ├── proxy_factory_indexer.rs
│   │   │   ├── tx_processor.rs   # Safe state machine
│   │   │   ├── reorg.rs          # Reorg detection + recovery
│   │   │   └── scheduler.rs     # Periodic task scheduling
│   │   └── Cargo.toml
│   │
│   ├── domain/                   # Core domain types and logic
│   │   ├── src/
│   │   │   ├── models/           # Database models (sqlx FromRow)
│   │   │   │   ├── ethereum.rs   # EthereumBlock, EthereumTx
│   │   │   │   ├── safe.rs       # SafeContract, SafeStatus, SafeLastStatus
│   │   │   │   ├── transaction.rs # MultisigTransaction, ModuleTransaction
│   │   │   │   ├── transfer.rs   # ERC20Transfer, ERC721Transfer
│   │   │   │   ├── token.rs      # Token, TokenList
│   │   │   │   ├── contract.rs   # Contract, ContractAbi
│   │   │   │   ├── message.rs    # SafeMessage, SafeMessageConfirmation
│   │   │   │   └── account_abstraction.rs
│   │   │   ├── repositories/     # Database access layer
│   │   │   ├── services/         # Business logic
│   │   │   │   ├── index_service.rs
│   │   │   │   ├── transaction_service.rs
│   │   │   │   ├── balance_service.rs
│   │   │   │   ├── safe_service.rs
│   │   │   │   └── collectibles_service.rs
│   │   │   └── events.rs         # Domain events
│   │   └── Cargo.toml
│   │
│   ├── safe-protocol/            # Safe-specific protocol logic
│   │   ├── src/
│   │   │   ├── safe_tx.rs        # SafeTx hash computation
│   │   │   ├── signatures.rs     # Signature parsing & validation
│   │   │   ├── safe_operation.rs # ERC-4337 SafeOperation
│   │   │   └── constants.rs      # Contract addresses, ABIs
│   │   └── Cargo.toml
│   │
│   ├── ethereum/                 # Ethereum client wrapper
│   │   ├── src/
│   │   │   ├── client.rs         # RPC client (alloy provider)
│   │   │   ├── tracing.rs        # trace_filter, trace_block
│   │   │   ├── events.rs         # eth_getLogs wrapper
│   │   │   └── types.rs          # Custom type conversions
│   │   └── Cargo.toml
│   │
│   ├── events/                   # Event bus (RabbitMQ)
│   │   ├── src/
│   │   │   ├── queue_service.rs
│   │   │   ├── event_types.rs
│   │   │   └── publisher.rs
│   │   └── Cargo.toml
│   │
│   └── tx-decoder/               # ABI transaction decoder
│       ├── src/
│       │   ├── decoder.rs
│       │   └── abis/             # Known ABI definitions
│       └── Cargo.toml
│
├── migrations/                   # SQL migrations (refinery or sqlx)
├── docker/
├── config/                       # Configuration (TOML/env)
└── tests/                        # Integration tests
```

### 13.2 Key Crate Dependencies

```toml
# Cargo.toml (workspace)
[workspace.dependencies]
# Async runtime
tokio = { version = "1", features = ["full"] }

# Web framework
axum = "0.8"
tower = "0.5"
tower-http = { version = "0.6", features = ["cors", "trace", "compression-gzip"] }

# Serialization
serde = { version = "1", features = ["derive"] }
serde_json = "1"

# Database
sqlx = { version = "0.8", features = ["runtime-tokio", "postgres", "chrono", "uuid", "bigdecimal"] }

# Blockchain
alloy = { version = "0.12", features = ["full"] }

# Caching & messaging
redis = { version = "0.27", features = ["tokio-comp", "connection-manager"] }
lapin = "2"  # RabbitMQ

# HTTP client
reqwest = { version = "0.12", features = ["json"] }

# OpenAPI
utoipa = { version = "5", features = ["axum_extras"] }
utoipa-swagger-ui = { version = "8", features = ["axum"] }

# AWS
aws-sdk-s3 = "1"

# Image processing
image = "0.25"

# Logging & tracing
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter", "json"] }

# Configuration
config = "0.14"

# Crypto
k256 = "0.13"  # secp256k1 for Ethereum signatures
```

### 13.3 Key Architecture Decisions

1. **Use alloy instead of ethers-rs** — alloy is the successor, actively maintained, and has better type safety.
2. **Use sqlx (not Diesel)** — sqlx compiles SQL at build time against the actual database, catching errors early. It maps well to the existing raw SQL patterns in the Python code. It also supports async natively.
3. **Use Axum (not Actix-web)** — Axum is built on tokio/tower, composable, and has the largest ecosystem. Its extractor pattern maps well to DRF's serializer pattern.
4. **Replace Celery with native tokio tasks** — The Celery task model (delayed tasks, retries, priorities) can be replicated with:
  - `tokio::spawn` for background processing
  - Redis or RabbitMQ for task dispatch
  - `tokio-cron-scheduler` for periodic tasks
  - Redis `SETNX` for distributed locks
5. **Keep the same database schema** — Do NOT change the PostgreSQL schema during migration. This enables parallel running of Python and Rust services.
6. **Replace Django signals with explicit events** — Instead of implicit post_save signals, use explicit domain events emitted from service methods. This makes the event flow traceable and testable.

---

## 14. Phased Migration Plan

> **Current status**: Phases 0–6 complete. See `IMPLEMENTATION_STATUS.md` for the full living status document.

### Phase 0: Foundation ✅ DONE — commit `576a106d`

- Initialize Cargo workspace with crate structure (`common`, `safe-protocol`, `indexer`, `api`, `worker`)
- Define all domain types matching PostgreSQL schema (16 sqlx `FromRow` models)
- Set up database connection pooling (sqlx PgPool, configurable min/max/timeout)
- Implement Ethereum JSON-RPC client (alloy-primitives; raw reqwest, NOT full alloy umbrella)
- Port Safe protocol primitives (EIP-712, signature parsing, state machine, version handling)
- Set up CI/CD — **still missing** (GitHub Actions)
- Write comprehensive tests — 62 safe-protocol tests, golden-value EIP-712 cross-validation

### Phase 1 (original) → Phases 1–6 in practice ✅ DONE

The original Phase 1 "Indexer Migration" scope was implemented across multiple project phases:

**Indexing (Phase 3 + 6)**

- Port `EthereumIndexer` base trait + `BlockRangeConfig` (adaptive block scanning)
- Port `Erc20EventsIndexer` — `eth_getLogs` Transfer events, Safe filter, indexing status tracking
- Port `SafeEventsIndexer` — L2 event mode (SafeSetup, owner changes, threshold, modules, guards)
- Port `InternalTxIndexer` — **L1 tracing mode (`trace_filter`) NOT yet implemented**
- Port `ProxyFactoryIndexer` — v1.1.1/1.3.0/1.4.1 standard + zkSync event variant
- Port `SafeTxProcessor` state machine — 100% compatible, validated against Python test vectors
- Port `ReorgService` — hash comparison + cascade recovery via PostgreSQL DELETE CASCADE
- Implement distributed Redis locking — **NOT yet implemented** (risk: double-processing in multi-instance deployments)
- Implement periodic task scheduling — apalis 0.7 CronStream (15s/60s/hourly crons)
- Port RabbitMQ event publishing — `lapin` crate, 14 `SafeEvent` variants, no-op when disabled

**API (Phase 4)**

- Set up Axum server with middleware skeleton
- Port 15 v1 REST endpoints (safes, multisig txs, confirmations, transfers, delegates, owners, modules, about)
- Implement Ethereum signature validation (ECDSA recovery via alloy-primitives)
- Port camelCase JSON serialization (`serde(rename_all = "camelCase")`)
- Implement LimitOffset pagination with next/previous URLs
- Port ETag/conditional caching — **NOT yet implemented**
- Set up OpenAPI schema (utoipa) — **NOT yet implemented**
- CORS + request logging middleware — **NOT yet implemented** (placeholder only)

**Validation**: Creator Testnet Safe `0x41675c099f32341bf84bfc5382af534df5c7461a` successfully indexed end-to-end. 317 tests pass (0 failures).

### Phase 7: Supporting Services (next up)

**Goal**: Complete API surface parity with Python service for production deployments.

#### 7A — Safe Messages (Medium, 1–2 weeks)

- `SafeMessage` + `SafeMessageConfirmation` models and repository
- 4 API endpoints: `GET/POST /safes/{addr}/messages/`, `GET/PUT /messages/{hash}/`
- EIP-712 typed data hashing for arbitrary message payloads
- Signature aggregation

#### 7B — Token Metadata (Medium, 1–2 weeks)

- `Token` model and repository
- Token metadata fetcher via `eth_call` (name/symbol/decimals)
- `GET /api/v1/tokens/` and `GET /api/v1/tokens/{addr}/` endpoints
- Enrich transfer responses with token name/symbol/decimals

#### 7C — Balance & Collectibles (Low-Medium, 1 week)

- `eth_call` client for `balanceOf` / `ownerOf` queries
- `GET /api/v1/safes/{addr}/balances/` (ETH + ERC20)
- `GET /api/v1/safes/{addr}/collectibles/` (ERC721/ERC1155)

#### 7D — InternalTxIndexer for L1 (High, 2–3 weeks)

- `trace_filter` / `trace_block` RPC methods in provider
- `InternalTxIndexer` — process trace results into `InternalTx` rows
- Toggle via `ETHEREUM_TRACING_NODE_URL` (when set → tracing mode; otherwise L2 event mode)
- **Blockers**: Requires OpenEthereum-compatible node for `trace_*` APIs

#### 7E — Distributed Locking (Low, 1–3 days)

- `DistributedLock::acquire(key, ttl)` using Redis `SET NX PX`
- Wrap indexing jobs to prevent double-processing in multi-instance deployments

### Phase 8: Production Hardening

- Dockerfile — multi-stage build for `api` and `worker` binaries (rust:1.87 → debian:bookworm-slim)
- `docker-compose.prod.yml` — api + worker + postgres + redis services
- GitHub Actions CI — `cargo test --workspace`, `cargo clippy`, `cargo fmt --check`
- CORS middleware — configurable origin allowlist
- Request logging middleware — method, path, status, latency
- OpenAPI + Swagger UI (`utoipa` + `utoipa-swagger-ui`)
- ETag / `If-None-Match` caching for GET endpoints
- Health/readiness probes that verify DB + Redis connectivity (current `/check/` is naive)
- Prometheus metrics — request counts, indexing lag, reorg events
- Load testing against Python reference (ApacheBench / k6)
- Gradual traffic migration (canary: route 5% → 50% → 100%)
- Runbook: deployment, migration, rollback procedures

### Phase 9: Optional — Account Abstraction / ERC-4337

- UserOperation indexing (EntryPoint contract events)
- AA-specific API endpoints (`/api/v1/account-abstraction/…`)
- Low priority unless required for a specific chain deployment

---

## Appendix A: Environment Variables Reference

The service uses ~80+ environment variables. Key categories:


| Category           | Examples                                                                 | Count |
| ------------------ | ------------------------------------------------------------------------ | ----- |
| Database           | `DATABASE_URL`, `DB_MAX_CONNS`, `DB_STATEMENT_TIMEOUT`                   | ~8    |
| Redis              | `REDIS_URL`, `REDIS_TIMEOUT_SECONDS`, `REDIS_POOL_MAX_CONNECTIONS`       | ~4    |
| Celery             | `CELERY_BROKER_URL`, `CELERY_TASK_LOCK_TIMEOUT`, various broker settings | ~10   |
| Ethereum RPC       | `ETHEREUM_NODE_URL`, `ETHEREUM_TRACING_NODE_URL`                         | ~2    |
| ERC-4337           | `ETHEREUM_4337_BUNDLER_URL`, entry points, modules                       | ~3    |
| Indexing (tracing) | `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT*`, trace settings                  | ~7    |
| Indexing (events)  | `ETH_EVENTS_BLOCK_PROCESS_LIMIT*`, `ETH_L2_NETWORK`, `ETH_REORG_BLOCKS`  | ~10   |
| Tokens             | `TOKENS_LOGO_BASE_URI`, `TOKENS_ERC20_GET_BALANCES_BATCH`                | ~4    |
| AWS/S3             | `AWS_ACCESS_KEY_ID`, `AWS_S3_BUCKET_NAME`, `AWS_S3_PUBLIC_URL`           | ~4    |
| Events             | `EVENTS_QUEUE_URL`, `EVENTS_QUEUE_EXCHANGE_NAME`                         | ~3    |
| ENS                | `ENS_SUBGRAPH_URL`, `ENS_SUBGRAPH_API_KEY`                               | ~3    |
| Feature flags      | `ENABLE_ANALYTICS`, `ETH_L2_NETWORK`, `DISABLE_SERVICE_EVENTS`           | ~5    |
| Logging            | Various `*_LOG_LEVEL` settings                                           | ~10   |


## Appendix B: Docker Services


| Service                   | Image              | Purpose                                      |
| ------------------------- | ------------------ | -------------------------------------------- |
| `nginx`                   | nginx:alpine       | Reverse proxy                                |
| `redis`                   | redis:alpine       | Cache + Celery broker                        |
| `rabbitmq`                | rabbitmq:alpine    | Event fanout                                 |
| `db`                      | postgres:16-alpine | Primary database                             |
| `web`                     | Custom Dockerfile  | Django API server                            |
| `indexer-worker`          | Custom Dockerfile  | Celery worker (indexing + processing queues) |
| `contracts-tokens-worker` | Custom Dockerfile  | Celery worker (contracts + tokens queues)    |
| `scheduler`               | Custom Dockerfile  | Celery Beat scheduler                        |
| `flower`                  | Custom Dockerfile  | Celery monitoring UI                         |


## Appendix C: Critical safe-eth-py Functions to Reimplement

These functions from the `safe-eth-py` library are deeply integrated and must be reimplemented in Rust:

1. `**SafeTx`** — Computes `safe_tx_hash` using EIP-712 typed data hashing. Chain ID handling differs between Safe versions.
2. `**SafeSignature.parse_signature()**` — Parses concatenated signatures into individual signature objects (EOA, contract, approved hash, EIP-1271).
3. `**EthereumClient**` — Batch RPC calls, `get_blocks()`, `get_transactions()`, `get_transaction_receipts()`, `get_logs()`.
4. `**EthereumClient.tracing**` — `trace_filter()`, `trace_block()`, `trace_transaction()`, `get_previous_trace()`.
5. `**SafeInfo**` — Reads Safe state from blockchain (owners, threshold, nonce, version, modules, guard, fallback handler).
6. `**ERC20/ERC721 info**` — Token metadata from blockchain (name, symbol, decimals).
7. **Custom Django model fields** — `EthereumAddressBinaryField`, `Keccak256Field`, `Uint256Field` must map to proper Rust types with sqlx support.

---

*Analysis generated on 2026-03-03. Based on commit at HEAD of safe-global/safe-transaction-service.*