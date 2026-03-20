# Parity Agent — Django vs Rust Equivalence Checker

**Script**: `scripts/parity_agent.py`
**Purpose**: Unified tool that verifies the Rust rewrite behaves identically to the Django service across API responses, database state, error handling, query filters, pagination, write endpoints, and performance.

---

## Quick Start

```bash
cd rust-rewrite

# Full check (all 7 suites)
python3 scripts/parity_agent.py

# Run specific suites
python3 scripts/parity_agent.py --suite api,filters,errors

# Test a specific Safe
python3 scripts/parity_agent.py --safe 0x023C5829E59525A4744AB55F975cFc2747c8106f

# JSON output for CI
python3 scripts/parity_agent.py --json

# Save baseline + track regressions
python3 scripts/parity_agent.py --json --save baseline.json
python3 scripts/parity_agent.py --diff-from baseline.json

# Watch mode (continuous monitoring)
python3 scripts/parity_agent.py --watch 5

# Verbose (show all issues, not just high-severity)
python3 scripts/parity_agent.py -v

# View issue count trend over time
python3 scripts/parity_agent.py --trend
```

```bash
# Run with RPC verification (on by default)
python3 scripts/parity_agent.py --suite api

# Custom RPC endpoint
python3 scripts/parity_agent.py --rpc-url https://rpc.soniclabs.com

# Skip RPC verification
python3 scripts/parity_agent.py --no-rpc
```

**Requirements**: `requests`, `psycopg2` (only for the `db` suite)

**Exit codes**: `0` = no high-severity issues, `1` = high-severity issues found

---

## Databases

Two Rust namespaces exist on the DigitalOcean K8s cluster, each with its own database:

| Namespace | DB Host (VPC) | DB Name | Ingress URL |
|-----------|---------------|---------|-------------|
| `sonic-test-rust` | `10.73.176.189:5432` | `postgres_sonic-test-rust` | `https://prod.sonic-test-rust.keypersafe.xyz` |
| `sonic-rust` | `10.73.176.184:5432` | `sonic_rust` | *(no public ingress)* |

**VPC-only access**: Both DBs are on private DigitalOcean IPs. To query from local machine, use `kubectl run` with a psql pod, or use the external Google Cloud SQL proxy IPs below.

| Service | External IP (Google Cloud SQL) | DSN |
|---------|-------------------------------|-----|
| Python (Django) | `104.199.5.23:5432` | `postgres://postgres:28K1llQpyk01RmfOgvMAzW5WbOM409z1@104.199.5.23:5432/postgres_sonic_migration` |
| Rust (`sonic-rust`) | `34.38.61.238:5432` | `postgres://postgres:28K1llQpyk01RmfOgvMAzW5WbOM409z1@34.38.61.238:5432/sonic_rust` |
| Rust (`sonic-test-rust`) | *(VPC only)* | `postgres://postgres:1BHpJj3wBoDJxDx5UietSYr5lpPfUWtX@10.73.176.189:5432/postgres_sonic-test-rust` |

The default `--rust-dsn` points to the `sonic-rust` DB (external IP). To target `sonic-test-rust` instead, use:

```bash
python3 scripts/parity_agent.py --rust-url https://prod.sonic-test-rust.keypersafe.xyz
# For DB suite, use kubectl port-forward or run psql inside the cluster
```

---

## Test Suites

The agent organizes checks into 7 independent suites. Run all of them or pick specific ones with `--suite`.

### 1. API (`--suite api`)

Compares GET endpoint responses field-by-field between services.

**What it checks:**
- Global endpoints: `/about/`, `/about/indexing/`, `/about/singletons/`, `/tokens/`
- Per-Safe endpoints: `/safes/{addr}/`, `/creation/`, `/balances/`, `/multisig-transactions/`, `/transfers/`, `/all-transactions/`, `/module-transactions/`, `/messages/`
- Individual resource lookups: `/multisig-transactions/{hash}/`

