#!/usr/bin/env python3
"""
Parity Agent: Comprehensive equivalence checker for Django vs Rust Safe Transaction Service.

Orchestrates API, DB, write-endpoint, filter, error, and pagination parity checks
into a single unified report.

Usage:
  # Full check (API + DB + writes + filters + errors + pagination)
  python parity_agent.py

  # API-only or DB-only
  python parity_agent.py --suite api
  python parity_agent.py --suite db

  # Specific suites
  python parity_agent.py --suite api,filters,errors

  # Custom service URLs
  python parity_agent.py --python-url https://prod.sonic.keypersafe.xyz --rust-url http://localhost:8000

  # Save unified report + compare to baseline
  python parity_agent.py --json --save report.json
  python parity_agent.py --diff-from report.json

  # Watch mode: re-run every N minutes
  python parity_agent.py --watch 5

  # Test specific Safe addresses
  python parity_agent.py --safe 0xABC...

  # Verbose: show all diffs, not just summaries
  python parity_agent.py -v
"""

import argparse
import json
import os
import sys
import time
import traceback
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

import requests

# ── Defaults ──────────────────────────────────────────────────────────────────

PYTHON_BASE = "https://prod.sonic.keypersafe.xyz"
RUST_BASE = "http://localhost:8000"
PYTHON_DSN = "postgres://postgres:28K1llQpyk01RmfOgvMAzW5WbOM409z1@104.199.5.23:5432/postgres_sonic_migration"
RUST_DSN = "postgres://postgres:28K1llQpyk01RmfOgvMAzW5WbOM409z1@34.38.61.238:5432/sonic_rust"

CANDIDATE_SAFES = [
    "0x023C5829E59525A4744AB55F975cFc2747c8106f",
    "0xAdB5A1518713095C39dBcA08Da6656af7249Dd20",
    "0xb7fF0D685d44B755a96aeD61Bfb57ecC2842dd7d",
    "0x5Be2e859D0c2453C9aA062860cA27711ff553432",
    "0xD79fd4399Ea1B9107fC04143f7a5DC2c71dE5b39",
    "0x48eEC02cb18C068b06402524C9293978349df116",
    "0x5c61F8E060b0C0a9E69B1431CA10451477fb94B1",
    "0x0b2a31D95B1a4c8b1e772599ffcB8875FB4e2d33",
    "0x3235164f2F5627b2606CeBbd8065C8A419955C6D",
    "0x2493b7809F8ED73224A6867A8b82b7329FA598a7",
]

# Fields that legitimately differ between services
SKIP_FIELDS = {
    "version", "currentBlockNumber", "erc20BlockNumber",
    "masterCopiesBlockNumber", "currentBlockTimestamp",
    "erc20BlockTimestamp", "masterCopiesBlockTimestamp",
    "lastIndexedBlockNumber", "synced", "erc20Synced",
    "masterCopiesSynced", "host", "headers", "deployer",
    "settings", "deployedBlockNumber", "api_version", "apiVersion",
    "next", "previous", "modified", "gasUsed", "fee",
    "maxFeePerGas", "maxPriorityFeePerGas", "ethGasPrice",
    "origin", "proposer", "proposedByDelegate",
}

ALL_SUITES = ["api", "db", "filters", "errors", "pagination", "writes", "perf"]

HISTORY_DIR = Path(__file__).parent / "parity_history"

# ── ANSI colours ──────────────────────────────────────────────────────────────

GREEN = "\033[92m"
YELLOW = "\033[93m"
RED = "\033[91m"
CYAN = "\033[96m"
BOLD = "\033[1m"
DIM = "\033[2m"
RESET = "\033[0m"


def ok(msg): return f"{GREEN}{msg}{RESET}"
def warn(msg): return f"{YELLOW}{msg}{RESET}"
def err(msg): return f"{RED}{msg}{RESET}"
def dim(msg): return f"{DIM}{msg}{RESET}"
def header(msg): return f"{CYAN}{BOLD}{msg}{RESET}"


# ── Indexing status ───────────────────────────────────────────────────────────

@dataclass
class IndexingStatus:
    """Tracks Rust indexing progress relative to Python. Used to auto-downgrade
    issues that are likely caused by incomplete indexing rather than code bugs."""
    erc20_pct: float = 100.0
    master_copies_pct: float = 100.0
    chain_head_pct: float = 100.0

    @property
    def is_synced(self) -> bool:
        return self.erc20_pct >= 90.0 and self.master_copies_pct >= 90.0

    @classmethod
    def from_indexing_responses(cls, py_idx: dict | None, rs_idx: dict | None) -> "IndexingStatus":
        if not isinstance(py_idx, dict) or not isinstance(rs_idx, dict):
            return cls()  # assume synced if we can't tell
        def pct(key):
            py_v = py_idx.get(key)
            rs_v = rs_idx.get(key)
            if isinstance(py_v, (int, float)) and isinstance(rs_v, (int, float)) and py_v > 0:
                return min(rs_v / py_v * 100, 100.0)
            return 100.0
        return cls(
            erc20_pct=pct("erc20BlockNumber"),
            master_copies_pct=pct("masterCopiesBlockNumber"),
            chain_head_pct=pct("currentBlockNumber"),
        )


# ── Diff model ────────────────────────────────────────────────────────────────

@dataclass
class Issue:
    suite: str           # api, db, filters, errors, pagination, writes, perf
    category: str        # endpoint group or table name
    severity: str        # CRITICAL, HIGH, MEDIUM, LOW, INFO
    kind: str            # specific issue type
    detail: str          # human-readable description
    py_val: Any = None
    rs_val: Any = None

    def key(self) -> str:
        return f"{self.suite}:{self.category}:{self.kind}:{self.detail[:80]}"

    def __str__(self) -> str:
        sev_colors = {
            "CRITICAL": RED, "HIGH": RED, "MEDIUM": YELLOW,
            "LOW": DIM, "INFO": DIM,
        }
        c = sev_colors.get(self.severity, "")
        line = f"[{self.severity}] {self.kind}: {self.detail}"
        if self.py_val is not None or self.rs_val is not None:
            py_s = _short(self.py_val) if self.py_val is not None else "N/A"
            rs_s = _short(self.rs_val) if self.rs_val is not None else "N/A"
            line += f"\n      Python: {py_s}\n      Rust:   {rs_s}"
        return f"{c}{line}{RESET}"


def _short(val: Any, max_len: int = 120) -> str:
    s = str(val)
    return s[:max_len] + "..." if len(s) > max_len else s


# ── Grouped issues (dedup) ───────────────────────────────────────────────────

SEV_ORDER = {"CRITICAL": 0, "HIGH": 1, "MEDIUM": 2, "LOW": 3, "INFO": 4}


@dataclass
class GroupedIssue:
    """Collapsed group of similar issues for display dedup."""
    suite: str
    category: str
    kind: str
    count: int
    fields: list[str]
    severity: str
    samples: list[Issue]

    def __str__(self) -> str:
        sev_colors = {"CRITICAL": RED, "HIGH": RED, "MEDIUM": YELLOW, "LOW": DIM, "INFO": DIM}
        c = sev_colors.get(self.severity, "")
        field_str = ", ".join(self.fields[:5])
        if len(self.fields) > 5:
            field_str += f", +{len(self.fields) - 5} more"
        return f"{c}[{self.severity}] {self.kind} x{self.count}: {field_str}{RESET}"


def group_issues(issues: list[Issue]) -> list[GroupedIssue]:
    """Group issues by (suite, category, kind) and collapse field-level diffs."""
    groups: dict[tuple[str, str, str], list[Issue]] = defaultdict(list)
    for iss in issues:
        groups[(iss.suite, iss.category, iss.kind)].append(iss)

    result = []
    for (suite, category, kind), group in groups.items():
        fields = []
        seen: set[str] = set()
        for iss in group:
            leaf = iss.detail.rsplit(".", 1)[-1] if "." in iss.detail else iss.detail
            if "[" in leaf:
                leaf = leaf.split("[")[0] or leaf
            if leaf not in seen:
                seen.add(leaf)
                fields.append(leaf)

        worst_sev = min(group, key=lambda i: SEV_ORDER.get(i.severity, 5)).severity
        result.append(GroupedIssue(
            suite=suite, category=category, kind=kind,
            count=len(group), fields=fields, severity=worst_sev,
            samples=group[:3],
        ))

    result.sort(key=lambda g: (SEV_ORDER.get(g.severity, 5), -g.count))
    return result


# ── HTTP helpers ──────────────────────────────────────────────────────────────

