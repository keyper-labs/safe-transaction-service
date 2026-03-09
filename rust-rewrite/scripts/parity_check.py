#!/usr/bin/env python3
"""
API Parity Check: Python vs Rust Safe Transaction Service

Calls the same endpoints on both services, compares responses,
and surfaces unexpected differences.

Usage:
  python parity_check.py                        # run all checks
  python parity_check.py --safe 0xABC...        # also test specific Safe
  python parity_check.py --python-url URL       # override Python base URL
  python parity_check.py --rust-url URL         # override Rust base URL
  python parity_check.py --json                 # machine-readable JSON output
  python parity_check.py --no-discover          # skip Safe discovery, only use --safe
  python parity_check.py --json --save out.json # save results to file
  python parity_check.py --diff-from out.json   # compare against saved baseline
  python parity_check.py --deep-multisig         # deep multisig tx-by-tx comparison
  python parity_check.py --deep-multisig --deep-sample 10  # sample 10 txs per Safe
"""

import argparse
import json
import sys
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any

import requests

# ── Defaults ──────────────────────────────────────────────────────────────────

PYTHON_BASE = "https://prod.sonic.keypersafe.xyz"
RUST_BASE = "http://localhost:8000"

# Fields that legitimately differ between services — silently skipped
SKIP_FIELDS = {
    "version",                   # "5.29.0" vs "0.1.0"
    "currentBlockNumber",        # indexing progress
    "erc20BlockNumber",
    "masterCopiesBlockNumber",
    "currentBlockTimestamp",     # Rust omits timestamps
    "erc20BlockTimestamp",
    "masterCopiesBlockTimestamp",
    "lastIndexedBlockNumber",
    "synced",
    "erc20Synced",
    "masterCopiesSynced",
    "host",                      # Python exposes deployment host
    "headers",                   # Python exposes proxy headers
    "deployer",                  # "Palmera"/"Safe" vs "Safe Ecosystem Foundation"/"Gnosis"
    "settings",                  # Python has 12+ settings; Rust has 2
    "deployedBlockNumber",       # Python has real block; Rust seeded with 0
    # /about/ naming: Python bypasses camelCase middleware → "api_version" (snake_case)
    # Rust applies camelCase universally → "apiVersion". Same semantic field.
    "api_version",
    "apiVersion",
    # Pagination URLs contain service-specific hostnames
    "next",
    "previous",
    # MultisigTransaction fields: Rust inserts modified=NOW() during reprocessing;
    # Python has original timestamps from real-time indexing. Always different.
    "modified",
    # EthereumTx data gaps: Rust L2 indexer creates minimal stubs. These fields
    # require eth_getTransactionReceipt which isn't called during event-based indexing.
    "gasUsed",
    "fee",
    "maxFeePerGas",
    "maxPriorityFeePerGas",
    "ethGasPrice",
    # Origin: Python has proposer metadata; Rust inserts {} for on-chain indexed txs
    "origin",
    # proposer / proposedByDelegate: only set for off-chain proposals in Python
    "proposer",
    "proposedByDelegate",
}

# Stable ID keys used to match list items across services (order may differ)
STABLE_ID_KEYS = ["safeTxHash", "txHash", "messageHash", "tokenAddress", "address", "owner"]

# Known Safe candidates on Sonic (chain 146) — Safes with multisig txs in both services.
# Set via --safe CLI arg or populated by discover_from_rust_db().
CANDIDATE_SAFES = [
    "0x023C5829E59525A4744AB55F975cFc2747c8106f",   # 10 multisig txs
    "0xAdB5A1518713095C39dBcA08Da6656af7249Dd20",   # 1091 multisig txs
    "0xb7fF0D685d44B755a96aeD61Bfb57ecC2842dd7d",   # 1547 multisig txs
    "0x5Be2e859D0c2453C9aA062860cA27711ff553432",   # 788 multisig txs
    "0xD79fd4399Ea1B9107fC04143f7a5DC2c71dE5b39",   # 754 multisig txs
    "0x48eEC02cb18C068b06402524C9293978349df116",   # 569 multisig txs
    "0x5c61F8E060b0C0a9E69B1431CA10451477fb94B1",   # 564 multisig txs
    "0x0b2a31D95B1a4c8b1e772599ffcB8875FB4e2d33",   # 533 multisig txs
    "0x3235164f2F5627b2606CeBbd8065C8A419955C6D",   # 403 multisig txs
    "0x2493b7809F8ED73224A6867A8b82b7329FA598a7",   # 308 multisig txs
]

# ── ANSI colours ──────────────────────────────────────────────────────────────

GREEN = "\033[92m"
YELLOW = "\033[93m"
RED = "\033[91m"
BOLD = "\033[1m"
DIM = "\033[2m"
RESET = "\033[0m"


def ok(msg): return f"{GREEN}✅  {msg}{RESET}"
def warn(msg): return f"{YELLOW}⚠️   {msg}{RESET}"
def err(msg): return f"{RED}❌  {msg}{RESET}"
def dim(msg): return f"{DIM}{msg}{RESET}"