**How it works:**
- Fetches the same path from both services in parallel
- Recursively diffs JSON responses, flagging `MISSING_IN_RUST`, `EXTRA_IN_RUST`, `TYPE_MISMATCH`, and `VALUE_MISMATCH`
- For paginated endpoints, compares `count` and matches `results` items by stable IDs (`safeTxHash`, `txHash`, `messageHash`, etc.)
- Known-volatile fields (`version`, `currentBlockNumber`, `modified`, etc.) are automatically skipped

### 2. Filters (`--suite filters`)

Tests that query parameters produce identical results on both services.

**What it checks:**
- **Multisig transactions**: `trusted`, `executed`, `limit`, `offset`, `nonce`, `nonce__gte/lte`, `ordering` (nonce, -nonce, created, -created)
- **Transfers**: `limit`
- **Tokens**: `search`, `ordering`, `limit`
- **Delegates**: `safe`

**What it catches:**
- Filters that return 400 on Rust but 200 on Python (unsupported filter)
- Count mismatches when the same filter is applied to both services
- Status code mismatches

### 3. Errors (`--suite errors`)

Verifies that both services return the same error status codes for invalid inputs.

**What it checks:**
- Invalid/non-existent addresses: zero address, short hex, non-hex strings
- Non-existent resources: fake multisig tx hashes, message hashes, tokens, contracts
- Invalid POST payloads: empty body to data-decoder, non-hex data

**Why it matters:**
API consumers depend on consistent error codes. A 404 from Python but 500 from Rust signals a missing error handler in the Rust implementation.

### 4. Pagination (`--suite pagination`)

Walks through multiple pages and verifies consistency.

**What it checks:**
- Walks up to 5 pages (configurable) of multisig txs, transfers, and all-transactions
- Detects **duplicate IDs** across pages (a pagination/ordering bug)
- Verifies **ordering consistency**: items common to both services appear in the same order
- Compares total counts

### 5. Writes (`--suite writes`)

Tests write endpoints (POST/DELETE) with **intentionally invalid payloads** to verify rejection parity without mutating state.

**What it checks:**
- **Propose multisig tx**: invalid signature → both should reject (4xx)
- **Add confirmation**: non-existent tx hash → both should reject
- **Create delegate**: invalid signature → both should reject
- **Create message**: invalid signature → both should reject
- **Data decoder**: known function selectors (ERC20 `transfer`, `execTransaction`) → both should decode to the same method name

**Safety**: Only sends payloads designed to be rejected. No state is modified on either service.

### 6. Performance (`--suite perf`)

Compares response latency between services.

**What it checks:**
- Takes 3 measurements per endpoint, uses the median
- Flags endpoints where Rust is more than 3x slower than Python
- Tests global endpoints + per-Safe endpoints

**Severity**: Always `LOW` — performance differences are informational, not blockers.

### 7. Database (`--suite db`)

Connects to both PostgreSQL databases and compares schemas, row counts, and sampled row data.

**What it checks:**
- Schema: column names and types for all 21 core tables
- Row counts: flags tables where Rust has more rows than Python (unexpected)
- Data: samples rows by primary key and compares field-by-field

**Requires**: `psycopg2` and access to both databases. Configure with `--python-dsn` and `--rust-dsn`.

**Note**: This suite imports the existing `db_parity_check.py` script as a module. All its table definitions, type coercion logic, and alternative join strategies are reused.

---

## Severity Levels

| Level | Meaning | Example | Exit code |
|-------|---------|---------|-----------|
| **CRITICAL** | Service is broken | Suite runner crashed | 1 |
| **HIGH** | Behavior divergence | Status code class mismatch (2xx vs 4xx), schema missing | 1 |
| **MEDIUM** | Data divergence | Count mismatch, value mismatch on a stable field | 0 |
| **LOW** | Minor difference | Different 4xx code (400 vs 422), performance delta | 0 |
| **INFO** | Informational | Suite skipped, feature not available | 0 |

The exit code is `1` only when HIGH or CRITICAL issues exist. MEDIUM and below are tracked but don't fail CI.

---

## CLI Reference

```
python3 scripts/parity_agent.py [OPTIONS]
```