class HttpClient:
    def __init__(self, python_base: str, rust_base: str, timeout: int = 15):
        self.python_base = python_base.rstrip("/")
        self.rust_base = rust_base.rstrip("/")
        self.session = requests.Session()
        self.timeout = timeout

    def get(self, service: str, path: str, params: dict | None = None,
            silent: bool = False, retries: int = 0) -> tuple[int | None, Any]:
        """Returns (status_code, json_body_or_None).

        For heavy endpoints (balances, large transfer lists) the caller can
        set ``retries > 0`` to retry on timeout with a longer deadline.
        """
        base = self.python_base if service == "python" else self.rust_base
        url = base + path
        attempts = 1 + retries
        for attempt in range(attempts):
            extra_timeout = self.timeout * (attempt + 1)  # 15, 30, 45 …
            try:
                resp = self.session.get(url, params=params, timeout=extra_timeout)
                try:
                    body = resp.json()
                except Exception:
                    body = None
                return resp.status_code, body
            except requests.ConnectionError:
                if not silent:
                    print(err(f"  Connection error: {url}"))
                return None, None
            except requests.Timeout:
                if attempt < attempts - 1:
                    continue  # retry with longer timeout
                if not silent:
                    print(err(f"  Timeout: {url}"))
                return None, None

    def get_both(self, path: str, params: dict | None = None,
                 silent: bool = False,
                 retries: int = 0) -> tuple[tuple[int | None, Any], tuple[int | None, Any]]:
        """Fetch from both services in parallel."""
        with ThreadPoolExecutor(max_workers=2) as ex:
            py_fut = ex.submit(self.get, "python", path, params, silent, retries)
            rs_fut = ex.submit(self.get, "rust", path, params, silent, retries)
            return py_fut.result(), rs_fut.result()

    def post(self, service: str, path: str, data: dict | None = None,
             json_data: dict | None = None) -> tuple[int | None, Any]:
        base = self.python_base if service == "python" else self.rust_base
        url = base + path
        try:
            resp = self.session.post(url, data=data, json=json_data, timeout=self.timeout)
            try:
                body = resp.json()
            except Exception:
                body = None
            return resp.status_code, body
        except (requests.ConnectionError, requests.Timeout):
            return None, None

    def delete(self, service: str, path: str) -> tuple[int | None, Any]:
        base = self.python_base if service == "python" else self.rust_base
        url = base + path
        try:
            resp = self.session.delete(url, timeout=self.timeout)
            try:
                body = resp.json()
            except Exception:
                body = None
            return resp.status_code, body
        except (requests.ConnectionError, requests.Timeout):
            return None, None

    def timed_get(self, service: str, path: str,
                  params: dict | None = None) -> tuple[int | None, Any, float]:
        """Returns (status_code, body, elapsed_seconds)."""
        base = self.python_base if service == "python" else self.rust_base
        url = base + path
        try:
            start = time.monotonic()
            resp = self.session.get(url, params=params, timeout=self.timeout)
            elapsed = time.monotonic() - start
            try:
                body = resp.json()
            except Exception:
                body = None
            return resp.status_code, body, elapsed
        except (requests.ConnectionError, requests.Timeout):
            return None, None, 0.0


# Stable ID keys used to match list items across services (order may differ).
# transferId is first because it is unique per transfer row — txHash is NOT
# unique (multiple transfers can share the same tx).  safeTxHash is unique for
# multisig txs.  The engine picks the FIRST key that is present in the item.
STABLE_ID_KEYS = ["transferId", "safeTxHash", "messageHash", "address", "owner", "txHash", "tokenAddress"]

# Known-bug field patterns: diffs on these fields are downgraded to LOW
# because the root cause is already documented and tracked separately.
KNOWN_BUG_FIELDS = {
    "dataDecoded":            "BUG-23: no ABI fetcher",
    "executor":               "BUG-23: missing receipt data",
    "confirmationsRequired":  "BUG-21: SafeStatus gap",
}

# Fields inside tokenInfo that differ due to different token-list sources,
# not due to code bugs.  Diffs here are reported separately and aggregated.
TOKEN_INFO_FIELDS = {"name", "symbol", "decimals", "logoUri", "trusted", "type"}

# Timestamp fields where Python stores server-time (auto_now_add) and Rust
# stores block-header timestamp.  These always differ:
#   - Near chain head: ~30s clock skew
#   - Indexer lag: minutes to hours
#   - Proposed-then-executed txs: hours to days (proposal time vs execution block time)
# All submissionDate diffs are classified as CLOCK_SOURCE_DIFF (LOW).
CLOCK_SOURCE_TIMESTAMP_FIELDS = {"submissionDate"}


# ── JSON diff engine ─────────────────────────────────────────────────────────

def _find_stable_key(item: dict) -> str | None:
    """Find which stable ID key is present in a dict item."""
    for key in STABLE_ID_KEYS:
        if key in item:
            return key
    return None


def json_diff(py: Any, rs: Any, path: str = "", skip: set | None = None) -> list[dict]:
    """Recursively diff two JSON values. Returns list of {path, kind, py, rs}.

    For lists of dicts, uses stable-ID matching (transferId, safeTxHash, etc.)
    instead of positional comparison to avoid false positives when ordering differs.

    Diffs inside ``tokenInfo.*`` are tagged with kind=TOKEN_METADATA_MISMATCH.
    Diffs on known-bug fields (dataDecoded, executor, …) are tagged with
    kind=KNOWN_BUG so they can be reported at lower severity.
    """
    skip = skip or SKIP_FIELDS
    diffs = []
    leaf = path.split(".")[-1] if path else ""
    if leaf in skip:
        return []

    if py is None and rs is None:
        return []
    if py is None:
        kind = _classify_kind("EXTRA_IN_RUST", path, leaf)
        return [{"path": path, "kind": kind, "py": None, "rs": rs}]
    if rs is None:
        kind = _classify_kind("MISSING_IN_RUST", path, leaf)
        return [{"path": path, "kind": kind, "py": py, "rs": None}]

    if isinstance(py, dict) and isinstance(rs, dict):
        for k in py:
            diffs += json_diff(py.get(k), rs.get(k), f"{path}.{k}" if path else k, skip)
        for k in rs:
            if k not in py and k not in skip:
                sub = f"{path}.{k}" if path else k
                kind = _classify_kind("EXTRA_IN_RUST", sub, k)
                diffs.append({"path": sub, "kind": kind, "py": None, "rs": rs[k]})
        return diffs

    if isinstance(py, list) and isinstance(rs, list):
        diffs += _diff_list(py, rs, path, skip)
        return diffs

    if type(py) != type(rs):
        if isinstance(py, (int, float)) and isinstance(rs, (int, float)):
            if py != rs:
                kind = _classify_kind("VALUE_MISMATCH", path, leaf)
                diffs.append({"path": path, "kind": kind, "py": py, "rs": rs})
        else:
            kind = _classify_kind("TYPE_MISMATCH", path, leaf)
            diffs.append({"path": path, "kind": kind, "py": py, "rs": rs})
        return diffs

    if py != rs:
        # Clock-source diff: Python uses server auto_now_add, Rust uses block
        # timestamp.  These always differ and are not actionable bugs.
        if leaf in CLOCK_SOURCE_TIMESTAMP_FIELDS:
            diffs.append({"path": path, "kind": "CLOCK_SOURCE_DIFF", "py": py, "rs": rs})
            return diffs
        kind = _classify_kind("VALUE_MISMATCH", path, leaf)
        diffs.append({"path": path, "kind": kind, "py": py, "rs": rs})
    return diffs


def _timestamp_delta_seconds(a: str, b: str) -> float | None:
    """Parse two ISO-8601 timestamps and return absolute delta in seconds, or None on failure."""
    try:
        ta = datetime.fromisoformat(a.replace("Z", "+00:00"))
        tb = datetime.fromisoformat(b.replace("Z", "+00:00"))
        return abs((ta - tb).total_seconds())
    except (ValueError, TypeError):
        return None


def _classify_kind(base_kind: str, path: str, leaf: str) -> str:
    """Re-classify a diff kind based on where it occurred in the JSON tree."""
    # tokenInfo sub-fields → token metadata mismatch (different token DB sources)
    if ".tokenInfo." in path or path.endswith(".tokenInfo"):
        return "TOKEN_METADATA_MISMATCH"
    # Known-bug fields
    if leaf in KNOWN_BUG_FIELDS:
        return "KNOWN_BUG"
    return base_kind


def _diff_list(py: list, rs: list, path: str, skip: set) -> list[dict]:
    """Compare two lists using stable-ID matching for dicts, positional for scalars."""
    diffs = []

    if not py and not rs:
        return diffs

    # Try stable-ID matching for lists of dicts
    if py and rs and isinstance(py[0], dict) and isinstance(rs[0], dict):
        id_key = _find_stable_key(py[0])
        if id_key:
            return _diff_list_by_id(py, rs, path, id_key, skip)

    # Fallback: length mismatch only (no positional noise)
    if len(py) != len(rs):
        diffs.append({"path": f"{path}.length", "kind": "VALUE_MISMATCH",
                      "py": len(py), "rs": len(rs)})

    # For non-dict lists or lists without stable IDs, compare first few positionally
    for i in range(min(len(py), len(rs), 5)):
        diffs += json_diff(py[i], rs[i], f"{path}[{i}]", skip)

    return diffs