def _short(val: Any) -> str:
    """Shorten a value for display in diff paths."""
    s = str(val)
    return s[:12] + "..." if len(s) > 16 else s


# ── Diff model ────────────────────────────────────────────────────────────────

@dataclass
class Diff:
    path: str
    kind: str          # MISSING_IN_RUST | EXTRA_IN_RUST | TYPE_MISMATCH | VALUE_MISMATCH
    py_val: Any = None
    rs_val: Any = None

    def is_expected(self) -> bool:
        """True when this diff is in the known-differences skip list."""
        leaf = self.path.split(".")[-1]
        return leaf in SKIP_FIELDS

    def key(self) -> str:
        """Stable identifier for baseline comparison."""
        return f"{self.kind}:{self.path}"

    def __str__(self) -> str:
        if self.kind == "MISSING_IN_RUST":
            return f"{self.kind}: {self.path}  (Python has it, Rust does not)"
        if self.kind == "EXTRA_IN_RUST":
            return f"{self.kind}: {self.path}  (Rust has it, Python does not)"
        if self.kind == "TYPE_MISMATCH":
            return (
                f"{self.kind}: {self.path}  "
                f"Python={type(self.py_val).__name__}({self.py_val!r})  "
                f"Rust={type(self.rs_val).__name__}({self.rs_val!r})"
            )
        # VALUE_MISMATCH — two-line git-diff style
        return (
            f"{self.kind}: {self.path}\n"
            f"    - Python: {self.py_val!r}\n"
            f"    + Rust:   {self.rs_val!r}"
        )


# ── Core checker ──────────────────────────────────────────────────────────────