| Option | Default | Description |
|--------|---------|-------------|
| `--python-url URL` | `https://prod.sonic.keypersafe.xyz` | Python (Django) service base URL |
| `--rust-url URL` | `https://prod.sonic-test-rust.keypersafe.xyz` | Rust service base URL |
| `--python-dsn DSN` | `postgres://...@104.199.5.23:5432/postgres_sonic_migration` | Python PostgreSQL connection string |
| `--rust-dsn DSN` | `postgres://...@34.38.61.238:5432/sonic_rust` | Rust PostgreSQL connection string |
| `--suite SUITES` | all | Comma-separated: `api,db,filters,errors,pagination,writes,perf` |
| `--safe ADDRESS` | *(auto-discover)* | Safe address to test (repeatable) |
| `--no-discover` | false | Skip auto-discovery, only use `--safe` addresses |
| `--timeout SECS` | 15 | HTTP request timeout |
| `--json` | false | JSON output instead of human-readable |
| `--save FILE` | — | Save JSON report to file |
| `--diff-from FILE` | — | Compare against a saved baseline |
| `--rpc-url URL` | `https://rpc.soniclabs.com` | Blockchain RPC URL for verification |
| `--no-rpc` | false | Skip RPC verification step |
| `--watch MINUTES` | — | Re-run every N minutes |
| `-v, --verbose` | false | Show all issues (default shows HIGH + first few MEDIUM) |
| `--trend` | false | Print issue count trend from saved history |

---

## Reindex-Aware Mode

When the agent detects that Rust indexing is below 90% on ERC20 or master copies (from `/api/v1/about/indexing/`), it automatically enters **reindex-aware mode**:

- `COUNT_MISMATCH` and `FILTER_COUNT_MISMATCH` issues are downgraded to `LOW`
- `missing_in_rust` / `extra_in_rust` summary issues are downgraded to `LOW`
- A banner is printed showing the sync percentages

This prevents noise from incomplete indexing from masking real bugs. The mode activates automatically — no flags needed.

---

## RPC Verification Layer

After all suites run, the agent performs a **post-processing verification step** that queries the blockchain RPC to determine which service has the correct data when they disagree.

### How it works

For each MEDIUM+ issue, the `RpcVerifier` dispatches to a specialized handler based on the diff type:

| Diff Pattern | RPC Call | What it checks |
|---|---|---|
| ERC20 vs ERC721 type mismatch | `eth_getTransactionReceipt` | Counts topics on the Transfer log: 3 = ERC20, 4 = ERC721 |
| Balance value diff | `eth_call` `balanceOf()` | Calls the token contract at latest block |
| Token name/symbol diff | `eth_call` `name()`/`symbol()` | Reads metadata directly from the contract |
| Transaction hash diff | `eth_getTransactionReceipt` | Checks which tx hash actually exists on-chain |

### Verdicts

Each verified issue gets a verdict:

| Verdict | Meaning | Severity change |
|---|---|---|
| `rust_correct` | Rust matches the blockchain, Python doesn't | Downgraded to LOW |
| `python_correct` | Python matches the blockchain, Rust doesn't | Stays MEDIUM (real Rust bug) |
| `both_correct` | Both match the blockchain | Downgraded to LOW |
| `both_wrong` | Neither matches the blockchain | Stays MEDIUM |
| `inconclusive` | Can't determine from RPC (e.g., state changed since indexing) | Stays MEDIUM |

### Example output

```
  Running RPC VERIFICATION... 117 verified: 49 rust_correct, 7 python_correct, 61 inconclusive
```

### JSON report

When RPC verification runs, the report includes an `rpc_verification` section and per-issue `verdict` / `rpc_value` fields:

```json
{
  "rpc_verification": {
    "enabled": true,
    "rpc_url": "https://rpc.soniclabs.com",
    "verified": 117,
    "python_correct": 7,
    "rust_correct": 49,
    "both_correct": 0,
    "both_wrong": 0,
    "inconclusive": 61,
    "skipped": 215
  },
  "issues": [
    {
      "severity": "LOW",
      "kind": "VALUE_MISMATCH",
      "detail": "...transfers...type [RPC: rust_correct]",
      "python": "ERC721_TRANSFER",
      "rust": "ERC20_TRANSFER",
      "verdict": "rust_correct",
      "rpc_value": "ERC20_TRANSFER"
    }
  ]
}
```

### CLI flags