def _diff_list_by_id(py: list, rs: list, path: str, id_key: str, skip: set) -> list[dict]:
    """Match list items by stable ID key and diff each matched pair."""
    diffs = []

    # Build Rust lookup
    rs_by_id: dict[Any, dict] = {}
    for item in rs:
        if isinstance(item, dict) and id_key in item:
            rs_by_id[item[id_key]] = item

    # Diff each Python item against its Rust match
    py_ids: set[Any] = set()
    matched = 0
    mismatched = 0
    missing = 0

    for py_item in py:
        if not isinstance(py_item, dict):
            continue
        py_id = py_item.get(id_key)
        if py_id is None:
            continue
        py_ids.add(py_id)
        short_id = str(py_id)[:12] + "..." if len(str(py_id)) > 16 else str(py_id)
        item_path = f"{path}[{id_key}={short_id}]"

        if py_id in rs_by_id:
            item_diffs = json_diff(py_item, rs_by_id[py_id], item_path, skip)
            if item_diffs:
                mismatched += 1
                diffs += item_diffs
            else:
                matched += 1
        else:
            missing += 1
            # Don't emit per-item MISSING — just count them

    # Count extras in Rust (items Rust has that Python doesn't)
    extra = 0
    for rs_item in rs:
        if isinstance(rs_item, dict):
            rs_id = rs_item.get(id_key)
            if rs_id is not None and rs_id not in py_ids:
                extra += 1

    # Emit summary diffs instead of per-item noise
    if missing > 0:
        diffs.append({"path": f"{path}.missing_in_rust",
                      "kind": "VALUE_MISMATCH",
                      "py": f"{missing} items in Python not found in Rust",
                      "rs": f"(indexing lag — {matched} matched, {mismatched} with diffs)"})
    if extra > 0:
        diffs.append({"path": f"{path}.extra_in_rust",
                      "kind": "VALUE_MISMATCH",
                      "py": f"{len(py)} items in Python",
                      "rs": f"{extra} extra items in Rust not in Python"})

    return diffs


# ── Reindex-aware downgrade ───────────────────────────────────────────────────

_DOWNGRADE_KINDS = {"COUNT_MISMATCH", "FILTER_COUNT_MISMATCH", "INDEXING_LAG"}


def _downgrade_for_reindex(issues: list[Issue], status: IndexingStatus) -> None:
    """Downgrade count/missing issues to LOW when Rust indexing is incomplete."""
    tag = f" [reindex: ERC20={status.erc20_pct:.0f}% MC={status.master_copies_pct:.0f}%]"
    for iss in issues:
        if iss.severity in ("LOW", "INFO"):
            continue
        if iss.kind in _DOWNGRADE_KINDS:
            iss.severity = "LOW"
            iss.detail += tag
        elif "missing_in_rust" in iss.detail.lower() or "extra_in_rust" in iss.detail.lower():
            iss.severity = "LOW"
            iss.detail += tag


# ── Suite: API Parity ─────────────────────────────────────────────────────────

def run_api_suite(client: HttpClient, safes: list[str], verbose: bool = False,
                  indexing_status: IndexingStatus | None = None) -> list[Issue]:
    """Core API parity: compare GET endpoints on both services."""
    issues: list[Issue] = []

    # Global endpoints
    global_endpoints = [
        ("/api/v1/about/", False),
        ("/api/v1/about/indexing/", False),
        ("/api/v1/about/singletons/", False),
        ("/api/v1/tokens/", True),
    ]

    for path, paginated in global_endpoints:
        (py_s, py_b), (rs_s, rs_b) = client.get_both(path)
        iss = _compare_endpoint(path, py_s, py_b, rs_s, rs_b, paginated)
        issues.extend(iss)

    # Per-Safe endpoints
    for addr in safes:
        safe_short = addr[:10] + "..."
        safe_endpoints = [
            (f"/api/v1/safes/{addr}/", False),
            (f"/api/v1/safes/{addr}/creation/", False),
            (f"/api/v1/safes/{addr}/balances/", False),
            (f"/api/v1/safes/{addr}/multisig-transactions/", True),
            (f"/api/v1/safes/{addr}/transfers/", True),
            (f"/api/v1/safes/{addr}/all-transactions/", True),
            (f"/api/v1/safes/{addr}/module-transactions/", True),
            (f"/api/v1/safes/{addr}/messages/", True),
        ]

        for path, paginated in safe_endpoints:
            # Balances endpoint can be slow (does RPC calls) — retry once
            retries = 1 if "/balances/" in path else 0
            (py_s, py_b), (rs_s, rs_b) = client.get_both(
                path, silent=True, retries=retries)
            if py_s is None and rs_s is None:
                continue  # both down
            if py_s == 404 and rs_s == 404:
                continue  # both not found
            iss = _compare_endpoint(path, py_s, py_b, rs_s, rs_b, paginated,
                                    category=f"safe:{safe_short}")
            issues.extend(iss)

        # Individual multisig tx lookup
        _, py_txs = client.get("python", f"/api/v1/safes/{addr}/multisig-transactions/")
        if isinstance(py_txs, dict):
            results = py_txs.get("results", [])
            for tx in results[:3]:
                if isinstance(tx, dict) and tx.get("safeTxHash"):
                    stx_hash = tx["safeTxHash"]
                    path = f"/api/v1/multisig-transactions/{stx_hash}/"
                    (py_s2, py_b2), (rs_s2, rs_b2) = client.get_both(path, silent=True)
                    iss = _compare_endpoint(path, py_s2, py_b2, rs_s2, rs_b2,
                                            category=f"multisig-tx:{stx_hash[:12]}")
                    issues.extend(iss)

    # Reindex-aware: downgrade count/missing issues when Rust indexing is incomplete
    if indexing_status and not indexing_status.is_synced:
        _downgrade_for_reindex(issues, indexing_status)

    return issues


# Paths where a 404 from Rust likely means indexing lag, not a code bug
_INDEXING_LAG_PATTERNS = [
    "/multisig-transactions/0x",  # individual tx by hash
    "/messages/0x",               # individual message by hash
    "/tokens/0x",                 # individual token by address
    "/creation/",                 # safe creation info
]


def _is_likely_indexing_lag(path: str, py_status: int, rs_status: int) -> bool:
    """Return True when a status code mismatch is likely due to indexing lag."""
    if py_status == 200 and rs_status == 404:
        return any(pattern in path for pattern in _INDEXING_LAG_PATTERNS)
    if py_status == 404 and rs_status == 200:
        # Rust indexed something Python hasn't — also lag
        return any(pattern in path for pattern in _INDEXING_LAG_PATTERNS)
    return False


def _compare_endpoint(path: str, py_status, py_body, rs_status, rs_body,
                      paginated: bool = False, category: str = "api") -> list[Issue]:
    issues = []

    # Status code mismatch
    if py_status is not None and rs_status is not None and py_status != rs_status:
        # Downgrade to MEDIUM if likely indexing lag
        if _is_likely_indexing_lag(path, py_status, rs_status):
            severity = "MEDIUM"
            kind = "INDEXING_LAG"
        else:
            severity = "HIGH"
            kind = "STATUS_CODE_MISMATCH"
        issues.append(Issue(
            "api", category, severity, kind,
            f"{path} => Python {py_status}, Rust {rs_status}",
            py_val=py_status, rs_val=rs_status,
        ))
        return issues

    if py_body is None or rs_body is None:
        if py_body is not None and rs_body is None:
            # Downgrade timeouts on heavy endpoints (balances fetches RPC)
            severity = "MEDIUM" if "/balances/" in path else "HIGH"
            issues.append(Issue("api", category, severity, "MISSING_IN_RUST",
                                f"{path} => Rust returned no response (timeout?)"))
        return issues

    # Compare response bodies
    if paginated and isinstance(py_body, dict) and isinstance(rs_body, dict):
        py_count = py_body.get("count")
        rs_count = rs_body.get("count")
        if py_count is not None and rs_count is not None and py_count != rs_count:
            issues.append(Issue(
                "api", category, "MEDIUM", "COUNT_MISMATCH",
                f"{path} count differs", py_val=py_count, rs_val=rs_count,
            ))
        py_results = py_body.get("results", [])
        rs_results = rs_body.get("results", [])

        # ── Timestamp corruption early-detection ──
        # If this is a transfers or all-transactions endpoint and the first
        # items' executionDate values are wildly different (>30 days apart),
        # the cause is corrupted block timestamps, not a real data diff.
        # Report one HIGH issue and skip the per-item noise.
        is_transfer_ep = "/transfers/" in path or "/all-transactions/" in path
        if is_transfer_ep and py_results and rs_results:
            ts_issue = _check_timestamp_corruption(
                py_results, rs_results, path, category)
            if ts_issue:
                issues.append(ts_issue)
                return issues

        diffs = json_diff(py_results, rs_results, f"{path}.results")
    else:
        diffs = json_diff(py_body, rs_body, path)

    for d in diffs:
        kind = d["kind"]
        # Assign severity based on kind
        if kind == "CLOCK_SOURCE_DIFF":
            severity = "LOW"
        elif kind == "TOKEN_METADATA_MISMATCH":
            severity = "LOW"
        elif kind == "KNOWN_BUG":
            severity = "LOW"
        else:
            severity = "MEDIUM"
        issues.append(Issue(
            "api", category, severity, kind,
            d["path"], py_val=d.get("py"), rs_val=d.get("rs"),
        ))

    return issues