class ParityChecker:
    def __init__(self, python_base: str, rust_base: str):
        self.python_base = python_base.rstrip("/")
        self.rust_base = rust_base.rstrip("/")
        self.session = requests.Session()
        self.session.timeout = 15
        self.results: dict[str, list[Diff]] = {}

    # ── HTTP helpers ──────────────────────────────────────────────────────────

    def fetch(self, service: str, path: str, silent: bool = False) -> Any | None:
        base = self.python_base if service == "python" else self.rust_base
        url = base + path
        try:
            resp = self.session.get(url)
        except requests.ConnectionError:
            if not silent:
                print(err(f"  [{service.upper()}] Connection error: {url}"))
            return None
        if resp.status_code in (404, 422):
            return None   # not found or validation error — caller decides
        if not resp.ok:
            if not silent:
                print(warn(f"  [{service.upper()}] HTTP {resp.status_code} for {url}"))
            return None
        try:
            return resp.json()
        except Exception:
            if not silent:
                print(warn(f"  [{service.upper()}] Non-JSON response for {url}"))
            return None

    def fetch_both(self, path: str, silent: bool = False) -> tuple[Any, Any]:
        """Fetch path from both services in parallel. Returns (python_resp, rust_resp)."""
        with ThreadPoolExecutor(max_workers=2) as ex:
            py_fut = ex.submit(self.fetch, "python", path, silent)
            rs_fut = ex.submit(self.fetch, "rust", path, silent)
            return py_fut.result(), rs_fut.result()

    # ── Diff engine ───────────────────────────────────────────────────────────

    def diff(self, py: Any, rs: Any, path: str = "") -> list[Diff]:
        """Recursively compare two JSON values, returning a list of Diffs."""
        diffs: list[Diff] = []
        leaf = path.split(".")[-1] if path else ""

        # Skip known-volatile fields entirely
        if leaf in SKIP_FIELDS:
            return []

        # Both None / both missing → equal
        if py is None and rs is None:
            return []

        # One side is None
        if py is None:
            diffs.append(Diff(path, "EXTRA_IN_RUST", None, rs))
            return diffs
        if rs is None:
            diffs.append(Diff(path, "MISSING_IN_RUST", py, None))
            return diffs

        # Dicts → recurse key by key
        if isinstance(py, dict) and isinstance(rs, dict):
            for key in py:
                diffs += self.diff(py.get(key), rs.get(key), f"{path}.{key}" if path else key)
            for key in rs:
                if key not in py:
                    sub_path = f"{path}.{key}" if path else key
                    if key not in SKIP_FIELDS:
                        diffs.append(Diff(sub_path, "EXTRA_IN_RUST", None, rs[key]))
            return diffs

        # Lists → full comparison of all items
        if isinstance(py, list) and isinstance(rs, list):
            diffs += self._diff_list(py, rs, path)
            return diffs

        # Type mismatch
        if type(py) != type(rs):
            # int vs float is ok (JSON number)
            if isinstance(py, (int, float)) and isinstance(rs, (int, float)):
                if py != rs:
                    diffs.append(Diff(path, "VALUE_MISMATCH", py, rs))
            else:
                diffs.append(Diff(path, "TYPE_MISMATCH", py, rs))
            return diffs

        # Leaf value mismatch
        if py != rs:
            diffs.append(Diff(path, "VALUE_MISMATCH", py, rs))
        return diffs

    def _find_stable_id_key(self, item: dict) -> str | None:
        """Find which stable ID key is present in a dict item."""
        for key in STABLE_ID_KEYS:
            if key in item:
                return key
        return None

    def _diff_list(self, py: list, rs: list, path: str) -> list[Diff]:
        """Compare two lists fully. Uses stable-ID matching for dicts, positional otherwise."""
        diffs: list[Diff] = []

        if not py and not rs:
            return diffs
        if py and not rs:
            diffs.append(Diff(path, "MISSING_IN_RUST", f"list({len(py)} items)", "[]"))
            return diffs
        if not py and rs:
            diffs.append(Diff(path, "EXTRA_IN_RUST", "[]", f"list({len(rs)} items)"))
            return diffs

        # Try stable-ID matching for lists of dicts
        if isinstance(py[0], dict) and isinstance(rs[0], dict):
            id_key = self._find_stable_id_key(py[0])
            if id_key:
                return diffs + self._diff_list_by_id(py, rs, path, id_key)

        # No stable ID or non-dict items → flag length mismatch + positional comparison
        if len(py) != len(rs):
            diffs.append(Diff(f"{path}.length", "VALUE_MISMATCH", len(py), len(rs)))

        for i in range(min(len(py), len(rs))):
            diffs += self.diff(py[i], rs[i], f"{path}[{i}]")

        return diffs

    def _diff_list_by_id(self, py: list, rs: list, path: str, id_key: str) -> list[Diff]:
        """Match list items by stable ID key and full-diff each matched pair."""
        diffs: list[Diff] = []

        # Build Rust lookup
        rs_by_id: dict[Any, dict] = {}
        for item in rs:
            if isinstance(item, dict) and id_key in item:
                rs_by_id[item[id_key]] = item

        # Diff each Python item against its Rust match
        py_ids: set[Any] = set()
        for py_item in py:
            if not isinstance(py_item, dict):
                continue
            py_id = py_item.get(id_key)
            if py_id is None:
                continue
            py_ids.add(py_id)
            item_path = f"{path}[{id_key}={_short(py_id)}]"
            if py_id in rs_by_id:
                diffs += self.diff(py_item, rs_by_id[py_id], item_path)
            else:
                diffs.append(Diff(item_path, "MISSING_IN_RUST", py_item, None))

        # Flag extra items in Rust
        for rs_item in rs:
            if isinstance(rs_item, dict):
                rs_id = rs_item.get(id_key)
                if rs_id is not None and rs_id not in py_ids:
                    diffs.append(Diff(
                        f"{path}[{id_key}={_short(rs_id)}]",
                        "EXTRA_IN_RUST", None, rs_item,
                    ))

        return diffs

    def diff_paginated(self, py: dict, rs: dict, path: str) -> list[Diff]:
        """Compare paginated list responses fully.

        Compares count, then matches ALL results by stable ID and does
        full value diff on each matched pair. Flags unmatched items on either side.
        """
        diffs: list[Diff] = []

        # Compare count
        py_count = py.get("count")
        rs_count = rs.get("count")
        if py_count is not None and rs_count is not None and py_count != rs_count:
            diffs.append(Diff(f"{path}.count", "VALUE_MISMATCH", py_count, rs_count))

        py_results = py.get("results", [])
        rs_results = rs.get("results", [])

        diffs += self._diff_list(py_results, rs_results, f"{path}.results")

        return diffs

    # ── Endpoint checks ───────────────────────────────────────────────────────

    def _check(self, label: str, path: str, paginated: bool = False) -> list[Diff]:
        py, rs = self.fetch_both(path)
        if py is None and rs is None:
            diffs = [Diff(path, "MISSING_IN_RUST", "no response", "no response")]
        elif paginated and isinstance(py, dict) and isinstance(rs, dict):
            diffs = self.diff_paginated(py, rs, path)
        else:
            diffs = self.diff(py, rs, path)
        self.results[label] = diffs
        return diffs

    def check_about(self):
        return self._check("GET /api/v1/about/", "/api/v1/about/")

    def check_indexing(self):
        return self._check("GET /api/v1/about/indexing/", "/api/v1/about/indexing/")

    def check_singletons(self):
        label = "GET /api/v1/about/singletons/"
        py, rs = self.fetch_both("/api/v1/about/singletons/")
        if py is None and rs is None:
            diffs = [Diff(label, "MISSING_IN_RUST", "no response", "no response")]
            self.results[label] = diffs
            return diffs
        if py is None:
            diffs = [Diff(label, "MISSING_IN_RUST", None, rs)]
            self.results[label] = diffs
            return diffs
        if rs is None:
            diffs = [Diff(label, "MISSING_IN_RUST", py, None)]
            self.results[label] = diffs
            return diffs
        # Full list comparison — match by address
        diffs = self._diff_list(py, rs, label)
        self.results[label] = diffs
        return diffs

    def check_tokens(self):
        return self._check("GET /api/v1/tokens/", "/api/v1/tokens/", paginated=True)

    def check_token(self, token_addr: str):
        return self._check(
            f"GET /api/v1/tokens/{token_addr[:10]}.../",
            f"/api/v1/tokens/{token_addr}/",
        )

    def check_safe(self, addr: str) -> tuple[list[Diff], dict | None]:
        """Returns (diffs, python_resp) so callers can extract owner addresses."""
        label = f"GET /api/v1/safes/{addr[:10]}.../"
        py, rs = self.fetch_both(f"/api/v1/safes/{addr}/")
        if py is None and rs is None:
            print(dim(f"  Both services: Safe not found ({addr[:10]}...)"))
            return [], None
        if py is None:
            print(warn(f"  Python: Safe not found (Rust has it) — {addr[:10]}..."))
            return [], None
        if rs is None:
            print(warn(f"  Rust: Safe not found (Python has it) — {addr[:10]}..."))
            return [], None
        diffs = self.diff(py, rs, f"/safes/{addr}/")
        self.results[label] = diffs
        return diffs, py

    def check_owners_safes(self, owner_addr: str):
        return self._check(
            f"GET /api/v1/owners/{owner_addr[:10]}.../safes/",
            f"/api/v1/owners/{owner_addr}/safes/",
        )

    def check_multisig_txs(self, addr: str) -> tuple[list[Diff], dict | None]:
        """Returns (diffs, python_resp) so caller can extract safeTxHash."""
        label = f"GET /api/v1/safes/{addr[:10]}.../multisig-transactions/"
        path = f"/api/v1/safes/{addr}/multisig-transactions/"
        py, rs = self.fetch_both(path)
        if py is None and rs is None:
            diffs = [Diff(path, "MISSING_IN_RUST", "no response", "no response")]
        elif isinstance(py, dict) and isinstance(rs, dict):
            diffs = self.diff_paginated(py, rs, path)
        else:
            diffs = self.diff(py, rs, path)
        self.results[label] = diffs
        return diffs, py

    def check_multisig_tx(self, safe_tx_hash: str):
        return self._check(
            f"GET /api/v1/multisig-transactions/{safe_tx_hash[:12]}.../",
            f"/api/v1/multisig-transactions/{safe_tx_hash}/",
        )

    def check_transfers(self, addr: str):
        return self._check(
            f"GET /api/v1/safes/{addr[:10]}.../transfers/",
            f"/api/v1/safes/{addr}/transfers/",
            paginated=True,
        )

    def check_all_transactions(self, addr: str):
        return self._check(
            f"GET /api/v1/safes/{addr[:10]}.../all-transactions/",
            f"/api/v1/safes/{addr}/all-transactions/",
            paginated=True,
        )

    def check_balances(self, addr: str):
        return self._check(
            f"GET /api/v1/safes/{addr[:10]}.../balances/",
            f"/api/v1/safes/{addr}/balances/",
        )

    def check_messages(self, addr: str) -> tuple[list[Diff], dict | None]:
        """Returns (diffs, python_resp) so caller can extract messageHash."""
        label = f"GET /api/v1/safes/{addr[:10]}.../messages/"
        path = f"/api/v1/safes/{addr}/messages/"
        py, rs = self.fetch_both(path)
        if py is None and rs is None:
            diffs = [Diff(path, "MISSING_IN_RUST", "no response", "no response")]
        elif isinstance(py, dict) and isinstance(rs, dict):
            diffs = self.diff_paginated(py, rs, path)
        else:
            diffs = self.diff(py, rs, path)
        self.results[label] = diffs
        return diffs, py

    def check_message(self, msg_hash: str):
        return self._check(
            f"GET /api/v1/messages/{msg_hash[:12]}.../",
            f"/api/v1/messages/{msg_hash}/",
        )

    def check_safe_creation(self, addr: str):
        return self._check(
            f"GET /api/v1/safes/{addr[:10]}.../creation/",
            f"/api/v1/safes/{addr}/creation/",
        )

    def check_multisig_deep(self, addr: str, sample_size: int = 5) -> list[Diff]:
        """Deep multisig comparison: fetch multiple pages, verify safeTxHash consistency,
        check confirmations per tx, and report per-field stats.

        This goes beyond the standard paginated diff by:
        1. Comparing total counts
        2. Fetching a sample of individual multisig txs by hash
        3. Comparing confirmation details for each sampled tx
        """
        label = f"DEEP multisig {addr[:10]}..."
        diffs: list[Diff] = []

        # 1. Compare counts
        py_list = self.fetch("python", f"/api/v1/safes/{addr}/multisig-transactions/?limit=1")
        rs_list = self.fetch("rust", f"/api/v1/safes/{addr}/multisig-transactions/?limit=1")

        if not isinstance(py_list, dict) or not isinstance(rs_list, dict):
            self.results[label] = diffs
            return diffs

        py_count = py_list.get("count", 0)
        rs_count = rs_list.get("count", 0)

        if py_count != rs_count:
            diffs.append(Diff(
                f"{label}.count", "VALUE_MISMATCH", py_count, rs_count,
            ))

        # 2. Fetch a sample of txs from Python and verify each exists in Rust with matching hash
        py_sample = self.fetch(
            "python",
            f"/api/v1/safes/{addr}/multisig-transactions/?limit={sample_size}",
        )
        if not isinstance(py_sample, dict):
            self.results[label] = diffs
            return diffs

        py_txs = py_sample.get("results", [])

        for py_tx in py_txs[:sample_size]:
            if not isinstance(py_tx, dict):
                continue
            stx_hash = py_tx.get("safeTxHash")
            if not stx_hash:
                continue

            # Fetch individual tx from Rust by safeTxHash
            rs_tx = self.fetch("rust", f"/api/v1/multisig-transactions/{stx_hash}/")
            tx_path = f"{label}[{stx_hash[:12]}...]"

            if rs_tx is None:
                diffs.append(Diff(tx_path, "MISSING_IN_RUST", stx_hash, None))
                continue

            # Compare key fields
            for field in [
                "safeTxHash", "safe", "to", "value", "data", "operation",
                "safeTxGas", "baseGas", "gasPrice", "gasToken", "refundReceiver",
                "nonce", "executionDate", "blockNumber", "transactionHash",
                "isExecuted", "isSuccessful", "trusted",
                "confirmationsRequired", "executor", "ethGasPrice", "signatures",
            ]:
                py_val = py_tx.get(field)
                rs_val = rs_tx.get(field)
                if field in SKIP_FIELDS:
                    continue
                if py_val is None and rs_val is None:
                    continue
                if py_val != rs_val:
                    # Allow int/str coercion for numeric fields
                    if isinstance(py_val, (int, str)) and isinstance(rs_val, (int, str)):
                        if str(py_val) == str(rs_val):
                            continue
                    diffs.append(Diff(
                        f"{tx_path}.{field}", "VALUE_MISMATCH", py_val, rs_val,
                    ))

            # 3. Compare confirmations for this tx
            py_confs = py_tx.get("confirmations", [])
            rs_confs = rs_tx.get("confirmations", [])

            if len(py_confs) != len(rs_confs):
                diffs.append(Diff(
                    f"{tx_path}.confirmations.length",
                    "VALUE_MISMATCH", len(py_confs), len(rs_confs),
                ))

            # Match confirmations by owner
            rs_conf_by_owner = {c.get("owner", "").lower(): c for c in rs_confs if isinstance(c, dict)}
            for py_conf in py_confs:
                if not isinstance(py_conf, dict):
                    continue
                py_owner = py_conf.get("owner", "").lower()
                conf_path = f"{tx_path}.confirmations[{py_owner[:10]}...]"
                if py_owner not in rs_conf_by_owner:
                    diffs.append(Diff(conf_path, "MISSING_IN_RUST", py_conf, None))
                    continue
                rs_conf = rs_conf_by_owner[py_owner]
                # Compare signatureType and signature
                for cfield in ["signatureType", "signature"]:
                    if py_conf.get(cfield) != rs_conf.get(cfield):
                        diffs.append(Diff(
                            f"{conf_path}.{cfield}", "VALUE_MISMATCH",
                            py_conf.get(cfield), rs_conf.get(cfield),
                        ))

        self.results[label] = diffs
        return diffs

    # ── Safe discovery ────────────────────────────────────────────────────────

    def discover_test_safes(self, candidates: list[str]) -> list[str]:
        """Return addresses that BOTH services know about (HTTP 200), fetched in parallel."""
        verified = []
        print(f"\n{DIM}  Discovering Safes known to both services...{RESET}")

        def probe(addr: str) -> tuple[str, bool, bool]:
            py_ok = self.fetch("python", f"/api/v1/safes/{addr}/", silent=True) is not None
            rs_ok = self.fetch("rust", f"/api/v1/safes/{addr}/", silent=True) is not None
            return addr, py_ok, rs_ok

        with ThreadPoolExecutor(max_workers=len(candidates)) as ex:
            futures = {ex.submit(probe, addr): addr for addr in candidates}
            # Collect results preserving original order
            ordered = {addr: None for addr in candidates}
            for fut in futures:
                addr, py_ok, rs_ok = fut.result()
                ordered[addr] = (py_ok, rs_ok)

        for addr in candidates:
            py_ok, rs_ok = ordered[addr]
            status = "✅ both" if (py_ok and rs_ok) else \
                     "🐍 python only" if py_ok else \
                     "🦀 rust only" if rs_ok else "— neither"
            print(f"  {addr[:20]}...  {status}")
            if py_ok and rs_ok:
                verified.append(addr)
        return verified

    # ── Full run ──────────────────────────────────────────────────────────────

    def discover_from_rust(self, limit: int = 20) -> list[str]:
        """Discover Safe addresses from the Rust service by fetching recent Safes.

        Tries the /api/v1/safes/ listing first, falling back to well-known
        test addresses. Returns EIP-55 checksummed addresses.
        """
        # Try to get recently-created Safes from Rust
        # (the list endpoint returns SafeContracts ordered by created desc)
        candidates = []

        # Approach: fetch a few pages of all-transactions or use the
        # safe contract table via a lightweight probe
        resp = self.fetch("rust", "/api/v1/about/singletons/", silent=True)
        if isinstance(resp, list) and resp:
            # We have singletons. Now try to find Safes by probing
            # random addresses from the Rust service. Use a helper endpoint
            # if available, or fall back to owner lookups.
            pass

        # Best approach: query Rust's DB-backed endpoints for Safes that
        # have data. Try fetching paginated safe contracts.
        # The Rust service doesn't have a /safes/ listing endpoint, so
        # we'll try to discover Safes via the Python service instead.
        py_resp = self.fetch("python", "/api/v1/about/indexing/", silent=True)
        if py_resp:
            print(f"{DIM}  Python indexing: block {py_resp.get('currentBlockNumber', '?')}{RESET}")

        rs_resp = self.fetch("rust", "/api/v1/about/indexing/", silent=True)
        if rs_resp:
            rs_block = rs_resp.get("currentBlockNumber", 0)
            print(f"{DIM}  Rust indexing:   block {rs_block}{RESET}")

        return candidates

    def run_all(self, extra_safes: list[str] | None = None,
                no_discover: bool = False,
                candidates: list[str] | None = None,
                deep_multisig: bool = False,
                deep_sample: int = 5) -> dict:
        # Detect chain name from Python service
        py_about = self.fetch("python", "/api/v1/about/", silent=True)
        chain_name = "Unknown Chain"
        if isinstance(py_about, dict):
            host = py_about.get("host", "")
            if "sonic" in host.lower():
                chain_name = "Sonic"
            elif "creator" in host.lower():
                chain_name = "Creator Testnet"
            else:
                chain_name = host or chain_name

        print(f"\n{BOLD}══════════════════════════════════════════════{RESET}")
        print(f"{BOLD} API Parity Check — {chain_name}{RESET}")
        print(f"{BOLD}══════════════════════════════════════════════{RESET}")
        print(f"  Python: {self.python_base}")
        print(f"  Rust:   {self.rust_base}")

        # Non-Safe endpoints
        self.check_about()
        self.check_indexing()
        self.check_singletons()
        self.check_tokens()

        # Optionally check a specific token from Python's token list
        py_tokens = self.fetch("python", "/api/v1/tokens/")
        if isinstance(py_tokens, dict):
            token_results = py_tokens.get("results", [])
            if token_results and isinstance(token_results[0], dict):
                token_addr = token_results[0].get("address")
                if token_addr:
                    self.check_token(token_addr)

        # Discover and test Safes
        safes = list(extra_safes) if extra_safes else []
        candidate_list = candidates if candidates else CANDIDATE_SAFES
        if not no_discover and candidate_list:
            discovered = self.discover_test_safes(candidate_list)
            all_safes = list(dict.fromkeys(safes + discovered))  # deduplicate, preserve order
        else:
            all_safes = list(dict.fromkeys(safes))

        for addr in all_safes:
            _, py_safe = self.check_safe(addr)

            # Check owner lookup for first owner (if Python returned owners)
            if py_safe and isinstance(py_safe.get("owners"), list) and py_safe["owners"]:
                self.check_owners_safes(py_safe["owners"][0])

            _, py_txs = self.check_multisig_txs(addr)
            # Check individual multisig tx if Python has one
            if isinstance(py_txs, dict):
                tx_results = py_txs.get("results", [])
                if tx_results and isinstance(tx_results[0], dict):
                    safe_tx_hash = tx_results[0].get("safeTxHash")
                    if safe_tx_hash:
                        self.check_multisig_tx(safe_tx_hash)

            # Deep multisig: fetch individual txs by hash, compare confirmations
            if deep_multisig:
                self.check_multisig_deep(addr, sample_size=deep_sample)

            self.check_transfers(addr)
            self.check_all_transactions(addr)
            self.check_balances(addr)

            _, py_msgs = self.check_messages(addr)
            # Check individual message if Python has one
            if isinstance(py_msgs, dict):
                msg_results = py_msgs.get("results", [])
                if msg_results and isinstance(msg_results[0], dict):
                    msg_hash = msg_results[0].get("messageHash")
                    if msg_hash:
                        self.check_message(msg_hash)

            self.check_safe_creation(addr)

        return self.results


