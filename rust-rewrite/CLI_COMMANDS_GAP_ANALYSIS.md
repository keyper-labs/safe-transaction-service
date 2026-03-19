# Django Management Commands vs Rust CLI — Gap Analysis

Updated: 2026-03-19

## Overview

The Django Safe Transaction Service has **18 management commands** spread across 4 apps.
The Rust worker binary exposes CLI subcommands via `--flag` arguments.

| Status | Count | Description |
|--------|-------|-------------|
| Migrated | 10 | Fully functional Rust equivalent exists |
| Rust-only | 1 | `--backfill-ethereum-tx` (no Django equivalent) |
| Partial | 1 | `fix_ethereum_txs` partially covered by `--backfill-ethereum-tx` |
| Not Migrated | 7 | No Rust equivalent yet |
| **Total** | **18 + 1** | |

---

## Migrated Commands (10 / 18)

| # | Django Command | Rust Equivalent | Parity Notes |
|---|----------------|-----------------|--------------|
| 1 | `reindex_master_copies` | `--reindex-master-copies --from-block N` | Missing `--addresses` filter |
| 2 | `reindex_erc20` | `--reindex-erc20 --from-block N` | Missing `--addresses` filter |
| 3 | `process_txs_again` | `--reprocess-safes [--safe 0xABC...]` | Missing `--decode` flag |
| 4 | `check_chainid_matches` | `--check-chainid` | Full parity |
| 5 | `setup_service` | `--setup-service [--config-file path.json]` | Full parity (Celery tasks N/A — Rust uses apalis-cron) |
| 6 | `check_index_problems` | `--check-index-problems [--fix] [--batch-size N]` | Missing auto-reindex from first issue block |
| 7 | `validate_tx_integrity` | `--validate-tx-integrity` | Full parity — EIP-712 hash recomputation + ECDSA signature recovery |
| 8 | `bind_confirmations` | `--bind-confirmations` | Full parity — single SQL UPDATE |
| 9 | `add_token` | `--add-token 0xABC [0xDEF...]` | Full parity — fetches ERC20 metadata via `eth_call` |
| 10 | `export_multisig_tx_data` | `--export-multisig-tx [--file path.csv]` | Full parity |

### Rust-Only Command

| # | Rust Command | What It Does |
|---|-------------|--------------|
| 1 | `--backfill-ethereum-tx [--batch-size N] [--from-block N] [--safe 0xABC...]` | Enriches stub `EthereumTx` rows with full RPC data. Partially covers Django's `fix_ethereum_txs` and `fix_ethereum_logs`. |

### Partial Feature Gaps on Migrated Commands

| Rust Command | Missing Feature | Priority |
|---|---|---|
| `--reindex-master-copies` | `--addresses` filter — reindex specific Safes, auto-detect creation block | MEDIUM |
| `--reindex-erc20` | `--addresses` filter | MEDIUM |
| `--reprocess-safes` | `--decode` flag — re-decode InternalTx before reprocessing | LOW |
| `--check-index-problems` | `--dont-reindex` / auto-reindex from first issue block | LOW |

---

## Not Migrated (7 / 18)

| # | Django Command | App | What It Does | Priority | Blocker / Notes |
|---|----------------|-----|--------------|----------|-----------------|
| 1 | `decode_txs_again` | history | Re-decodes all `InternalTx` using current ABI set | LOW | ABI fetcher (BUG-23) is deprecated. Only useful if new ABIs are manually added. |
| 2 | `index_erc20` | history | Per-Safe targeted ERC20/721 re-sync | MEDIUM | Needs indexer support for per-address scanning |
| 3 | `setup_safe_contracts` | contracts | Seeds `contracts_contract` with Safe deployment metadata (names, `trusted_for_delegate_call`) | MEDIUM | Needs safe-deployments registry data |
| 4 | `fix_ethereum_logs` | history | Backfills missing `address` in EthereumTx logs | LOW | Mostly covered by `--backfill-ethereum-tx` |
| 5 | `fix_ethereum_txs` | history | Backfills EIP-1559 fields on old txs | LOW | Already covered by `--backfill-ethereum-tx` |
| 6 | `send_slack_notification` | history | Sends startup Slack webhook | LOW | Better handled by K8s alerting |
| 7 | `reindex_4337` | acct_abstraction | Reindexes ERC-4337 UserOperations | LOW | Blocked — 4337 module not in Rust yet |
| 8 | `update_tokens_from_coinmarketcap` | tokens | Imports token metadata from CoinMarketCap API | LOW | Low value for chain-specific deployments |

---

## Command Summary Table

