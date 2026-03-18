# Django Management Commands vs Rust CLI — Gap Analysis

Generated: 2026-03-18

## Overview

The Django Safe Transaction Service has **18 management commands** spread across 4 apps.
The Rust worker binary exposes CLI subcommands via `--flag` arguments.

| Status | Count | Description |
|--------|-------|-------------|
| Migrated | 10 | Fully functional Rust equivalent exists |
| Partial | 1 | `fix_ethereum_txs` partially covered by `--backfill-ethereum-tx` |
| Not Migrated | 7 | No Rust equivalent yet |
| **Total** | **18** | |

---

## Migrated Commands (6 / 18)

| # | Django Command | Rust Equivalent | Notes |
|---|----------------|-----------------|-------|
| 1 | `reindex_master_copies` | `worker --reindex-master-copies --from-block N` | Missing `--addresses` filter (Django can reindex specific addresses and auto-detect their creation block) |
| 2 | `reindex_erc20` | `worker --reindex-erc20 --from-block N` | Missing `--addresses` filter and `--block-process-limit` |
| 3 | `process_txs_again` | `worker --reprocess-safes [--safe 0xABC...]` | Per-safe filtering supported. Missing `--decode` flag (Django re-decodes before reprocessing) |
| 4 | `check_chainid_matches` | `worker --check-chainid` | Full parity. Validates RPC `eth_chainId` against `history_chain` table. Inserts on first run, errors on mismatch. |
| 5 | `setup_service` | `worker --setup-service [--config-file path.json]` | Seeds SafeMasterCopy + ProxyFactory via canonical address auto-detection (`eth_getCode`) or JSON config file. Initializes ERC20 indexing status. Does **not** manage Celery periodic tasks (Rust uses apalis-cron with hardcoded schedules). |
| 6 | `check_index_problems` | `worker --check-index-problems [--fix] [--batch-size N]` | Batch-calls `nonce()` on-chain, compares with stored nonce, reports mismatches. `--fix` reprocesses affected Safes. Missing `--dont-reindex` (Django also triggers master copy reindexing from the first issue block). |

### Partial Migration Gaps

These are feature gaps within already-migrated commands:

| Rust Command | Missing Feature | Priority |
|---|---|---|
| `--reindex-master-copies` | `--addresses 0xABC` filter — Django can reindex specific Safe addresses and auto-detect their creation block | MEDIUM |
| `--reindex-erc20` | `--addresses 0xABC` filter | MEDIUM |
| `--reprocess-safes` | `--decode` flag — Django can re-decode InternalTx records before reprocessing | LOW |
| `--check-index-problems` | `--dont-reindex` / auto-reindex from first issue block — Django calls `reindex_master_copies` for affected addresses | LOW |

---

## Not Migrated (12 / 18)

### HIGH Priority — Operational

| # | Django Command | App | What It Does | Why It Matters |
|---|----------------|-----|--------------|----------------|
| 1 | `decode_txs_again` | history | Re-decodes all `InternalTx` records using the current ABI set | Needed after adding new ABIs (BUG-23: ABI fetcher). Without this, historical transactions decoded before a new ABI was added cannot be retroactively decoded. |
| 2 | `validate_tx_integrity` | history | Validates `safe_tx_hash` calculation and signature ownership for pending `MultisigTransaction` records | Audit/debugging tool for detecting corrupted or malicious transaction proposals. |

### MEDIUM Priority — Data Management

| # | Django Command | App | What It Does | Why It Matters |
|---|----------------|-----|--------------|----------------|
| 3 | `bind_confirmations` | history | Links orphaned `MultisigConfirmation` records to their `MultisigTransaction` by matching `safe_tx_hash` | Data repair for confirmations that arrived before their parent transaction was indexed. |
| 4 | `index_erc20` | history | Forces ERC20/721 event indexing for specific out-of-sync Safes | Targeted re-sync when a specific Safe's token transfers are stale, without resetting the global ERC20 cursor. |
| 5 | `add_token` | tokens | Adds a token address and marks it as trusted (fetches ERC20/721 metadata from chain) | Token management — currently must be done via direct DB insert. |
| 6 | `setup_safe_contracts` | contracts | Creates/updates `Contract` records for known Safe deployments (ABI metadata, display names, logos) | Contract metadata for ABI decoding and admin display. Separate from `setup_service` which seeds indexer addresses. |

### LOW Priority — One-Time Fixes / External Integrations

