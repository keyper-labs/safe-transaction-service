# DB Parity Report — Python vs Rust (2026-03-06)

Run date: **2026-03-06 09:23 UTC**
Python DB: `prod-creator-testnet-postgres-clone-testing` (GCloud, Creator Testnet chain 278701)
Rust DB: `localhost:5433/safe_tx_test` (local docker-compose)

**Summary: 16 schema, 1 count, 246 data issues across 12/21 tables.**

---

## Tables with Full Parity (9/21)

| Table | Rows (Py/Rs) | Notes |
|-------|-------------|-------|
| `history_multisigtransaction` | 21/21 | All fields match |
| `history_multisigconfirmation` | 29/29 | All fields match |
| `history_ethereumtx` | 44/43 | -1 indexing lag, matched rows identical |
| `history_ethereumblock` | 44/43 | -1 indexing lag, matched rows identical |
| `history_erc721transfer` | 0/0 | No data |
| `history_moduletransaction` | 0/0 | No data |
| `history_safemessage` | 0/0 | No data |
| `history_safemessageconfirmation` | 0/0 | No data (schema diffs exist) |
| `history_safecontractdelegate` | 0/0 | No data |

---

## Tables with Issues (12/21)

### 1. `history_safecontract` — 5 schema + 15 data diffs

**Schema (5 EXTRA_IN_RUST):**
- `modified` — Rust migration adds `modified` column; Python model does not have it
- `master_copy`, `factory_address`, `setup_data`, `salt_nonce` — Rust-only migration (`20240104_safecontract_creation_fields.sql`); Python stores these in a different way

**Data (15 diffs):**
- `created` — all 15 rows differ. Rust uses `NOW()` at indexing time; Python uses real block discovery time. Example:
  - Python: `2025-12-26 15:08:17.524989 UTC`
  - Rust: `2026-03-06 05:12:33.246722 UTC`

**Root cause:** Rust's `INSERT INTO history_safecontract ... NOW()` sets `created` to indexing time, not the original block timestamp. Python's indexer stores the actual discovery timestamp.

---

### 2. `history_safelaststatus` — 15 data diffs

**Data:**
- `internal_tx_id` — all 15 rows differ (Python=24, Rust=8 for same Safe). Auto-increment sequences are DB-local, so IDs always diverge.

**Root cause:** `internal_tx_id` is a FK to `history_internaltx.id` (BIGSERIAL). Each DB has its own sequence. This is structural — not a bug, but the exact values will never match.

---

### 3. `history_safestatus` — 19 data diffs

**Data:**
- `internal_tx_id` — 19 rows differ for same reason as `safelaststatus` (auto-increment FK).

---

### 4. `history_erc20transfer` — 9 data diffs

**Data:**
- `id` — all 9 matched rows have different auto-increment IDs. All other fields match.

---

### 5. `history_internaltx` — 120 data diffs (most severe)

**Row count:** Python=88, Rust=44 (-44 indexing lag)

**Data diffs (20 sampled matched rows):**

| Column | Issue | Example |
|--------|-------|---------|
| `id` | Auto-increment differs | Python=7, Rust=3 |
| `gas` | Rust stores `0`; Python has real values | Python=50000, Rust=0 |
| `to` | Rust stores Safe address; Python stores `0x000...` | Python=`0x0000...`, Rust=`0x6c5d...` |
| `gas_used` | Rust stores `0`; Python has real values | Python=50000, Rust=0 |
| `call_type` | Rust stores NULL; Python stores `1` (DELEGATECALL) | Python=1, Rust=NULL |
| `timestamp` | Rust uses indexing time; Python uses block time | Python=`2025-12-26`, Rust=`2026-03-06` |

**Root cause:** The Rust `SafeEventsIndexer` doesn't populate `gas`, `gas_used`, `call_type`, or the correct `to` address when creating `history_internaltx` rows from Safe events. It also uses `NOW()` for timestamps instead of the block timestamp. These are **real code bugs** in the Rust indexer.

---

### 6. `history_saferelevanttransaction` — 31 data diffs

**Row count:** Python=40, Rust=24 (-16 indexing lag)

**Data:**
- `id` — auto-increment differs (20 rows)
- `timestamp` — 11 rows use indexing time instead of block time

**Root cause:** Same timestamp issue as `history_internaltx` — Rust uses `NOW()` instead of the real block timestamp.

---

### 7. `history_internaltxdecoded` — 27 data diffs

**Row count:** Python=44, Rust=44 (match)

**Schema:** Rust has extra column `safe_address` (Python does not).

**Data:**
- `arguments` — 16 rows differ. Python stores decoded function parameters (named args); Rust stores raw event data with hex values and topics. Example for `setup()`:
  - Python: `{"_owners": ["0x9CDd..."], "_threshold": 1, "fallbackHandler": "0xf48f..."}`
  - Rust: `{"data": "0x00000...", "topics": ["0x141d..."], "_owners": [...], "address": "0x6c5d...", ...}`