def _check_timestamp_corruption(
    py_results: list, rs_results: list, path: str, category: str
) -> Issue | None:
    """Detect when Rust transfer timestamps are wildly off from Python.

    When ``fetch_block_timestamp()`` falls back to ``Utc::now()`` on RPC
    failure, the stored block timestamps become the indexing time (days or
    months in the future).  This makes the ORDER BY timestamp DESC sort
    wrong, so the first page of results is completely different.

    Returns a single HIGH issue if corruption is detected, else None.
    """
    from datetime import datetime as _dt, timedelta

    def _extract_date(item: dict) -> _dt | None:
        raw = item.get("executionDate") or item.get("timestamp")
        if not raw:
            return None
        try:
            # "2025-08-01T07:38:31Z"
            return _dt.fromisoformat(raw.replace("Z", "+00:00"))
        except (ValueError, TypeError):
            return None

    py_date = _extract_date(py_results[0]) if isinstance(py_results[0], dict) else None
    rs_date = _extract_date(rs_results[0]) if isinstance(rs_results[0], dict) else None

    if py_date is None or rs_date is None:
        return None

    delta = abs(py_date - rs_date)
    if delta > timedelta(days=30):
        py_block = py_results[0].get("blockNumber", "?") if isinstance(py_results[0], dict) else "?"
        rs_block = rs_results[0].get("blockNumber", "?") if isinstance(rs_results[0], dict) else "?"
        return Issue(
            "api", category, "HIGH", "TIMESTAMP_CORRUPTION",
            f"{path} first result dates differ by {delta.days}d "
            f"(Python block={py_block} date={py_date.date()}, "
            f"Rust block={rs_block} date={rs_date.date()}) — "
            f"likely corrupted block timestamps from RPC fallback",
            py_val=str(py_date), rs_val=str(rs_date),
        )


# ── Suite: Filter Parity ─────────────────────────────────────────────────────

def run_filter_suite(client: HttpClient, safes: list[str],
                     indexing_status: IndexingStatus | None = None) -> list[Issue]:
    """Test that query parameters produce identical results on both services."""
    issues: list[Issue] = []
    if not safes:
        return issues

    addr = safes[0]

    # Multisig transaction filters
    multisig_filters = [
        {"trusted": "true"},
        {"trusted": "false"},
        {"executed": "true"},
        {"executed": "false"},
        {"limit": "5"},
        {"limit": "5", "offset": "0"},
        {"limit": "1", "offset": "0"},
        {"nonce": "0"},
        {"nonce__gte": "0", "nonce__lte": "5"},
        {"ordering": "nonce"},
        {"ordering": "-nonce"},
        {"ordering": "created"},
        {"ordering": "-created"},
    ]

    for params in multisig_filters:
        path = f"/api/v1/safes/{addr}/multisig-transactions/"
        (py_s, py_b), (rs_s, rs_b) = client.get_both(path, params=params, silent=True)
        label = "&".join(f"{k}={v}" for k, v in params.items())

        if py_s is None or rs_s is None:
            continue

        # Rust may not support the filter (returns all results or 400)
        if rs_s == 400 and py_s == 200:
            issues.append(Issue(
                "filters", "multisig-txs", "HIGH", "FILTER_NOT_SUPPORTED",
                f"?{label} => Rust returns 400, Python returns 200",
            ))
            continue

        if py_s != rs_s:
            issues.append(Issue(
                "filters", "multisig-txs", "HIGH", "STATUS_MISMATCH",
                f"?{label} => Python {py_s}, Rust {rs_s}",
            ))
            continue

        if isinstance(py_b, dict) and isinstance(rs_b, dict):
            py_count = py_b.get("count", 0)
            rs_count = rs_b.get("count", 0)
            if py_count != rs_count:
                issues.append(Issue(
                    "filters", "multisig-txs", "MEDIUM", "FILTER_COUNT_MISMATCH",
                    f"?{label} => count differs", py_val=py_count, rs_val=rs_count,
                ))

    # Transfer filters
    transfer_filters = [
        {"limit": "5"},
        {"limit": "1"},
    ]

    for params in transfer_filters:
        path = f"/api/v1/safes/{addr}/transfers/"
        (py_s, py_b), (rs_s, rs_b) = client.get_both(path, params=params, silent=True)
        if py_s is None or rs_s is None:
            continue
        label = "&".join(f"{k}={v}" for k, v in params.items())
        if isinstance(py_b, dict) and isinstance(rs_b, dict):
            py_count = py_b.get("count", 0)
            rs_count = rs_b.get("count", 0)
            if py_count != rs_count:
                issues.append(Issue(
                    "filters", "transfers", "MEDIUM", "FILTER_COUNT_MISMATCH",
                    f"?{label} => count differs", py_val=py_count, rs_val=rs_count,
                ))

    # Token filters
    token_filters = [
        {"search": "USDC"},
        {"search": "wrapped"},
        {"limit": "5"},
        {"ordering": "name"},
        {"ordering": "-name"},
    ]

    for params in token_filters:
        path = "/api/v1/tokens/"
        (py_s, py_b), (rs_s, rs_b) = client.get_both(path, params=params, silent=True)
        if py_s is None or rs_s is None:
            continue
        label = "&".join(f"{k}={v}" for k, v in params.items())
        if isinstance(py_b, dict) and isinstance(rs_b, dict):
            py_count = py_b.get("count", 0)
            rs_count = rs_b.get("count", 0)
            if py_count != rs_count:
                issues.append(Issue(
                    "filters", "tokens", "LOW", "FILTER_COUNT_MISMATCH",
                    f"?{label} => count differs", py_val=py_count, rs_val=rs_count,
                ))

    # Delegate filters
    delegate_filters = [
        {"safe": addr},
    ]
    for params in delegate_filters:
        path = "/api/v1/delegates/"
        (py_s, py_b), (rs_s, rs_b) = client.get_both(path, params=params, silent=True)
        if py_s is None or rs_s is None:
            continue
        label = "&".join(f"{k}={v}" for k, v in params.items())
        if isinstance(py_b, dict) and isinstance(rs_b, dict):
            py_count = py_b.get("count", 0)
            rs_count = rs_b.get("count", 0)
            if py_count != rs_count:
                issues.append(Issue(
                    "filters", "delegates", "LOW", "FILTER_COUNT_MISMATCH",
                    f"?{label} => count differs", py_val=py_count, rs_val=rs_count,
                ))

    if indexing_status and not indexing_status.is_synced:
        _downgrade_for_reindex(issues, indexing_status)

    return issues


# ── Suite: Error Parity ──────────────────────────────────────────────────────