| Option | Default | Description |
|---|---|---|
| `--rpc-url URL` | `https://rpc.soniclabs.com` | Blockchain RPC endpoint for verification |
| `--no-rpc` | false | Skip RPC verification entirely |

### Caching

The verifier caches block data, transaction receipts, and token metadata to avoid redundant RPC calls. API responses are also cached per (safe, endpoint) pair when re-fetching for full ID resolution.

---

## Report Improvements

### Grouped Display

In non-verbose mode, issues are **grouped by (suite, category, kind)** and collapsed into single lines showing the count and affected fields. E.g.:

```
[API]  58 medium, 13 low
  [MEDIUM] VALUE_MISMATCH x30: extra_in_rust, length, executionDate, blockNumber, +11 more
  [MEDIUM] MISSING_IN_RUST x24: blockNumber, created, isSuccessful, +17 more
```

Use `-v` to see every individual issue.

### Top Bugs to Fix

The report includes a **Top 5 Bugs to Fix** section that filters out noise (token metadata, known bugs, clock diffs, DB data mismatches) and groups remaining actionable issues by root cause:

```
Top 5 Bugs to Fix:
  1. [MEDIUM] VALUE_MISMATCH (4x): all-transactions.length
  2. [MEDIUM] MISSING_IN_RUST (3x): all-transactions.blockNumber
  3. [MEDIUM] VALUE_MISMATCH (3x): all-transactions.executionDate
```

### Schema Diffs (Static)

DB schema differences (extra/missing columns, type mismatches) are shown in a dedicated section and excluded from the per-suite issue listing, since they don't change between runs.

---

## History & Trend Tracking

Every run is **automatically saved** to `scripts/parity_history/YYYY-MM-DD_HH-MM.json`.

View the trend over time:

```bash
python3 scripts/parity_agent.py --trend
```

```
 PARITY TREND
======================================================================
  Date                   Total   High    Med    Low
  -------------------- ------- ------ ------ ------
  2026-03-11_13-07        3000      1   2992      7
  2026-03-12_23-28        1446     18    430    998  -1554
  2026-03-12_23-53        1440     18    366   1056  -6
```

The history directory is gitignored.

---

## Safe Address Discovery

On startup, the agent probes 10 candidate Safe addresses against both services. Only addresses that return HTTP 200 from **both** are used for per-Safe checks.

To add candidates, edit the `CANDIDATE_SAFES` list in `parity_agent.py`, or pass them via `--safe`:

```bash
python3 scripts/parity_agent.py \
  --safe 0xNewSafe1... \
  --safe 0xNewSafe2...
```

Use `--no-discover` to skip the built-in candidates entirely and only test addresses passed via `--safe`.

---

## Baseline & Regression Tracking

Save a snapshot after a known-good run:

```bash
python3 scripts/parity_agent.py --json --save baseline.json
```

On subsequent runs, compare against it:

```bash
python3 scripts/parity_agent.py --diff-from baseline.json
```

The regression summary shows:
- **Fixed**: issues present in baseline but gone now
- **Regressed**: new issues not in baseline
- **Persisting**: issues unchanged since baseline

This is designed for CI pipelines: save the baseline as an artifact, compare on every PR.

---

## Watch Mode

For continuous monitoring during development or indexer catch-up:

```bash
python3 scripts/parity_agent.py --watch 5   # re-run every 5 minutes
python3 scripts/parity_agent.py --watch 10 --suite api,filters  # lightweight watch
```

Press Ctrl+C to stop. Each run prints a full report with a timestamp header.

---

## Skip Fields

These fields are automatically excluded from comparison because they legitimately differ:

| Field | Reason |
|-------|--------|
| `version` | `"5.29.0"` vs `"0.1.0"` |
| `currentBlockNumber`, `erc20BlockNumber`, etc. | Indexing progress (volatile) |
| `host`, `headers` | Deployment metadata |
| `deployer`, `settings`, `deployedBlockNumber` | Seeded data vs production data |
| `api_version` / `apiVersion` | Snake vs camelCase naming |
| `next`, `previous` | Pagination URLs contain different hostnames |
| `modified` | Rust uses `NOW()` during reprocessing; Python has original timestamps |
| `gasUsed`, `fee`, `maxFeePerGas`, etc. | Require `eth_getTransactionReceipt` (not called in L2 indexer) |
| `origin`, `proposer`, `proposedByDelegate` | Only set for off-chain proposals in Python |