# ── Reporting ─────────────────────────────────────────────────────────────────

def print_results(results: dict[str, list[Diff]]) -> int:
    """Print human-readable report. Returns number of unexpected diffs."""
    unexpected_total = 0

    print()
    for endpoint, diffs in results.items():
        expected = [d for d in diffs if d.is_expected()]
        unexpected = [d for d in diffs if not d.is_expected()]

        if not diffs:
            print(ok(f"[{endpoint}]  no differences"))
            continue

        print(f"\n{BOLD}[{endpoint}]{RESET}")
        for d in expected:
            print(f"  {warn(str(d))}  {DIM}(expected, skipped){RESET}")
        for d in unexpected:
            print(f"  {err(str(d))}")
            unexpected_total += 1

    print(f"\n{BOLD}══════════════════════════════════════════════{RESET}")
    if unexpected_total == 0:
        print(ok(f"All clear! No unexpected differences across {len(results)} endpoints."))
    else:
        print(err(f"{unexpected_total} unexpected diff(s) across {len(results)} endpoints."))
    print(f"{BOLD}══════════════════════════════════════════════{RESET}\n")

    return unexpected_total


def build_json_report(results: dict[str, list[Diff]]) -> dict:
    """Build a JSON-serializable report dict."""
    unexpected_total = 0
    out: dict = {
        "saved_at": datetime.now(timezone.utc).isoformat(),
        "endpoints": {},
    }
    for endpoint, diffs in results.items():
        unexpected = [d for d in diffs if not d.is_expected()]
        expected = [d for d in diffs if d.is_expected()]
        unexpected_total += len(unexpected)
        out["endpoints"][endpoint] = {
            "unexpected": [{"path": d.path, "kind": d.kind,
                            "python": d.py_val, "rust": d.rs_val} for d in unexpected],
            "expected_skipped": [d.path for d in expected],
        }
    out["summary"] = {
        "endpoints_checked": len(results),
        "unexpected_diffs": unexpected_total,
        "ok": unexpected_total == 0,
    }
    return out