def run_error_suite(client: HttpClient) -> list[Issue]:
    """Test that error responses (404, 400, 422) match between services."""
    issues: list[Issue] = []

    # Invalid addresses should return consistent errors
    invalid_cases = [
        # Non-existent Safe
        ("/api/v1/safes/0x0000000000000000000000000000000000000000/", "nonexistent_safe"),
        # Bad checksum address
        ("/api/v1/safes/0xdeadbeef/", "short_address"),
        # Non-hex address
        ("/api/v1/safes/not_an_address/", "non_hex_address"),
        # Non-existent multisig tx
        ("/api/v1/multisig-transactions/0x" + "00" * 32 + "/", "nonexistent_tx"),
        # Non-existent message
        ("/api/v1/messages/0x" + "00" * 32 + "/", "nonexistent_message"),
        # Non-existent token
        ("/api/v1/tokens/0x0000000000000000000000000000000000000000/", "nonexistent_token"),
        # Non-existent contract
        ("/api/v1/contracts/0x0000000000000000000000000000000000000000/", "nonexistent_contract"),
    ]

    for path, label in invalid_cases:
        (py_s, _), (rs_s, _) = client.get_both(path, silent=True)
        if py_s is None or rs_s is None:
            continue

        # Both should return same status code class (4xx)
        if py_s != rs_s:
            # Allow 422 vs 400 (both are client errors)
            py_class = py_s // 100
            rs_class = rs_s // 100
            if py_class != rs_class:
                severity = "HIGH"
            else:
                severity = "LOW"
            issues.append(Issue(
                "errors", label, severity, "ERROR_STATUS_MISMATCH",
                f"{path} => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))

    # Invalid POST payloads
    post_error_cases = [
        # Empty body to data-decoder
        ("/api/v1/data-decoder/", {}, "empty_data_decoder"),
        # Invalid hex data to data-decoder
        ("/api/v1/data-decoder/", {"data": "not_hex"}, "invalid_hex_data_decoder"),
    ]

    for path, payload, label in post_error_cases:
        py_s, _ = client.post("python", path, json_data=payload)
        rs_s, _ = client.post("rust", path, json_data=payload)
        if py_s is None or rs_s is None:
            continue
        if py_s != rs_s:
            py_class = py_s // 100
            rs_class = rs_s // 100
            severity = "HIGH" if py_class != rs_class else "LOW"
            issues.append(Issue(
                "errors", label, severity, "ERROR_STATUS_MISMATCH",
                f"POST {path} => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))

    return issues


# ── Suite: Pagination Parity ─────────────────────────────────────────────────

def run_pagination_suite(client: HttpClient, safes: list[str],
                         max_pages: int = 5) -> list[Issue]:
    """Walk through multiple pages and verify counts and result consistency."""
    issues: list[Issue] = []
    if not safes:
        return issues

    addr = safes[0]

    paginated_endpoints = [
        f"/api/v1/safes/{addr}/multisig-transactions/",
        f"/api/v1/safes/{addr}/transfers/",
        f"/api/v1/safes/{addr}/all-transactions/",
    ]

    for base_path in paginated_endpoints:
        # Get total count from both
        (py_s, py_b), (rs_s, rs_b) = client.get_both(
            base_path, params={"limit": "10"}, silent=True
        )

        if not isinstance(py_b, dict) or not isinstance(rs_b, dict):
            continue

        py_count = py_b.get("count", 0)
        rs_count = rs_b.get("count", 0)

        # Walk pages
        py_ids: list[str] = []
        rs_ids: list[str] = []
        page_size = 10

        for page in range(max_pages):
            offset = page * page_size
            if offset >= max(py_count, rs_count):
                break

            params = {"limit": str(page_size), "offset": str(offset)}
            (_, py_page), (_, rs_page) = client.get_both(base_path, params=params, silent=True)

            if isinstance(py_page, dict):
                for item in py_page.get("results", []):
                    if isinstance(item, dict):
                        for id_key in ["safeTxHash", "txHash", "messageHash", "transferId"]:
                            if id_key in item:
                                py_ids.append(item[id_key])
                                break

            if isinstance(rs_page, dict):
                for item in rs_page.get("results", []):
                    if isinstance(item, dict):
                        for id_key in ["safeTxHash", "txHash", "messageHash", "transferId"]:
                            if id_key in item:
                                rs_ids.append(item[id_key])
                                break

        # Check for duplicates (pagination bug)
        py_dupes = len(py_ids) - len(set(py_ids))
        rs_dupes = len(rs_ids) - len(set(rs_ids))

        if rs_dupes > 0 and py_dupes == 0:
            issues.append(Issue(
                "pagination", base_path, "HIGH", "DUPLICATE_RESULTS",
                f"Rust has {rs_dupes} duplicate IDs across pages (Python has {py_dupes})",
            ))

        # Check ordering consistency
        if py_ids and rs_ids:
            # First items should match (same ordering)
            common_ids = set(py_ids) & set(rs_ids)
            if common_ids:
                py_order = [i for i in py_ids if i in common_ids]
                rs_order = [i for i in rs_ids if i in common_ids]
                if py_order != rs_order:
                    issues.append(Issue(
                        "pagination", base_path, "MEDIUM", "ORDERING_MISMATCH",
                        f"Result ordering differs across {len(common_ids)} common items",
                    ))

    return issues


# ── Suite: Write Endpoint Parity ─────────────────────────────────────────────

def run_write_suite(client: HttpClient, safes: list[str]) -> list[Issue]:
    """Test write endpoints (POST/DELETE) return consistent responses.

    IMPORTANT: This suite uses INVALID payloads only to avoid mutating state.
    It verifies that both services reject bad input in the same way.
    """
    issues: list[Issue] = []
    if not safes:
        return issues

    addr = safes[0]

    # Test 1: Propose multisig tx with invalid signature
    propose_payload = {
        "to": "0x0000000000000000000000000000000000000000",
        "value": "0",
        "data": "0x",
        "operation": 0,
        "safeTxGas": "0",
        "baseGas": "0",
        "gasPrice": "0",
        "gasToken": "0x0000000000000000000000000000000000000000",
        "refundReceiver": "0x0000000000000000000000000000000000000000",
        "nonce": 999999999,
        "contractTransactionHash": "0x" + "ab" * 32,
        "sender": "0x0000000000000000000000000000000000000001",
        "signature": "0x" + "00" * 65,
    }

    py_s, py_b = client.post("python", f"/api/v1/safes/{addr}/multisig-transactions/",
                             json_data=propose_payload)
    rs_s, rs_b = client.post("rust", f"/api/v1/safes/{addr}/multisig-transactions/",
                             json_data=propose_payload)

    if py_s is not None and rs_s is not None:
        # Both should reject (4xx) — compare status code class
        py_class = py_s // 100
        rs_class = rs_s // 100
        if py_class != rs_class:
            issues.append(Issue(
                "writes", "propose_tx", "HIGH", "REJECTION_CLASS_MISMATCH",
                f"Invalid propose => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))
        elif py_s != rs_s:
            issues.append(Issue(
                "writes", "propose_tx", "LOW", "REJECTION_CODE_MISMATCH",
                f"Invalid propose => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))

    # Test 2: Add confirmation with invalid hash
    fake_hash = "0x" + "ff" * 32
    confirm_payload = {
        "signature": "0x" + "00" * 65,
    }

    py_s, _ = client.post("python", f"/api/v1/multisig-transactions/{fake_hash}/confirmations/",
                          json_data=confirm_payload)
    rs_s, _ = client.post("rust", f"/api/v1/multisig-transactions/{fake_hash}/confirmations/",
                          json_data=confirm_payload)

    if py_s is not None and rs_s is not None:
        py_class = py_s // 100
        rs_class = rs_s // 100
        if py_class != rs_class:
            issues.append(Issue(
                "writes", "add_confirmation", "HIGH", "REJECTION_CLASS_MISMATCH",
                f"Invalid confirmation => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))

    # Test 3: Create delegate with invalid signature
    delegate_payload = {
        "safe": addr,
        "delegate": "0x0000000000000000000000000000000000000002",
        "delegator": "0x0000000000000000000000000000000000000001",
        "label": "test",
        "signature": "0x" + "00" * 65,
    }

    py_s, _ = client.post("python", "/api/v1/delegates/", json_data=delegate_payload)
    rs_s, _ = client.post("rust", "/api/v1/delegates/", json_data=delegate_payload)

    if py_s is not None and rs_s is not None:
        py_class = py_s // 100
        rs_class = rs_s // 100
        if py_class != rs_class:
            issues.append(Issue(
                "writes", "create_delegate", "HIGH", "REJECTION_CLASS_MISMATCH",
                f"Invalid delegate => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))

    # Test 4: Create message with invalid signature
    message_payload = {
        "message": "Hello Safe!",
        "signature": "0x" + "00" * 65,
    }

    py_s, _ = client.post("python", f"/api/v1/safes/{addr}/messages/",
                          json_data=message_payload)
    rs_s, _ = client.post("rust", f"/api/v1/safes/{addr}/messages/",
                          json_data=message_payload)

    if py_s is not None and rs_s is not None:
        py_class = py_s // 100
        rs_class = rs_s // 100
        if py_class != rs_class:
            issues.append(Issue(
                "writes", "create_message", "HIGH", "REJECTION_CLASS_MISMATCH",
                f"Invalid message => Python {py_s}, Rust {rs_s}",
                py_val=py_s, rs_val=rs_s,
            ))

    # Test 5: Data decoder with known function selectors
    known_selectors = [
        ("0xa9059cbb" + "00" * 64, "ERC20 transfer"),
        ("0x6a761202" + "00" * (32 * 10), "execTransaction"),
    ]

    for data, label in known_selectors:
        py_s, py_b = client.post("python", "/api/v1/data-decoder/", json_data={"data": data})
        rs_s, rs_b = client.post("rust", "/api/v1/data-decoder/", json_data={"data": data})

        if py_s is not None and rs_s is not None:
            if py_s != rs_s:
                issues.append(Issue(
                    "writes", "data_decoder", "MEDIUM", "DECODE_STATUS_MISMATCH",
                    f"data-decoder({label}) => Python {py_s}, Rust {rs_s}",
                ))
            elif py_s == 200 and rs_s == 200 and py_b and rs_b:
                # Compare decoded method name
                py_method = py_b.get("method") if isinstance(py_b, dict) else None
                rs_method = rs_b.get("method") if isinstance(rs_b, dict) else None
                if py_method and rs_method and py_method != rs_method:
                    issues.append(Issue(
                        "writes", "data_decoder", "HIGH", "DECODE_METHOD_MISMATCH",
                        f"data-decoder({label}) method differs",
                        py_val=py_method, rs_val=rs_method,
                    ))

    return issues


# ── Suite: Performance Comparison ────────────────────────────────────────────

def run_perf_suite(client: HttpClient, safes: list[str],
                   threshold_ratio: float = 3.0) -> list[Issue]:
    """Compare response times. Flag if Rust is >threshold_ratio slower than Python."""
    issues: list[Issue] = []

    endpoints = [
        "/api/v1/about/",
        "/api/v1/about/indexing/",
        "/api/v1/tokens/",
    ]

    if safes:
        addr = safes[0]
        endpoints += [
            f"/api/v1/safes/{addr}/",
            f"/api/v1/safes/{addr}/multisig-transactions/",
            f"/api/v1/safes/{addr}/transfers/",
            f"/api/v1/safes/{addr}/balances/",
        ]

    for path in endpoints:
        # Take 3 measurements, use median
        py_times = []
        rs_times = []
        for _ in range(3):
            _, _, py_t = client.timed_get("python", path)
            _, _, rs_t = client.timed_get("rust", path)
            if py_t > 0:
                py_times.append(py_t)
            if rs_t > 0:
                rs_times.append(rs_t)

        if not py_times or not rs_times:
            continue

        py_median = sorted(py_times)[len(py_times) // 2]
        rs_median = sorted(rs_times)[len(rs_times) // 2]

        if py_median > 0 and rs_median / py_median > threshold_ratio:
            issues.append(Issue(
                "perf", path, "LOW", "SLOW_RESPONSE",
                f"Rust {rs_median:.3f}s vs Python {py_median:.3f}s "
                f"({rs_median/py_median:.1f}x slower)",
                py_val=f"{py_median:.3f}s", rs_val=f"{rs_median:.3f}s",
            ))

    return issues


# ── Suite: DB Parity ─────────────────────────────────────────────────────────

def run_db_suite(python_dsn: str, rust_dsn: str, safe: str | None = None) -> list[Issue]:
    """Run DB parity check by importing the existing db_parity_check module."""
    issues: list[Issue] = []

    try:
        import importlib.util
        import os

        script_dir = os.path.dirname(os.path.abspath(__file__))
        spec = importlib.util.spec_from_file_location(
            "db_parity_check", os.path.join(script_dir, "db_parity_check.py")
        )
        if spec is None or spec.loader is None:
            issues.append(Issue("db", "setup", "INFO", "SKIPPED",
                                "db_parity_check.py not found"))
            return issues

        db_mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(db_mod)

        safe_bytes = db_mod.address_to_bytes(safe) if safe else None

        # Redirect progress output to devnull
        import io
        checker = db_mod.DbParityChecker(python_dsn, rust_dsn, log_file=io.StringIO())
        results = checker.run_all(
            db_mod.TABLES, sample=20, safe_filter=safe_bytes,
        )

        for table, diffs in results.items():
            for d in diffs:
                severity = "HIGH" if d.kind.startswith("SCHEMA") else \
                           "MEDIUM" if d.kind == "COUNT" else "LOW"
                issues.append(Issue(
                    "db", table, severity, d.kind,
                    str(d), py_val=d.py_val, rs_val=d.rs_val,
                ))

    except ImportError as e:
        issues.append(Issue("db", "setup", "INFO", "SKIPPED",
                            f"psycopg2 not available: {e}"))
    except Exception as e:
        issues.append(Issue("db", "setup", "MEDIUM", "ERROR",
                            f"DB parity check failed: {e}"))

    return issues


# ── Safe discovery ────────────────────────────────────────────────────────────

def discover_safes(client: HttpClient, candidates: list[str]) -> list[str]:
    """Return addresses that both services know about."""
    verified = []

    def probe(addr):
        py_s, _ = client.get("python", f"/api/v1/safes/{addr}/", silent=True)
        rs_s, _ = client.get("rust", f"/api/v1/safes/{addr}/", silent=True)
        return addr, py_s == 200, rs_s == 200

    with ThreadPoolExecutor(max_workers=min(len(candidates), 10)) as ex:
        futures = {ex.submit(probe, a): a for a in candidates}
        results = {}
        for fut in as_completed(futures):
            addr, py_ok, rs_ok = fut.result()
            results[addr] = (py_ok, rs_ok)

    for addr in candidates:
        py_ok, rs_ok = results.get(addr, (False, False))
        if py_ok and rs_ok:
            verified.append(addr)

    return verified


# ── Reporting ─────────────────────────────────────────────────────────────────

def print_report(all_issues: list[Issue], verbose: bool = False) -> int:
    """Print human-readable report. Returns count of HIGH+ issues."""
    # Group by suite
    by_suite: dict[str, list[Issue]] = {}
    for iss in all_issues:
        by_suite.setdefault(iss.suite, []).append(iss)

    high_count = sum(1 for i in all_issues if i.severity in ("CRITICAL", "HIGH"))
    med_count = sum(1 for i in all_issues if i.severity == "MEDIUM")
    low_count = sum(1 for i in all_issues if i.severity in ("LOW", "INFO"))

    print(f"\n{BOLD}{'=' * 60}{RESET}")
    print(header(" PARITY AGENT REPORT"))
    print(f"{BOLD}{'=' * 60}{RESET}")
    print(f"  Time:    {datetime.now(timezone.utc).strftime('%Y-%m-%d %H:%M:%S UTC')}")
    print(f"  Issues:  {err(f'{high_count} high')}  "
          f"{warn(f'{med_count} medium')}  "
          f"{dim(f'{low_count} low/info')}")

    # ── Root Cause Analysis ──
    _print_root_cause_summary(all_issues)

    # ── Top Bugs to Fix ──
    _print_top_bugs(all_issues)

    # ── Schema Diffs (static) ──
    _print_schema_section(all_issues)

    print()

    for suite_name in ALL_SUITES:
        suite_issues = by_suite.get(suite_name, [])
        # Schema issues shown in dedicated section above
        if suite_name == "db":
            suite_issues = [i for i in suite_issues if not i.kind.startswith("SCHEMA_")]
        if not suite_issues:
            print(f"  {ok(f'[{suite_name.upper()}]')}  No issues")
            continue

        suite_high = sum(1 for i in suite_issues if i.severity in ("CRITICAL", "HIGH"))
        suite_med = sum(1 for i in suite_issues if i.severity == "MEDIUM")
        suite_low = sum(1 for i in suite_issues if i.severity in ("LOW", "INFO"))

        if suite_high > 0:
            status = err(f"[{suite_name.upper()}]  {suite_high} high, {suite_med} medium, {suite_low} low")
        elif suite_med > 0:
            status = warn(f"[{suite_name.upper()}]  {suite_med} medium, {suite_low} low")
        else:
            status = dim(f"[{suite_name.upper()}]  {len(suite_issues)} low/info only")

        print(f"  {status}")

        if verbose:
            for iss in suite_issues:
                print(f"    {iss}")
        else:
            # Grouped/deduped display
            grouped = group_issues(suite_issues)
            shown = 0
            for g in grouped:
                if g.severity in ("CRITICAL", "HIGH") or shown < 8:
                    print(f"    {g}")
                    shown += 1
            remaining = len(grouped) - shown
            if remaining > 0:
                print(dim(f"    ... and {remaining} more groups (use -v to see all)"))

    print(f"\n{BOLD}{'=' * 60}{RESET}")
    if high_count == 0:
        print(ok(f"  PASS: No high-severity issues. {med_count + low_count} lower-priority items."))
    else:
        print(err(f"  FAIL: {high_count} high-severity issue(s) require attention."))
    print(f"{BOLD}{'=' * 60}{RESET}\n")

    return high_count


def _print_root_cause_summary(all_issues: list[Issue]) -> None:
    """Print a compact root-cause breakdown so the operator sees the ~5 real
    problems, not 4000 individual field diffs."""
    by_kind = Counter(i.kind for i in all_issues)
    if not by_kind:
        return

    # Group into human-readable root causes
    root_causes: list[tuple[str, int, str]] = []  # (label, count, severity)

    ts = by_kind.pop("TIMESTAMP_CORRUPTION", 0)
    if ts:
        root_causes.append(("Block timestamp corruption (RPC fallback → Utc::now)", ts, "HIGH"))

    cs = by_kind.pop("CLOCK_SOURCE_DIFF", 0)
    if cs:
        root_causes.append(("Clock-source diffs (server auto_now_add vs block timestamp, <5min)", cs, "LOW"))

    tok = by_kind.pop("TOKEN_METADATA_MISMATCH", 0)
    if tok:
        root_causes.append(("Token metadata diffs (different token-list sources)", tok, "LOW"))

    kb = by_kind.pop("KNOWN_BUG", 0)
    if kb:
        # Break down by which field
        bug_fields = Counter()
        for i in all_issues:
            if i.kind == "KNOWN_BUG":
                leaf = i.detail.split(".")[-1] if "." in i.detail else i.detail
                desc = KNOWN_BUG_FIELDS.get(leaf, leaf)
                bug_fields[desc] += 1
        for desc, cnt in bug_fields.most_common():
            root_causes.append((f"Known bug: {desc}", cnt, "LOW"))

    cnt_mm = by_kind.pop("COUNT_MISMATCH", 0)
    if cnt_mm:
        root_causes.append(("Count mismatches (extra/fewer rows)", cnt_mm, "MEDIUM"))

    idx_lag = by_kind.pop("INDEXING_LAG", 0)
    if idx_lag:
        root_causes.append(("Indexing lag (Rust behind Python)", idx_lag, "LOW"))

    # Everything else is a real diff
    real_total = sum(by_kind.values())
    if real_total:
        root_causes.append(("Unclassified diffs (VALUE_MISMATCH / MISSING / EXTRA)", real_total, "MEDIUM"))

    if not root_causes:
        return

    print(f"\n  {header('Root Cause Breakdown:')}")
    for label, count, sev in sorted(root_causes, key=lambda x: -x[1]):
        if sev == "HIGH":
            fmt = err
        elif sev == "MEDIUM":
            fmt = warn
        else:
            fmt = dim
        print(f"    {fmt(f'{count:>5}  {label}')}")


# Noise kinds excluded from "Top Bugs" list
_NOISE_KINDS = {
    "TOKEN_METADATA_MISMATCH", "KNOWN_BUG", "CLOCK_SOURCE_DIFF",
    "INDEXING_LAG", "SLOW_RESPONSE", "DATA_MISMATCH",
}


def _print_top_bugs(all_issues: list[Issue], n: int = 5) -> None:
    """Print Top N actionable bugs, filtering out noise and known issues."""
    actionable = []
    for iss in all_issues:
        if iss.kind in _NOISE_KINDS:
            continue
        if iss.suite == "db" and iss.kind.startswith("SCHEMA_"):
            continue
        if iss.severity in ("LOW", "INFO"):
            continue
        if "[reindex:" in iss.detail or "[downgraded:" in iss.detail:
            continue
        actionable.append(iss)

    if not actionable:
        return

    # Group by (suite, kind, leaf_field) to find root causes
    groups: dict[tuple[str, str, str], list[Issue]] = defaultdict(list)
    for iss in actionable:
        leaf = iss.detail.rsplit(".", 1)[-1] if "." in iss.detail else iss.kind
        if "[" in leaf:
            leaf = leaf.split("[")[0] or iss.kind
        groups[(iss.suite, iss.kind, leaf)].append(iss)

    ranked = sorted(
        groups.items(),
        key=lambda kv: (SEV_ORDER.get(kv[1][0].severity, 5), -len(kv[1]))
    )

    count = min(n, len(ranked))
    print(f"\n  {header(f'Top {count} Bugs to Fix:')}")
    for i, ((suite, kind, leaf), group) in enumerate(ranked[:n]):
        worst = min(group, key=lambda x: SEV_ORDER.get(x.severity, 5))
        fmt = err if worst.severity in ("CRITICAL", "HIGH") else warn
        safes_affected = len({iss.category for iss in group})
        extra = f" ({safes_affected} safes)" if safes_affected > 1 else ""
        # Extract readable endpoint from detail path
        detail = group[0].detail
        endpoint = ""
        for seg in ["/all-transactions/", "/transfers/", "/module-transactions/",
                    "/multisig-transactions/", "/balances/", "/tokens/", "/messages/"]:
            if seg in detail:
                endpoint = seg.strip("/")
                break
        label = f"{endpoint}.{leaf}" if endpoint else leaf
        print(f"    {fmt(f'{i+1}. [{worst.severity}] {kind} ({len(group)}x){extra}: {label}')}")


def _print_schema_section(all_issues: list[Issue]) -> None:
    """Print DB schema issues in a separate static section."""
    schema_issues = [i for i in all_issues if i.kind.startswith("SCHEMA_")]
    if not schema_issues:
        return

    print(f"\n  {header('Schema Diffs (static):')}")

    by_table: dict[str, list[Issue]] = {}
    for iss in schema_issues:
        by_table.setdefault(iss.category, []).append(iss)

    for table, issues in sorted(by_table.items()):
        missing = [i for i in issues if i.kind == "SCHEMA_MISSING"]
        extra = [i for i in issues if i.kind == "SCHEMA_EXTRA"]
        type_diff = [i for i in issues if i.kind == "SCHEMA_TYPE"]

        parts = []
        if missing:
            cols = [i.detail.split(".")[-1].split(" ")[0] if "." in i.detail else "?" for i in missing]
            parts.append(err(f"Rust missing: {', '.join(cols)}"))
        if extra:
            cols = [i.detail.split(".")[-1].split(" ")[0] if "." in i.detail else "?" for i in extra]
            parts.append(warn(f"Rust extra: {', '.join(cols)}"))
        if type_diff:
            descs = [f"{i.detail.split('.')[-1].split(' ')[0]}({i.py_val}→{i.rs_val})"
                     if "." in i.detail else "?" for i in type_diff]
            parts.append(dim(f"type: {', '.join(descs)}"))

        line = "; ".join(parts)
        print(f"    {table}: {line}")


def build_json_report(all_issues: list[Issue]) -> dict:
    report = {
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "summary": {
            "total": len(all_issues),
            "critical": sum(1 for i in all_issues if i.severity == "CRITICAL"),
            "high": sum(1 for i in all_issues if i.severity == "HIGH"),
            "medium": sum(1 for i in all_issues if i.severity == "MEDIUM"),
            "low": sum(1 for i in all_issues if i.severity == "LOW"),
            "info": sum(1 for i in all_issues if i.severity == "INFO"),
        },
        "suites": {},
        "issues": [],
    }

    for iss in all_issues:
        report["suites"].setdefault(iss.suite, {"count": 0, "high": 0, "medium": 0})
        report["suites"][iss.suite]["count"] += 1
        if iss.severity in ("CRITICAL", "HIGH"):
            report["suites"][iss.suite]["high"] += 1
        elif iss.severity == "MEDIUM":
            report["suites"][iss.suite]["medium"] += 1

        report["issues"].append({
            "suite": iss.suite,
            "category": iss.category,
            "severity": iss.severity,
            "kind": iss.kind,
            "detail": iss.detail,
            "python": _short(iss.py_val, 200) if iss.py_val is not None else None,
            "rust": _short(iss.rs_val, 200) if iss.rs_val is not None else None,
        })

    report["summary"]["ok"] = report["summary"]["high"] == 0 and report["summary"]["critical"] == 0

    # Root cause breakdown in JSON
    by_kind = Counter(i.kind for i in all_issues)
    report["root_causes"] = {k: v for k, v in by_kind.most_common()}

    return report


def compare_to_baseline(all_issues: list[Issue], baseline_path: str) -> None:
    try:
        with open(baseline_path) as f:
            baseline = json.load(f)
    except (FileNotFoundError, json.JSONDecodeError) as e:
        print(warn(f"Could not load baseline: {e}"))
        return

    baseline_keys = set()
    for iss in baseline.get("issues", []):
        key = f"{iss['suite']}:{iss['category']}:{iss['kind']}:{iss['detail'][:80]}"
        baseline_keys.add(key)

    current_keys = {iss.key() for iss in all_issues}

    fixed = sorted(baseline_keys - current_keys)
    regressed = sorted(current_keys - baseline_keys)
    persisting = sorted(baseline_keys & current_keys)

    saved_at = baseline.get("timestamp", "unknown")
    print(f"\n{BOLD}{'=' * 60}{RESET}")
    print(header(f" Regression vs baseline ({saved_at})"))
    print(f"{BOLD}{'=' * 60}{RESET}")

    if fixed:
        print(f"\n  {ok(f'Fixed ({len(fixed)}):')}")
        for k in fixed[:20]:
            print(f"    {ok(k)}")
        if len(fixed) > 20:
            print(dim(f"    ... and {len(fixed) - 20} more"))

    if regressed:
        print(f"\n  {err(f'Regressed ({len(regressed)}):')}")
        for k in regressed[:20]:
            print(f"    {err(k)}")
        if len(regressed) > 20:
            print(dim(f"    ... and {len(regressed) - 20} more"))

    if persisting:
        print(f"\n  {dim(f'Persisting ({len(persisting)})')}")

    if not fixed and not regressed:
        print(f"\n  No change vs baseline.")

    print(f"{BOLD}{'=' * 60}{RESET}\n")


# ── History auto-save + trend ────────────────────────────────────────────────

def auto_save_history(report: dict) -> Path:
    """Save report to scripts/parity_history/YYYY-MM-DD_HH-MM.json."""
    HISTORY_DIR.mkdir(exist_ok=True)
    ts = datetime.now(timezone.utc).strftime("%Y-%m-%d_%H-%M")
    path = HISTORY_DIR / f"{ts}.json"
    with open(path, "w") as f:
        json.dump(report, f, indent=2, default=str)
    return path


def print_trend() -> None:
    """Read all saved reports from parity_history/ and print issue count over time."""
    if not HISTORY_DIR.exists():
        print(warn("No history directory found. Run the agent at least once first."))
        return

    files = sorted(HISTORY_DIR.glob("*.json"))
    if not files:
        print(warn("No history files found."))
        return

    print(f"\n{BOLD}{'=' * 70}{RESET}")
    print(header(" PARITY TREND"))
    print(f"{BOLD}{'=' * 70}{RESET}")
    print(f"  {'Date':20s} {'Total':>7s} {'High':>6s} {'Med':>6s} {'Low':>6s}")
    print(f"  {'-' * 20} {'-' * 7} {'-' * 6} {'-' * 6} {'-' * 6}")

    prev_total = None
    for fp in files:
        try:
            with open(fp) as f:
                data = json.load(f)
            s = data.get("summary", {})
            total = s.get("total", 0)
            high = s.get("critical", 0) + s.get("high", 0)
            med = s.get("medium", 0)
            low = s.get("low", 0) + s.get("info", 0)

            delta = ""
            if prev_total is not None:
                diff = total - prev_total
                if diff > 0:
                    delta = err(f"  +{diff}")
                elif diff < 0:
                    delta = ok(f"  {diff}")

            date_str = fp.stem
            line = f"  {date_str:20s} {total:>7d} {high:>6d} {med:>6d} {low:>6d}"
            if high > 0:
                print(err(line) + delta)
            elif med > 0:
                print(warn(line) + delta)
            else:
                print(ok(line) + delta)

            prev_total = total
        except (json.JSONDecodeError, KeyError):
            print(dim(f"  {fp.name:20s}  (corrupt)"))

    print(f"{BOLD}{'=' * 70}{RESET}\n")


# ── Main orchestrator ─────────────────────────────────────────────────────────

def run_agent(args) -> int:
    suites = args.suites.split(",") if args.suites else ALL_SUITES
    client = HttpClient(args.python_url, args.rust_url, timeout=args.timeout)

    print(f"\n{BOLD}{'=' * 60}{RESET}")
    print(header(" PARITY AGENT"))
    print(f"{BOLD}{'=' * 60}{RESET}")
    print(f"  Python:  {args.python_url}")
    print(f"  Rust:    {args.rust_url}")
    print(f"  Suites:  {', '.join(suites)}")

    # Connectivity check + indexing status
    py_s, py_about = client.get("python", "/api/v1/about/", silent=True)
    rs_s, rs_about = client.get("rust", "/api/v1/about/", silent=True)

    if py_s is None:
        print(err(f"\n  Cannot reach Python service at {args.python_url}"))
        print("  Is the service running?\n")
        return 1
    if rs_s is None:
        print(err(f"\n  Cannot reach Rust service at {args.rust_url}"))
        print("  Is the service running?\n")
        return 1

    print(ok(f"  Both services reachable"))

    # Show indexing progress to contextualize results
    _, py_idx = client.get("python", "/api/v1/about/indexing/", silent=True)
    _, rs_idx = client.get("rust", "/api/v1/about/indexing/", silent=True)
    indexing_status = IndexingStatus.from_indexing_responses(py_idx, rs_idx)

    if isinstance(py_idx, dict) and isinstance(rs_idx, dict):
        py_head = py_idx.get("currentBlockNumber", "?")
        rs_head = rs_idx.get("currentBlockNumber", "?")
        py_erc20 = py_idx.get("erc20BlockNumber", "?")
        rs_erc20 = rs_idx.get("erc20BlockNumber", "?")
        py_mc = py_idx.get("masterCopiesBlockNumber", "?")
        rs_mc = rs_idx.get("masterCopiesBlockNumber", "?")
        print(f"\n  {header('Indexing Status:')}")

        # Chain head
        print(f"    Chain Head:      Python={py_head}  Rust={rs_head}", end="")
        if isinstance(py_head, int) and isinstance(rs_head, int) and py_head > 0:
            pct = rs_head / py_head * 100
            print(f"  ({pct:.1f}%)")
        else:
            print()

        # ERC20 progress
        print(f"    ERC20:           Python={py_erc20}  Rust={rs_erc20}", end="")
        if isinstance(py_erc20, int) and isinstance(rs_erc20, int) and py_erc20 > 0:
            pct = rs_erc20 / py_erc20 * 100
            print(f"  ({pct:.1f}%)")
        else:
            print()

        # Master copies progress
        print(f"    Master Copies:   Python={py_mc}  Rust={rs_mc}", end="")
        if isinstance(py_mc, int) and isinstance(rs_mc, int) and py_mc > 0:
            pct = rs_mc / py_mc * 100
            print(f"  ({pct:.1f}%)")
        else:
            print()

        # If DB is accessible, show actual Safe Events progress from history_indexingstatus
        if args.rust_dsn:
            try:
                import psycopg2
                conn = psycopg2.connect(args.rust_dsn)
                cur = conn.cursor()
                cur.execute(
                    "SELECT shard_id, block_number FROM history_indexingstatus "
                    "WHERE indexing_type = 1 ORDER BY shard_id"
                )
                se_rows = cur.fetchall()
                if se_rows:
                    min_block = min(r[1] for r in se_rows)
                    max_block = max(r[1] for r in se_rows)
                    ref = py_head if isinstance(py_head, int) else max_block
                    pct = min_block / ref * 100 if ref > 0 else 0
                    shards = ", ".join(f"s{r[0]}={r[1]:,}" for r in se_rows)
                    print(f"    Safe Events:     MIN={min_block:,}  ({pct:.1f}%)  [{shards}]")
                conn.close()
            except Exception:
                pass  # psycopg2 not available or DB not reachable

        # Warn if Rust is significantly behind
        # Use the most relevant "behind" metric: MIN of chain head and master copies
        behind_block = rs_mc if isinstance(rs_mc, int) else rs_head
        ref_block = py_head if isinstance(py_head, int) else None
        if isinstance(ref_block, int) and isinstance(behind_block, int):
            lag = ref_block - behind_block
            if lag > 1000:
                print(warn(f"\n    Rust is {lag:,} blocks behind on master copies — "
                           f"expect MEDIUM indexing-lag diffs"))

    if not indexing_status.is_synced:
        print(warn(f"    Reindex-aware mode: ERC20={indexing_status.erc20_pct:.0f}% "
                   f"MC={indexing_status.master_copies_pct:.0f}% — "
                   f"count/missing issues auto-downgraded to LOW"))

    # Discover test Safes
    safes = list(args.safes) if args.safes else []
    if not args.no_discover:
        print(dim(f"\n  Discovering Safes known to both services..."))
        discovered = discover_safes(client, CANDIDATE_SAFES)
        safes = list(dict.fromkeys(safes + discovered))
        print(f"  Found {len(safes)} Safes in both services")

    if not safes:
        print(warn("  No Safes found in both services — Safe-specific checks will be skipped"))

    # Run suites
    all_issues: list[Issue] = []

    suite_runners = {
        "api": lambda: run_api_suite(client, safes, verbose=args.verbose,
                                      indexing_status=indexing_status),
        "filters": lambda: run_filter_suite(client, safes,
                                             indexing_status=indexing_status),
        "errors": lambda: run_error_suite(client),
        "pagination": lambda: run_pagination_suite(client, safes),
        "writes": lambda: run_write_suite(client, safes),
        "perf": lambda: run_perf_suite(client, safes),
        "db": lambda: run_db_suite(args.python_dsn, args.rust_dsn,
                                   safe=safes[0] if safes else None),
    }

    for suite_name in suites:
        if suite_name not in suite_runners:
            print(warn(f"  Unknown suite: {suite_name}"))
            continue

        print(f"\n  Running {header(suite_name.upper())} suite...", end=" ", flush=True)
        try:
            suite_issues = suite_runners[suite_name]()
            all_issues.extend(suite_issues)
            n_high = sum(1 for i in suite_issues if i.severity in ("CRITICAL", "HIGH"))
            n_med = sum(1 for i in suite_issues if i.severity == "MEDIUM")
            if n_high > 0:
                print(err(f"{n_high} high, {n_med} medium"))
            elif n_med > 0:
                print(warn(f"{n_med} medium"))
            elif suite_issues:
                print(dim(f"{len(suite_issues)} low/info"))
            else:
                print(ok("clean"))
        except Exception as e:
            print(err(f"ERROR: {e}"))
            if args.verbose:
                traceback.print_exc()
            all_issues.append(Issue(suite_name, "runner", "HIGH", "SUITE_ERROR", str(e)))

    # Report
    report = build_json_report(all_issues)
    use_json = args.json or bool(args.save)

    if use_json:
        print(json.dumps(report, indent=2, default=str))
        high_count = report["summary"]["high"] + report["summary"]["critical"]
    else:
        high_count = print_report(all_issues, verbose=args.verbose)

    # Auto-save to history
    history_path = auto_save_history(report)
    print(dim(f"  History saved to {history_path}"), file=sys.stderr)

    if args.save:
        with open(args.save, "w") as f:
            json.dump(report, f, indent=2, default=str)
        print(dim(f"  Report saved to {args.save}"), file=sys.stderr)

    if args.diff_from:
        compare_to_baseline(all_issues, args.diff_from)

    return 1 if high_count > 0 else 0


def main():
    parser = argparse.ArgumentParser(
        description="Parity Agent: comprehensive Django vs Rust equivalence checker"
    )
    parser.add_argument("--python-url", default=PYTHON_BASE, help="Python service URL")
    parser.add_argument("--rust-url", default=RUST_BASE, help="Rust service URL")
    parser.add_argument("--python-dsn", default=PYTHON_DSN, help="Python DB DSN (for db suite)")
    parser.add_argument("--rust-dsn", default=RUST_DSN, help="Rust DB DSN (for db suite)")
    parser.add_argument("--suite", "--suites", dest="suites",
                        help=f"Comma-separated suites to run (default: all). "
                             f"Options: {','.join(ALL_SUITES)}")
    parser.add_argument("--safe", action="append", dest="safes", default=[],
                        metavar="ADDRESS", help="Safe address to test (repeatable)")
    parser.add_argument("--no-discover", action="store_true",
                        help="Skip auto-discovery, only use --safe addresses")
    parser.add_argument("--timeout", type=int, default=15, help="HTTP timeout in seconds")
    parser.add_argument("--json", action="store_true", help="JSON output")
    parser.add_argument("--save", metavar="FILE", help="Save report to file")
    parser.add_argument("--diff-from", metavar="FILE", help="Compare against baseline")
    parser.add_argument("--watch", type=int, metavar="MINUTES",
                        help="Re-run every N minutes")
    parser.add_argument("-v", "--verbose", action="store_true", help="Show all issues")
    parser.add_argument("--trend", action="store_true",
                        help="Print issue count trend from saved history")
    args = parser.parse_args()

    if args.trend:
        print_trend()
        sys.exit(0)

    if args.watch:
        run_count = 0
        while True:
            run_count += 1
            print(f"\n{'=' * 60}")
            print(f" Watch run #{run_count} — {datetime.now().strftime('%H:%M:%S')}")
            print(f"{'=' * 60}")
            try:
                run_agent(args)
            except KeyboardInterrupt:
                print("\nStopped.")
                sys.exit(0)
            except Exception:
                traceback.print_exc()
            print(f"\n  Next run in {args.watch} minutes... (Ctrl+C to stop)")
            try:
                time.sleep(args.watch * 60)
            except KeyboardInterrupt:
                print("\nStopped.")
                sys.exit(0)
    else:
        exit_code = run_agent(args)
        sys.exit(exit_code)


if __name__ == "__main__":
    main()
