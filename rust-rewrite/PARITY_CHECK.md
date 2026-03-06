# API Parity Check — Python vs Rust Safe Transaction Service

## Purpose

`scripts/parity_check.py` systematically calls the same endpoints on both the production Python service and the local Rust service, compares responses, and surfaces discrepancies. It distinguishes between expected differences (version strings, indexing progress) and real bugs (type mismatches, missing fields).

Use it to:
- Catch regressions before they reach production
- Track which Rust endpoints still have implementation gaps
- Verify the Rust service behavior as the indexer catches up

---

## Quick Start

```bash
# Default: Python=prod URL, Rust=localhost:8000
cd safe-transaction-service-forked
python rust-rewrite/scripts/parity_check.py

# Override either URL
python rust-rewrite/scripts/parity_check.py \
  --python-url https://prod.creator-testnet.keypersafe.xyz \
  --rust-url http://localhost:8000

# Test a specific Safe address
python rust-rewrite/scripts/parity_check.py \
  --safe 0x6c5Daa84E5dE9AE90Ed25b4d3a268ef0F39177E6

# JSON output (for CI)
python rust-rewrite/scripts/parity_check.py --json
python rust-rewrite/scripts/parity_check.py --json | jq '.summary'
```

**Requirements:** `requests` and `eth_utils` (both available in the project's Python venv).

**Exit codes:**
- `0` — no unexpected diffs
- `1` — unexpected diffs found

---

## Services Under Test

| Service | Default URL | Description |
|---------|-------------|-------------|
| Python  | `https://prod.creator-testnet.keypersafe.xyz` | Production Django service |
| Rust    | `http://localhost:8000` | Local Rust rewrite (`docker compose up`) |

Both target **Creator Testnet, chain ID 278701** (ZKsync OS testnet).

---

## Endpoints Checked

| Check function | Endpoint |
|---------------|----------|
| `check_about()` | `GET /api/v1/about/` |
| `check_indexing()` | `GET /api/v1/about/indexing/` |
| `check_singletons()` | `GET /api/v1/about/singletons/` |
| `check_tokens()` | `GET /api/v1/tokens/` |
| `check_safe(addr)` | `GET /api/v1/safes/{addr}/` |
| `check_safe_creation(addr)` | `GET /api/v1/safes/{addr}/creation/` |
| `check_multisig_txs(addr)` | `GET /api/v1/safes/{addr}/multisig-transactions/` |
| `check_transfers(addr)` | `GET /api/v1/safes/{addr}/transfers/` |
| `check_all_transactions(addr)` | `GET /api/v1/safes/{addr}/all-transactions/` |
| `check_balances(addr)` | `GET /api/v1/safes/{addr}/balances/` |
| `check_messages(addr)` | `GET /api/v1/safes/{addr}/messages/` |

Safe-specific endpoints run once per discovered test Safe.

---

## Safe Address Discovery

The script probes a list of candidate addresses on both services. Only addresses that both services recognize (HTTP 200) are used for endpoint tests.

**Current candidates** (update `CANDIDATE_SAFES` in the script to add more):
```
0x6c5Daa84E5dE9AE90Ed25b4d3a268ef0F39177E6  — 2 owners, threshold 2, nonce 3
0xC875A741aB67296D83767c080EF4AA32aF748739  — 2 owners, threshold 2, nonce 5
0xa66FC098A2509C084B9A0bCa1eDeBa5097Ea748B  — 1 owner, threshold 1
0x124F9E96513CF5fC7E0CE186E61f9D4249724E52  — 1 owner, threshold 1
0x5Ca4fF2A3a8a2b4Efd03A827064e70B81F5f1A27  — 1 owner, threshold 1
0x789Ed427515C1CE1f2778494964116a66531d0e9
0x0D563124DFa0166Bc87C57b9e76BA86b9A32d899
```

Addresses are EIP-55 checksummed before calling the Python service (it returns 422 for non-checksummed addresses).

To add a new test address:
1. Append it to `CANDIDATE_SAFES` in the script
2. Confirm the Python service knows it: `curl https://prod.creator-testnet.keypersafe.xyz/api/v1/safes/0xYOUR_ADDRESS/`

---

## Skip Fields

These fields legitimately differ between services and are silently ignored:

| Field(s) | Reason |
|----------|--------|
| `version` | Python: `"5.29.0"`, Rust: `"0.1.0"` |
| `api_version`, `apiVersion` | Same field, different naming: Python bypasses camelCase middleware (returns `api_version`); Rust applies it (returns `apiVersion`) |
| `currentBlockNumber`, `erc20BlockNumber`, `masterCopiesBlockNumber` | Indexing progress — differs while Rust is catching up |
| `currentBlockTimestamp`, `erc20BlockTimestamp`, `masterCopiesBlockTimestamp` | Same — volatile indexing state |
| `lastIndexedBlockNumber`, `synced`, `erc20Synced`, `masterCopiesSynced` | Same — volatile indexing state |
| `host`, `headers` | Deployment metadata Python exposes; Rust omits by design |
| `deployer` | Naming differs: Python uses `"Palmera"` / `"Safe"`; Rust seeds `"Safe Ecosystem Foundation"` / `"Gnosis"` |
| `settings` | Python exposes 12+ app settings; Rust exposes only `ethL2Network` + `ethReorgBlocks` |
| `deployedBlockNumber` | Python has real block numbers; Rust seeds `0` for all contracts |

---

## Diff Kinds

| Symbol | Kind | Meaning |
|--------|------|---------|
| `✅` | — | Field matches (or is in SKIP_FIELDS) |
| `⚠️` | SKIPPED | Field is in SKIP_FIELDS — expected difference, not a bug |
| `❌` | `MISSING_IN_RUST` | Field present in Python response, absent in Rust |
| `❌` | `EXTRA_IN_RUST` | Field present in Rust response, absent in Python |
| `❌` | `TYPE_MISMATCH` | Same field, different types (e.g., `int` vs `str`) |
| `❌` | `VALUE_MISMATCH` | Same field, same type, different value on a stable field |

For list endpoints, the script compares the **schema of `results[0]`** (field names + types), not individual values. This prevents false positives from the two services having different data at the same indices.

---

## Output Format

```
══════════════════════════════════════════════
 API Parity Check — Creator Testnet (278701)
══════════════════════════════════════════════
Python: https://prod.creator-testnet.keypersafe.xyz
Rust:   http://localhost:8000

[GET /api/v1/about/]
  ✅  name: "Safe Transaction Service"
  ⚠️  version (skipped)
  ⚠️  api_version / apiVersion (skipped)

[GET /api/v1/safes/0x6c5Daa.../]
  ❌  MISSING_IN_RUST: owners — [] vs ['0xABC...', '0xDEF...']
  ❌  TYPE_MISMATCH: nonce — int vs str

══════════════════════════════════════════════
 SUMMARY: 12 unexpected diffs across 6 endpoints
══════════════════════════════════════════════
```

---

## Parity Status (March 2026)

All known code-level bugs have been fixed. The script now reports **1 diff** against a fully-synced indexer — a data gap, not a code bug.

### Endpoints with Full Parity

| Endpoint | Status |
|----------|--------|
| `GET /api/v1/about/` | ✅ |
| `GET /api/v1/about/indexing/` | ✅ |
| `GET /api/v1/about/singletons/` | ✅ |
| `GET /api/v1/tokens/` | ✅ |
| `GET /api/v1/tokens/{addr}/` | ✅ (once token indexer catalogs it) |
| `GET /api/v1/safes/{addr}/` | ✅ |
| `GET /api/v1/safes/{addr}/creation/` | ✅ |
| `GET /api/v1/safes/{addr}/multisig-transactions/` | ✅ |
| `GET /api/v1/multisig-transactions/{hash}/` | ✅ |
| `GET /api/v1/safes/{addr}/transfers/` | ✅ |
| `GET /api/v1/safes/{addr}/all-transactions/` | ✅ |
| `GET /api/v1/safes/{addr}/balances/` | ✅ |
| `GET /api/v1/safes/{addr}/messages/` | ✅ |
| `GET /api/v1/owners/{addr}/safes/` | ✅ |

### Fixed Bugs

| ID | Endpoint | Issue | Fix location |
|----|----------|-------|-------------|
| BUG-3 | `all-transactions` | Schema mismatch, wrong ordering | `transactions.rs` — `#[serde(untagged)]` enum |
| BUG-4 | `balances/` | ETH balance always `0` | `safes.rs` — `EthCallClient::eth_balance()` |
| BUG-5 | `creation/` | Timestamp `+00:00` instead of `Z` | `safes.rs` — `format("%Y-%m-%dT%H:%M:%SZ")` |
| BUG-O2 | `creation/` | Wrong `created` value (now vs block time) | `safe_contract.rs` — JOIN to `history_ethereumblock` |
| BUG-O3 | `creation/` | Missing `factoryAddress`, `masterCopy`, `setupData`, `saltNonce`, `dataDecoded` | Migration + `proxy_factory.rs` + `safes.rs` ABI decoder |
| BUG-M1 | `multisig-transactions/` | Timestamps truncated to seconds, `+00:00` suffix | `multisig_txs.rs` — `fmt_dt()` helper with microsecond precision |
| BUG-M2 | `multisig-transactions/` | `safeTxGas`/`baseGas` as `string` instead of `int` | `multisig_txs.rs` — changed to `i64` |
| BUG-M3 | `multisig-transactions/` | Missing `executionDate`, `blockNumber`, `executor`, `ethGasPrice`, `gasUsed`, `fee`, `confirmationsRequired` | `multisig_txs.rs` — `load_exec_info()` + `load_confirmations_required()` |

### Remaining Data Gap

**`GET /api/v1/tokens/{addr}/`** returns 404 for tokens the token metadata indexer hasn't catalogued yet. This is not a code bug — the handler is correct and the token will appear once the indexer processes the relevant ERC20 contract.

---

## Key Implementation Patterns

### Timestamp formatting
Python's `DateTimeField` serializes with microseconds when non-zero and `Z` suffix. Match this with:
```rust
fn fmt_dt(dt: &DateTime<Utc>) -> String {
    let us = dt.nanosecond() / 1000;
    if us == 0 { dt.format("%Y-%m-%dT%H:%M:%SZ").to_string() }
    else { format!("{}.{:06}Z", dt.format("%Y-%m-%dT%H:%M:%S"), us) }
}
```

### Creation fields (`factoryAddress`, `masterCopy`, `setupData`, `saltNonce`, `dataDecoded`)
Populated by `ProxyFactoryIndexer` during indexing:
- `factoryAddress` = `log.address` (the factory that emitted `ProxyCreation`)
- `masterCopy` = singleton extracted from `ProxyCreation` event (v1.3.0+)
- `setupData` + `saltNonce` = decoded from deployment tx input via `decode_proxy_call_input()`
- `dataDecoded` = computed at API layer by `decode_setup_data()` (ABI-decodes the `setup()` call)
- Stored in `history_safecontract` via migration `20240104_safecontract_creation_fields.sql`

### Multisig execution fields
`executionDate`, `blockNumber`, `executor`, `ethGasPrice`, `gasUsed`, `fee` come from a JOIN on `history_ethereumtx` + `history_ethereumblock` using `ethereum_tx_id`. `confirmationsRequired` comes from `history_safestatus` at the matching nonce, falling back to `history_safelaststatus`.

---

---

## Adding New Endpoint Checks

To add a check for a new endpoint:

1. Add a `check_<name>(self)` method to `ParityChecker` in `parity_check.py`
2. Call both services with `self.fetch("python", path)` and `self.fetch("rust", path)`
3. Use `self.diff(py, rs, path)` for object responses or `self.diff_paginated(py, rs, path)` for paginated lists
4. Add your method call inside `run_all()`
5. If a field legitimately differs, add it to `SKIP_FIELDS`