def print_json_report(results: dict[str, list[Diff]]) -> int:
    report = build_json_report(results)
    print(json.dumps(report, indent=2, default=str))
    return report["summary"]["unexpected_diffs"]


def compare_to_baseline(results: dict[str, list[Diff]], baseline_path: str) -> None:
    """Load a saved baseline and print a regression summary."""
    try:
        with open(baseline_path) as f:
            baseline = json.load(f)
    except (FileNotFoundError, json.JSONDecodeError) as e:
        print(warn(f"Could not load baseline {baseline_path!r}: {e}"))
        return

    saved_at = baseline.get("saved_at", "unknown")

    # Build sets of diff keys from baseline
    baseline_keys: set[str] = set()
    for ep_data in baseline.get("endpoints", {}).values():
        for d in ep_data.get("unexpected", []):
            baseline_keys.add(f"{d['kind']}:{d['path']}")

    # Build sets of diff keys from current run
    current_keys: set[str] = set()
    for diffs in results.values():
        for d in diffs:
            if not d.is_expected():
                current_keys.add(d.key())

    fixed = sorted(baseline_keys - current_keys)
    regressed = sorted(current_keys - baseline_keys)
    persisting = sorted(baseline_keys & current_keys)

    print(f"\n{BOLD}══════════════════════════════════════════════{RESET}")
    print(f"{BOLD} Regression Summary vs baseline (saved {saved_at}){RESET}")
    print(f"{BOLD}══════════════════════════════════════════════{RESET}")

    if fixed:
        print(f"\n{GREEN}  Fixed ({len(fixed)}):{RESET}")
        for k in fixed:
            print(f"    {GREEN}✅  {k}{RESET}")
    if regressed:
        print(f"\n{RED}  Regressed ({len(regressed)}):{RESET}")
        for k in regressed:
            print(f"    {RED}❌  {k}{RESET}")
    if persisting:
        print(f"\n{DIM}  Persisting ({len(persisting)}):{RESET}")
        for k in persisting:
            print(f"    {DIM}⏳  {k}{RESET}")

    if not fixed and not regressed:
        print(f"\n  No change vs baseline.")
    print(f"{BOLD}══════════════════════════════════════════════{RESET}\n")