| Django Command | App | Rust Status | Rust Flag | Admin API | Priority |
|---|---|---|---|---|---|
| `check_chainid_matches` | history | **MIGRATED** | `--check-chainid` | `POST /admin/jobs/check-chainid` | — |
| `check_index_problems` | history | **MIGRATED** | `--check-index-problems` | `POST /admin/jobs/check-index-problems` | — |
| `setup_service` | history | **MIGRATED** | `--setup-service` | `GET /admin/jobs/setup-status` | — |
| `reindex_master_copies` | history | **MIGRATED** | `--reindex-master-copies` | `POST /admin/jobs/reindex-safe-events` | — |
| `reindex_erc20` | history | **MIGRATED** | `--reindex-erc20` | `POST /admin/jobs/reindex-erc20` | — |
| `process_txs_again` | history | **MIGRATED** | `--reprocess-safes` | `POST /admin/jobs/reprocess-safes` | — |
| `validate_tx_integrity` | history | **MIGRATED** | `--validate-tx-integrity` | — | — |
| `bind_confirmations` | history | **MIGRATED** | `--bind-confirmations` | — | — |
| `add_token` | tokens | **MIGRATED** | `--add-token 0xABC...` | `POST /admin/tokens` | — |
| `export_multisig_tx_data` | history | **MIGRATED** | `--export-multisig-tx` | — | — |
| — (Rust-only) | history | **MIGRATED** | `--backfill-ethereum-tx` | `POST /admin/jobs/backfill-ethereum-tx` | — |
| `decode_txs_again` | history | NOT MIGRATED | — | — | LOW |
| `index_erc20` | history | NOT MIGRATED | — | — | MEDIUM |
| `setup_safe_contracts` | contracts | NOT MIGRATED | — | — | MEDIUM |
| `fix_ethereum_logs` | history | NOT MIGRATED | — | — | LOW |
| `fix_ethereum_txs` | history | PARTIAL | `--backfill-ethereum-tx` | `POST /admin/jobs/backfill-ethereum-tx` | LOW |
| `send_slack_notification` | history | NOT MIGRATED | — | — | LOW |
| `reindex_4337` | acct_abstraction | NOT MIGRATED | — | — | LOW |
| `update_tokens_from_coinmarketcap` | tokens | NOT MIGRATED | — | — | LOW |

---

## CLI Usage Reference

```bash
# ── Worker mode ─────────────────────────────────────────────────────────
worker                                              # normal indexing + periodic jobs

# ── Indexing controls ───────────────────────────────────────────────────
worker --reindex-master-copies --from-block 12345   # rescan Safe deployments
worker --reindex-erc20 --from-block 12345           # rescan ERC20/721 transfers
worker --reprocess-safes                            # reset + reprocess ALL Safes
worker --reprocess-safes --safe 0xABC --safe 0xDEF  # reset specific Safes only
worker --backfill-ethereum-tx                       # enrich stub tx rows from RPC
worker --backfill-ethereum-tx --batch-size 500 --from-block 1000 --safe 0xABC

# ── Setup & validation ─────────────────────────────────────────────────
worker --check-chainid                              # verify RPC chain ID matches DB
worker --setup-service                              # auto-detect canonical Safe contracts
worker --setup-service --config-file deploy.json    # seed from JSON config

# ── Diagnostics ─────────────────────────────────────────────────────────
worker --check-index-problems                       # dry-run nonce check
worker --check-index-problems --fix                 # fix mismatches
worker --check-index-problems --fix --batch-size 1000 --report-rpc-failures
worker --validate-tx-integrity                      # verify pending tx hashes + sigs

# ── Data management ─────────────────────────────────────────────────────
worker --bind-confirmations                         # link orphaned confirmations
worker --add-token 0xABC...                         # add + trust token from chain
worker --add-token 0xABC... 0xDEF...                # batch add multiple tokens
worker --export-multisig-tx                         # export to result.csv
worker --export-multisig-tx --file /tmp/export.csv  # custom output path
```

### Config File Format (`--setup-service --config-file`)

```json
{
  "master_copies": [
    {
      "address": "0x29fcB43b46531BcA003ddC8FCB67FFE91900C762",
      "initial_block_number": 4519792,
      "version": "1.4.1+L2",
      "l2": true
    }
  ],
  "proxy_factories": [
    {
      "address": "0x4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67",
      "initial_block_number": 4519780
    }
  ]
}
```

---

## Test Coverage

77 integration tests in `worker/tests/test_services.rs` cover all CLI commands.
Requires Docker services (PostgreSQL, Redis, RabbitMQ) via `docker-compose.test.yml`.

```bash
# Start test infrastructure
cd rust-rewrite
docker compose -f docker-compose.test.yml up -d

# Run full test suite
DATABASE_URL=postgres://postgres:postgres@localhost:5435/safe_tx_test \
REDIS_URL=redis://localhost:6381 \
ETHEREUM_NODE_URL=<rpc_url> \
cargo test -p worker --test test_services -- --include-ignored --test-threads=1

# Tear down
docker compose -f docker-compose.test.yml down -v
```

| Command Module | Tests | What's Verified |
|---|---|---|
| `check_chainid` | 4 | first-run insert, match, mismatch error, idempotent |
| `setup_service` | 6 | config file, idempotent, no-regress, auto-detect RPC, non-L2 mode, version/l2 fields |
| `check_index_problems` | 4 | empty DB, nonce mismatch, fix cleanup, L2 skips nonce=0 |
| `bind_confirmations` | 4 | links orphaned, empty DB, no-match stays orphaned, multiple for same tx |
| `add_token` | 4 | RPC insert, idempotent trusted, invalid address, batch |
| `export_multisig_tx` | 4 | empty DB, writes CSV, excludes empty origin, line count |
| `validate_tx_integrity` | 3 | empty DB, hash mismatch, skips executed txs |
| CLI parsing | 8 | arg parsing for all commands |
| Other (jobs, indexing) | 40 | reindex, reprocess, analytics, delegates, tokens, reorg |

---

## Recommended Next Steps

1. **`--addresses` filter** on `--reindex-master-copies` and `--reindex-erc20` — highest operational value for targeted reindexing without full rescan
2. **`index_erc20`** — per-Safe ERC20 re-sync (needs indexer per-address scanning support)
3. **`setup_safe_contracts`** — contract metadata seeding for ABI display and delegate call validation