| # | Django Command | App | What It Does | Why It Matters |
|---|----------------|-----|--------------|----------------|
| 7 | `fix_ethereum_logs` | history | Backfills missing `address` field in `EthereumTx` log entries | One-time fix for legacy data. Not needed for fresh Rust deployments. |
| 8 | `fix_ethereum_txs` | history | Backfills EIP-1559 fields (`maxFeePerGas`, `type`) on old transaction records | One-time fix for legacy data. Partially covered by `--backfill-ethereum-tx`. |
| 9 | `export_multisig_tx_data` | history | Exports `MultisigTransaction` data to a pipe-delimited CSV | Reporting tool. Can be done via direct SQL. |
| 10 | `send_slack_notification` | history | Sends startup notification to a Slack webhook | Nice-to-have. Better handled by K8s-native alerting (liveness probes, etc.). |
| 11 | `reindex_4337` | account_abstraction | Reindexes ERC-4337 UserOperations | Only relevant when 4337 support is added to the Rust rewrite. |
| 12 | `update_tokens_from_coinmarketcap` | tokens | Imports token metadata + logos from CoinMarketCap API | External data enrichment. Low priority for chain-specific deployments. |

---

## Rust-Only Commands (no Django equivalent)

| # | Rust Command | What It Does |
|---|-------------|--------------|
| 1 | `worker --backfill-ethereum-tx [--batch-size N] [--from-block N] [--safe 0xABC...]` | Enriches stub `EthereumTx` rows (created during indexing with minimal data) with full RPC data (`from`, `to`, `gas`, `gasPrice`, etc.). Partially covers Django's `fix_ethereum_txs`. |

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
| — (Rust-only) | history | **MIGRATED** | `--backfill-ethereum-tx` | `POST /admin/jobs/backfill-ethereum-tx` | — |
| `validate_tx_integrity` | history | **MIGRATED** | `--validate-tx-integrity` | — | — |
| `bind_confirmations` | history | **MIGRATED** | `--bind-confirmations` | — | — |
| `add_token` | tokens | **MIGRATED** | `--add-token 0xABC...` | `POST /admin/tokens` | — |
| `export_multisig_tx_data` | history | **MIGRATED** | `--export-multisig-tx` | — | — |
| `decode_txs_again` | history | NOT MIGRATED | — | — | HIGH |
| `index_erc20` | history | NOT MIGRATED | — | — | MEDIUM |
| `setup_safe_contracts` | contracts | NOT MIGRATED | — | — | MEDIUM |
| `fix_ethereum_logs` | history | NOT MIGRATED | — | — | LOW |
| `fix_ethereum_txs` | history | PARTIAL | `--backfill-ethereum-tx` | `POST /admin/jobs/backfill-ethereum-tx` | LOW |
| `send_slack_notification` | history | NOT MIGRATED | — | — | LOW |
| `reindex_4337` | acct_abstraction | NOT MIGRATED | — | — | LOW |
| `update_tokens_from_coinmarketcap` | tokens | NOT MIGRATED | — | — | LOW |

---

## CLI Usage Reference

### Existing Commands

```bash
# Normal worker mode (indexing + periodic jobs)
worker

# Reindex Safe events/traces from a specific block
worker --reindex-master-copies --from-block 12345

# Reindex ERC20/721 transfer events from a specific block
worker --reindex-erc20 --from-block 12345

# Reset Safe state and reprocess all or specific Safes
worker --reprocess-safes
worker --reprocess-safes --safe 0xABC --safe 0xDEF

# Backfill stub EthereumTx rows with full RPC data
worker --backfill-ethereum-tx
worker --backfill-ethereum-tx --batch-size 500 --from-block 1000 --safe 0xABC
```

### New Commands (2026-03-18)

```bash
# Validate RPC chain ID matches database
worker --check-chainid

# Seed SafeMasterCopy + ProxyFactory + ERC20 indexing status
worker --setup-service                              # auto-detect canonical addresses
worker --setup-service --config-file deploy.json    # custom chain deployments

# Check nonce consistency between DB and on-chain
worker --check-index-problems                                        # dry run
worker --check-index-problems --fix                                  # fix mismatches
worker --check-index-problems --fix --batch-size 1000                # custom batch
worker --check-index-problems --report-rpc-failures                  # verbose

# Link orphaned confirmations to their multisig transactions
worker --bind-confirmations

# Add token(s) and mark as trusted (fetches ERC20 metadata from chain)
worker --add-token 0xABC...
worker --add-token 0xABC... 0xDEF...

# Export executed multisig transaction data to CSV
worker --export-multisig-tx                         # default: result.csv
worker --export-multisig-tx --file /tmp/export.csv  # custom path

# Validate safe_tx_hash and signatures for pending transactions
worker --validate-tx-integrity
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

## Recommended Next Steps

1. **`decode_txs_again`** — Implement once BUG-23 (ABI fetcher) lands. Re-decodes all `InternalTx` with current ABI set.
2. **`add_token`** — Simple `eth_call` for name/symbol/decimals + DB insert. Useful for operational token management.
3. **`--addresses` filter** on `--reindex-master-copies` and `--reindex-erc20` — High operational value for targeted reindexing.
4. **`validate_tx_integrity`** — Audit tool for verifying `safe_tx_hash` and signature correctness.
5. **`setup_safe_contracts`** — Contract metadata seeding (separate from indexer address seeding).