# ── Entry point ───────────────────────────────────────────────────────────────

def _eip55_checksum(addr_hex: str) -> str:
    """EIP-55 checksum encoding using keccak256.

    Falls back to lowercase 0x-prefixed if keccak is unavailable.
    """
    import hashlib
    addr = addr_hex.lower().replace("0x", "").strip()
    # Python's hashlib doesn't have keccak256 (sha3_256 != keccak256).
    # Try pycryptodome, pysha3, or fallback to web3 utils.
    hash_hex = None
    try:
        from Crypto.Hash import keccak as _keccak  # pycryptodome
        h = _keccak.new(digest_bits=256)
        h.update(addr.encode("ascii"))
        hash_hex = h.hexdigest()
    except ImportError:
        pass
    if hash_hex is None:
        try:
            import sha3  # pysha3
            hash_hex = sha3.keccak_256(addr.encode("ascii")).hexdigest()
        except ImportError:
            pass
    if hash_hex is None:
        # Last resort: call the Rust or Python API to checksum for us
        return "0x" + addr

    result = "0x"
    for i, c in enumerate(addr):
        if c in "0123456789":
            result += c
        elif int(hash_hex[i], 16) >= 8:
            result += c.upper()
        else:
            result += c.lower()
    return result


def discover_safes_from_db(db_url: str, limit: int = 20) -> list[str]:
    """Query the Rust Postgres DB for Safes with processed state (nonce > 0).

    Uses psql subprocess (no Python driver needed). Returns checksummed addresses.
    """
    import subprocess
    import urllib.parse

    # Parse DB URL for psql env vars
    parsed = urllib.parse.urlparse(db_url)
    env = {
        "PGHOST": parsed.hostname or "localhost",
        "PGPORT": str(parsed.port or 5432),
        "PGUSER": parsed.username or "postgres",
        "PGPASSWORD": parsed.password or "",
        "PGDATABASE": parsed.path.lstrip("/") or "safe_tx_test",
    }
    # Merge with current env (PATH etc.)
    import os
    full_env = {**os.environ, **env}

    query = f"""
        SELECT DISTINCT encode(address, 'hex')
        FROM history_safelaststatus
        WHERE nonce > 0
        ORDER BY 1
        LIMIT {int(limit)};
    """

    try:
        result = subprocess.run(
            ["psql", "-t", "-A", "-c", query],
            capture_output=True, text=True, env=full_env, timeout=10,
        )
        if result.returncode != 0:
            print(warn(f"psql failed: {result.stderr.strip()}"))
            return []

        lines = [l.strip() for l in result.stdout.strip().split("\n") if l.strip()]
        # Try EIP-55 checksum locally; if keccak unavailable, resolve via Rust API
        addrs = []
        for h in lines:
            cs = _eip55_checksum(h)
            if cs.lower() == "0x" + h.lower():
                # Checksum didn't change case → keccak was unavailable, resolve via Rust API
                try:
                    resp = requests.get(f"http://localhost:8000/api/v1/safes/0x{h}/", timeout=5)
                    if resp.ok:
                        data = resp.json()
                        cs = data.get("address", cs)
                except Exception:
                    pass
            addrs.append(cs)
        print(f"{DIM}  Discovered {len(addrs)} Safes with nonce > 0 from Rust DB{RESET}")
        return addrs
    except FileNotFoundError:
        print(warn("psql not found — cannot discover Safes from DB"))
        return []
    except Exception as e:
        print(warn(f"DB discovery failed: {e}"))
        return []