To add a new skip field, add it to the `SKIP_FIELDS` set in `parity_agent.py`.

---

## Output Examples

### Human-readable (default)

```
============================================================
 PARITY AGENT
============================================================
  Python:  https://prod.sonic.keypersafe.xyz
  Rust:    http://localhost:8000
  Suites:  api, filters, errors, pagination, writes, perf
  Both services reachable

  Running API suite... 2 medium
  Running FILTERS suite... clean
  Running ERRORS suite... 1 high, 0 medium
  Running PAGINATION suite... clean
  Running WRITES suite... clean
  Running PERF suite... 1 low/info

============================================================
 PARITY AGENT REPORT
============================================================
  Time:    2026-03-10 01:36:19 UTC
  Issues:  1 high  2 medium  1 low/info

  [API]      2 medium
    [MEDIUM] COUNT_MISMATCH: /safes/.../transfers/ count differs
      Python: 1547
      Rust:   1520
  [FILTERS]  No issues
  [ERRORS]   1 high, 0 medium
    [HIGH] ERROR_STATUS_MISMATCH: /contracts/0x000.../ => Python 200, Rust 404
  [PAGINATION]  No issues
  [WRITES]   No issues
  [PERF]     1 low/info only

============================================================
  FAIL: 1 high-severity issue(s) require attention.
============================================================
```

### JSON (`--json`)

```json
{
  "timestamp": "2026-03-10T01:36:19.123456+00:00",
  "summary": {
    "total": 4,
    "critical": 0,
    "high": 1,
    "medium": 2,
    "low": 1,
    "info": 0,
    "ok": false
  },
  "suites": {
    "api": { "count": 2, "high": 0, "medium": 2 },
    "errors": { "count": 1, "high": 1, "medium": 0 },
    "perf": { "count": 1, "high": 0, "medium": 0 }
  },
  "issues": [
    {
      "suite": "errors",
      "category": "nonexistent_contract",
      "severity": "HIGH",
      "kind": "ERROR_STATUS_MISMATCH",
      "detail": "/api/v1/contracts/0x000.../ => Python 200, Rust 404",
      "python": "200",
      "rust": "404"
    }
  ]
}
```

### Regression diff (`--diff-from`)

```
============================================================
 Regression vs baseline (2026-03-09T22:00:00+00:00)
============================================================

  Fixed (3):
    errors:short_address:ERROR_STATUS_MISMATCH:...
    api:safe:0x023C..:VALUE_MISMATCH:...
    filters:multisig-txs:FILTER_NOT_SUPPORTED:...

  Regressed (1):
    errors:nonexistent_contract:ERROR_STATUS_MISMATCH:...

  Persisting (2)

============================================================
```

---

## Relationship to Other Scripts

| Script | Scope | Used by agent? |
|--------|-------|----------------|
| `parity_check.py` | API response comparison (11 endpoints, deep multisig) | No (agent has its own API suite with broader coverage) |
| `db_parity_check.py` | Database schema + data comparison (21 tables) | Yes (imported as a module by the `db` suite) |
| `parity_agent.py` | **Unified orchestrator** covering all aspects | — |

The agent is a superset: it covers everything the individual scripts do, plus filters, errors, pagination, writes, and performance. The individual scripts remain useful for deep-dive debugging (e.g., `parity_check.py --deep-multisig --deep-sample 50`).

---

## CI Integration

Add to your GitHub Actions workflow:

```yaml
- name: Parity check
  run: |
    python3 rust-rewrite/scripts/parity_agent.py \
      --suite api,filters,errors,writes \
      --json \
      --save parity-report.json \
      --no-discover \
      --safe ${{ env.TEST_SAFE_ADDRESS }}

- name: Upload parity report
  if: always()
  uses: actions/upload-artifact@v4
  with:
    name: parity-report
    path: parity-report.json
```

For regression tracking across PRs:

```yaml
- name: Download baseline
  uses: actions/download-artifact@v4
  with:
    name: parity-baseline
  continue-on-error: true

- name: Compare to baseline
  run: |
    python3 rust-rewrite/scripts/parity_agent.py \
      --suite api,filters,errors,writes \
      --diff-from parity-baseline/parity-report.json
```

---

## Adding New Checks

### New test case in an existing suite

Add to the relevant `run_*_suite()` function in `parity_agent.py`. For example, to test a new filter:

```python
# In run_filter_suite(), add to multisig_filters:
multisig_filters = [
    ...
    {"has_confirmations": "true"},   # new filter
    {"transaction_hash": "0x..."},   # new filter
]
```

### New suite

1. Create a `run_my_suite(client, safes) -> list[Issue]` function
2. Add `"my_suite"` to the `ALL_SUITES` list
3. Register it in the `suite_runners` dict inside `run_agent()`
4. Issues must use the `Issue` dataclass with appropriate severity

---

## Recent Changes (2026-03-13)

### RPC Verification Layer
- Added `RpcVerifier` class that queries the blockchain after all suites run
- Verifies ERC20/ERC721 classification, balances, token metadata, and tx hashes
- Issues where Rust is confirmed correct by the chain are downgraded to LOW
- First run: 49 rust_correct (44 ERC20/721 + 5 metadata), 7 python_correct, reducing MEDIUM from 332 → 283

### Timestamp Corruption Fix
- Fixed false-positive TIMESTAMP_CORRUPTION detection on transfers endpoint
- Old behavior: compared first results positionally — flagged 2 HIGHs when Python and Rust returned different "most recent" transfers due to per-type LIMIT caps
- New behavior: matches transfers by `transferId` before comparing dates — only flags corruption when the *same* transfer has different timestamps across services
- Eliminated all false-positive HIGHs, achieving `ok=true` for the first time

### Issue Model Enhancements
- Added `verdict` field (python_correct, rust_correct, both_correct, both_wrong, inconclusive)
- Added `rpc_val` field for ground-truth blockchain values
- Both fields appear in JSON reports and human-readable output

---

## Future Improvements

### P0 — High impact, straightforward

1. **Verify module transaction diffs via RPC** — Currently 40 module-tx MEDIUMs are unverified. The verifier could fetch `eth_getTransactionReceipt` for both Python/Rust tx hashes to determine which actually exists at the claimed block.

2. **Verify all-transactions ordering** — The 173 all-transactions MEDIUMs are mostly data-gap issues (missing blockNumber, transfers). The verifier could confirm whether a tx hash exists and which block it belongs to.

3. **Batch RPC calls** — Use `ThreadPoolExecutor` to parallelize receipt/block fetches (currently sequential). Would cut RPC verification time from ~30s to ~5s.

### P1 — Medium impact

4. **ERC165 interface detection for ERC20/721** — Beyond topic count, call `supportsInterface(0x80ac58cd)` to definitively classify tokens. Useful for edge cases where topic count is ambiguous (some tokens emit 3-topic Transfer but are ERC721).

5. **Historical balance verification** — Current balance checks use `eth_call` at "latest" block, which may have changed since indexing. Could use `eth_call` at a specific block number (archive node required) for exact comparison.

6. **Safe state verification** — For owners/modules ordering diffs (13 MEDIUMs), call `getOwners()` and `getModules()` on the Safe contract to determine the correct order.

7. **Confidence scoring** — Instead of binary verdicts, assign a confidence score (0-1) based on: exact match vs tolerance, freshness of data, number of corroborating checks.

### P2 — Nice to have

8. **Multi-chain support** — Parameterize the RPC URL per chain so the agent can verify against any EVM chain, not just Sonic.

9. **Automatic root-cause clustering** — Group related issues (e.g., all diffs for the same token address) and verify once, then apply the verdict to the group. Would reduce RPC calls significantly.

10. **Webhook/Slack alerts** — Post a summary to Slack when regressions are detected in watch mode.

11. **Gas/receipt enrichment verification** — Verify `gasUsed`, `fee`, `effectiveGasPrice` fields against `eth_getTransactionReceipt` for L1 chains where these are populated.