- `function_name` — 11 rows differ. Rust assigns different function names to the same `internal_tx_id` (because IDs diverge).

**Root cause:** The Rust `TxProcessor` stores raw event log data in `arguments` instead of decoded function parameters like Python's `TxProcessor` does. Additionally, since `internal_tx_id` auto-increments differ, the same ID points to different transactions in each DB.

---

### 8. `history_safemastercopy` — 7 data diffs

**Data:**

| Column | Rows | Issue |
|--------|------|-------|
| `deployer` | 4/4 | Python: "Palmera"/"Safe"; Rust: "Safe Ecosystem Foundation"/"Gnosis" |
| `tx_block_number` | 2/4 | Python=111874; Rust=0 |
| `initial_block_number` | 1/4 | Python=19198; Rust=0 |

**Root cause:** Rust seed data uses different deployer names and zeros for block numbers.

---

### 9. `history_proxyfactory` — 2 data diffs

**Data:**
- `tx_block_number` — Python=111874, Rust=111980. Rust indexer scanned further.

---

### 10. `history_indexingstatus` — 1 count + 1 data diff

**Count:** Python=1, Rust=2 (Rust has extra indexing type)
**Data:** `block_number` differs (Python=111874, Rust=111980)

---

### 11. `history_safemessageconfirmation` — 3 schema diffs

- `signature` type mismatch: Python=`bytea`, Rust=`text`
- `safe_message_id` (Python) vs `message_hash` (Rust) — different FK column name
- No data to compare (0 rows)

---

### 12. `tokens_token` — 7 schema diffs

**Schema:**
- `name`: Python=`varchar`, Rust=`text`
- `symbol`: Python=`varchar`, Rust=`text`
- `decimals`: Python=`smallint`, Rust=`integer`
- `logo_uri`: Python=`varchar`, Rust=`text`
- `events_bugged`, `logo`, `copy_price` — Python has these columns, Rust does not

**Data:** Python=5 tokens, Rust=0 (token indexer not yet running)

---

## Classification of Diffs

### Code Bugs (need fixing in Rust)

| ID | Table | Issue | Priority |
|----|-------|-------|----------|
| DB-1 | `history_internaltx` | `gas`, `gas_used` always 0 | HIGH |
| DB-2 | `history_internaltx` | `to` stores Safe address instead of target | HIGH |
| DB-3 | `history_internaltx` | `call_type` always NULL (should be 1=DELEGATECALL) | HIGH |
| DB-4 | `history_internaltx` | `timestamp` uses NOW() instead of block time | HIGH |
| DB-5 | `history_saferelevanttransaction` | `timestamp` uses NOW() instead of block time | HIGH |
| DB-6 | `history_safecontract` | `created` uses NOW() instead of block discovery time | MEDIUM |
| DB-7 | `history_internaltxdecoded` | `arguments` stores raw event data, not decoded params | HIGH |
| DB-8 | `history_safemessageconfirmation` | `signature` column type should be bytea, not text | LOW |

### Seed Data Differences (need seed script update)

| Table | Column | Python | Rust |
|-------|--------|--------|------|
| `history_safemastercopy` | `deployer` | "Palmera"/"Safe" | "Safe Ecosystem Foundation"/"Gnosis" |
| `history_safemastercopy` | `initial_block_number` | 19198 | 0 |
| `history_safemastercopy` | `tx_block_number` | 111874 | 0 |

### Schema Gaps (Rust migration vs Python)

| Table | Issue |
|-------|-------|
| `history_safecontract` | Rust has 5 extra columns (`modified`, `master_copy`, `factory_address`, `setup_data`, `salt_nonce`) |
| `history_internaltxdecoded` | Rust has extra `safe_address` column |
| `tokens_token` | Rust missing `events_bugged`, `logo`, `copy_price` columns; type mismatches on `name`, `symbol`, `decimals`, `logo_uri` |

### Structural (auto-increment IDs — will always differ)

All tables with `id` or `internal_tx_id` columns will show diffs because BIGSERIAL sequences are DB-local. Affected: `history_safelaststatus`, `history_safestatus`, `history_erc20transfer`, `history_internaltx`, `history_saferelevanttransaction`.

---

## How to Reproduce

```bash
# Install psycopg2
python3 -m venv .venv && .venv/bin/pip install psycopg2-binary

# Full run
.venv/bin/python rust-rewrite/scripts/db_parity_check.py

# Focus on one Safe
.venv/bin/python rust-rewrite/scripts/db_parity_check.py \
  --safe 0x6c5Daa84E5dE9AE90Ed25b4d3a268ef0F39177E6

# Specific tables
.venv/bin/python rust-rewrite/scripts/db_parity_check.py \
  --tables history_internaltx,history_multisigtransaction

# Save baseline for future comparison
.venv/bin/python rust-rewrite/scripts/db_parity_check.py \
  --json --save /tmp/db_baseline.json
```