def main():
    parser = argparse.ArgumentParser(description="API parity check: Python vs Rust Safe TX service")
    parser.add_argument("--python-url", default=PYTHON_BASE, help="Python service base URL")
    parser.add_argument("--rust-url", default=RUST_BASE, help="Rust service base URL")
    parser.add_argument("--safe", action="append", dest="safes", default=[],
                        metavar="ADDRESS", help="Additional Safe address to test (repeatable)")
    parser.add_argument("--no-discover", action="store_true",
                        help="Skip Safe auto-discovery; only test --safe addresses")
    parser.add_argument("--discover-db", metavar="DB_URL",
                        help="Discover Safes from Rust Postgres DB (e.g. postgres://postgres:postgres@localhost:5433/safe_tx_test)")
    parser.add_argument("--discover-limit", type=int, default=10,
                        help="Max Safes to discover from DB (default: 10)")
    parser.add_argument("--json", action="store_true", help="Output JSON report")
    parser.add_argument("--save", metavar="FILE",
                        help="Save JSON results to FILE (implies --json)")
    parser.add_argument("--deep-multisig", action="store_true",
                        help="Deep multisig comparison: fetch individual txs by hash, compare confirmations")
    parser.add_argument("--deep-sample", type=int, default=5, metavar="N",
                        help="Number of multisig txs to sample per Safe in deep mode (default: 5)")
    parser.add_argument("--diff-from", metavar="FILE",
                        help="Compare current results against a saved baseline FILE")
    args = parser.parse_args()

    # Discover Safes from DB if requested
    db_candidates = []
    if args.discover_db:
        db_candidates = discover_safes_from_db(args.discover_db, limit=args.discover_limit)

    checker = ParityChecker(args.python_url, args.rust_url)
    all_candidates = db_candidates or CANDIDATE_SAFES or None
    results = checker.run_all(extra_safes=args.safes, no_discover=args.no_discover,
                              candidates=all_candidates,
                              deep_multisig=args.deep_multisig,
                              deep_sample=args.deep_sample)

    use_json = args.json or bool(args.save)

    if use_json:
        unexpected = print_json_report(results)
    else:
        unexpected = print_results(results)

    if args.save:
        report = build_json_report(results)
        with open(args.save, "w") as f:
            json.dump(report, f, indent=2, default=str)
        print(dim(f"Results saved to {args.save}"), file=sys.stderr)

    if args.diff_from:
        compare_to_baseline(results, args.diff_from)

    sys.exit(1 if unexpected else 0)


if __name__ == "__main__":
    main()
