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

PYTHON_BASE = "https://prod.creator-testnet.keypersafe.xyz"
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
}

# Stable ID keys used to match list items across services (order may differ)
STABLE_ID_KEYS = ["safeTxHash", "txHash", "messageHash", "tokenAddress", "address", "owner"]

# Known Safe candidates on Creator Testnet (EIP-55 checksummed)
CANDIDATE_SAFES = [
    "0x6c5Daa84E5dE9AE90Ed25b4d3a268ef0F39177E6",
    "0xC875A741aB67296D83767c080EF4AA32aF748739",
    "0xa66FC098A2509C084B9A0bCa1eDeBa5097Ea748B",
    "0x124F9E96513CF5fC7E0CE186E61f9D4249724E52",
    "0x5Ca4fF2A3a8a2b4Efd03A827064e70B81F5f1A27",
    "0x789Ed427515C1CE1f2778494964116a66531d0e9",
    "0x0D563124DFa0166Bc87C57b9e76BA86b9A32d899",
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

    def run_all(self, extra_safes: list[str] | None = None, no_discover: bool = False) -> dict:
        print(f"\n{BOLD}══════════════════════════════════════════════{RESET}")
        print(f"{BOLD} API Parity Check — Creator Testnet (278701){RESET}")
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
        if not no_discover:
            discovered = self.discover_test_safes(CANDIDATE_SAFES)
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

def main():
    parser = argparse.ArgumentParser(description="API parity check: Python vs Rust Safe TX service")
    parser.add_argument("--python-url", default=PYTHON_BASE, help="Python service base URL")
    parser.add_argument("--rust-url", default=RUST_BASE, help="Rust service base URL")
    parser.add_argument("--safe", action="append", dest="safes", default=[],
                        metavar="ADDRESS", help="Additional Safe address to test (repeatable)")
    parser.add_argument("--no-discover", action="store_true",
                        help="Skip Safe auto-discovery; only test --safe addresses")
    parser.add_argument("--json", action="store_true", help="Output JSON report")
    parser.add_argument("--save", metavar="FILE",
                        help="Save JSON results to FILE (implies --json)")
    parser.add_argument("--diff-from", metavar="FILE",
                        help="Compare current results against a saved baseline FILE")
    args = parser.parse_args()

    checker = ParityChecker(args.python_url, args.rust_url)
    results = checker.run_all(extra_safes=args.safes, no_discover=args.no_discover)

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
