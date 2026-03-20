#!/usr/bin/env python3
"""
DB Parity Check: Python vs Rust Safe Transaction Service

Connects directly to both PostgreSQL databases and compares schemas,
row counts, and sampled row data for every key table.

Usage:
  python db_parity_check.py \
    --python-dsn "postgres://user:pass@host/db" \
    --rust-dsn   "postgres://postgres:postgres@localhost:5433/safe_tx_test"

  python db_parity_check.py --safe 0x6c5Daa84E5dE9AE90Ed25b4d3a268ef0F39177E6
  python db_parity_check.py --schema-only
  python db_parity_check.py --counts-only
  python db_parity_check.py --tables history_safecontract,history_multisigtransaction
  python db_parity_check.py --json --save /tmp/db_baseline.json
  python db_parity_check.py --diff-from /tmp/db_baseline.json
"""

import argparse
import json
import sys
from dataclasses import dataclass, field
from datetime import datetime, timezone
from decimal import Decimal
from typing import Any

import os
from pathlib import Path

import psycopg2
import psycopg2.extras

# ── Load .env from scripts/ directory ─────────────────────────────────────────

def _load_dotenv():
    """Load key=value pairs from scripts/.env (same directory as this file)."""
    env_path = Path(__file__).parent / ".env"
    if not env_path.exists():
        return
    for line in env_path.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if "=" in line:
            key, _, value = line.partition("=")
            os.environ.setdefault(key.strip(), value.strip())

_load_dotenv()

# ── Defaults (from .env or fallback) ─────────────────────────────────────────

PYTHON_DSN = os.environ.get("PYTHON_DSN", "")
RUST_DSN = os.environ.get("RUST_DSN", "")

# ── ANSI colours ──────────────────────────────────────────────────────────────

GREEN = "\033[92m"
YELLOW = "\033[93m"
RED = "\033[91m"
BOLD = "\033[1m"
DIM = "\033[2m"
RESET = "\033[0m"


def ok(msg):
    return f"{GREEN}{msg}{RESET}"


def warn(msg):
    return f"{YELLOW}{msg}{RESET}"


def err(msg):
    return f"{RED}{msg}{RESET}"


def dim(msg):
    return f"{DIM}{msg}{RESET}"


# ── Table definitions ────────────────────────────────────────────────────────

# No global skip fields — Python DB is the reference implementation.
# Every difference is surfaced, including auto-increment IDs and timestamps.
GLOBAL_SKIP_FIELDS: set[str] = set()


@dataclass
class AltJoin:
    """Alternative join strategy for tables whose PK is auto-increment and diverges
    between databases. Instead of matching rows by PK, we fetch rows via a custom SQL
    query and match them using `match_cols` (logical key)."""
    join_sql: str  # SQL with {limit} placeholder; must SELECT * plus any extra join cols
    match_cols: list[str]  # columns to use as the logical match key


@dataclass
class TableSpec:
    name: str
    pk_cols: list[str]
    safe_col: str | None = None  # column to filter by --safe address
    skip_fields: set[str] = field(default_factory=set)  # table-specific skips
    python_name: str | None = None  # if Python uses a different table name
    python_pk_cols: list[str] | None = None  # if Python uses different PK column names
    alt_join: AltJoin | None = None  # alternative join strategy for auto-increment PKs


TABLES = [
    TableSpec("history_safecontract", ["address"], safe_col="address"),
    TableSpec("history_safelaststatus", ["address"], safe_col="address"),
    TableSpec(
        "history_safestatus",
        ["address", "nonce"],
        safe_col="address",
    ),
    TableSpec("history_multisigtransaction", ["safe_tx_hash"], safe_col="safe"),
    TableSpec(
        "history_multisigconfirmation",
        ["multisig_transaction_hash", "owner"],
    ),
    TableSpec("history_ethereumtx", ["tx_hash"]),
    TableSpec("history_ethereumblock", ["number"]),
    TableSpec(
        "history_erc20transfer",
        ["ethereum_tx_id", "log_index"],
    ),
    TableSpec(
        "history_erc721transfer",
        ["ethereum_tx_id", "log_index"],
    ),
    TableSpec(
        "history_internaltx",
        ["ethereum_tx_id", "trace_address"],
    ),
    TableSpec("history_moduletransaction", ["internal_tx_id"], safe_col="safe"),
    TableSpec(
        "history_saferelevanttransaction",
        ["ethereum_tx_id", "safe"],
        safe_col="safe",
    ),
    TableSpec(
        "history_safemessage",
        ["message_hash"],
        safe_col="safe",
        python_name="safe_messages_safemessage",
    ),
    TableSpec(
        "history_safemessageconfirmation",
        ["message_hash", "owner"],
        python_name="safe_messages_safemessageconfirmation",
        python_pk_cols=["safe_message_id", "owner"],
    ),
    TableSpec("history_safemastercopy", ["address"]),
    TableSpec("history_proxyfactory", ["address"]),
    TableSpec("history_indexingstatus", ["indexing_type"]),
    TableSpec(
        "history_safecontractdelegate",
        ["safe_contract_id", "delegate", "delegator"],
        safe_col="safe_contract_id",
    ),
    TableSpec("tokens_token", ["address"]),
    TableSpec(
        "history_internaltxdecoded",
        ["internal_tx_id"],
        alt_join=AltJoin(
            join_sql=(
                "SELECT d.*, t.trace_address, t.ethereum_tx_id AS _join_tx_id "
                "FROM history_internaltxdecoded d "
                "JOIN history_internaltx t ON t.id = d.internal_tx_id "
                "ORDER BY t.ethereum_tx_id, t.trace_address "
                "LIMIT {limit}"
            ),
            match_cols=["_join_tx_id", "trace_address", "function_name"],
        ),
    ),
    TableSpec("history_chain", ["chain_id"]),
]

TABLE_BY_NAME = {t.name: t for t in TABLES}


# ── Diff model ────────────────────────────────────────────────────────────────


@dataclass
class DbDiff:
    table: str
    kind: str  # SCHEMA_MISSING | SCHEMA_EXTRA | SCHEMA_TYPE | COUNT | DATA_MISMATCH
    column: str | None = None
    py_val: Any = None
    rs_val: Any = None
    row_pk: Any = None  # PK of the differing row (for DATA_MISMATCH)

    def key(self) -> str:
        parts = [self.kind, self.table]
        if self.column:
            parts.append(self.column)
        if self.row_pk:
            parts.append(str(self.row_pk))
        return ":".join(parts)

    def __str__(self) -> str:
        if self.kind == "SCHEMA_MISSING":
            return f"SCHEMA_MISSING: {self.table}.{self.column} — Python has it, Rust does not"
        if self.kind == "SCHEMA_EXTRA":
            return f"SCHEMA_EXTRA: {self.table}.{self.column} — Rust has it, Python does not"
        if self.kind == "SCHEMA_TYPE":
            return (
                f"SCHEMA_TYPE: {self.table}.{self.column} — "
                f"Python={self.py_val}  Rust={self.rs_val}"
            )
        if self.kind == "COUNT":
            return (
                f"COUNT: {self.table} — "
                f"Python={self.py_val}  Rust={self.rs_val}"
            )
        # DATA_MISMATCH
        pk_str = _format_pk(self.row_pk)
        return (
            f"DATA_MISMATCH: {self.table}.{self.column}  [pk={pk_str}]\n"
            f"    - Python: {_format_value(self.py_val)}\n"
            f"    + Rust:   {_format_value(self.rs_val)}"
        )


def _format_value(val: Any) -> str:
    if isinstance(val, (bytes, memoryview)):
        b = bytes(val)
        if len(b) <= 32:
            return f"0x{b.hex()}"
        return f"0x{b[:16].hex()}... ({len(b)} bytes)"
    if isinstance(val, list):
        formatted = [_format_value(v) for v in val[:5]]
        suffix = f" ...+{len(val) - 5}" if len(val) > 5 else ""
        return f"[{', '.join(formatted)}{suffix}]"
    if val is None:
        return "NULL"
    return repr(val)


def _format_pk(pk: Any) -> str:
    if isinstance(pk, tuple):
        return ", ".join(_format_value(v) for v in pk)
    return _format_value(pk)


# ── Core checker ──────────────────────────────────────────────────────────────


class DbParityChecker:
    def __init__(self, python_dsn: str, rust_dsn: str, log_file=None):
        self.python_dsn = python_dsn
        self.rust_dsn = rust_dsn
        self.py_conn = None
        self.rs_conn = None
        self.results: dict[str, list[DbDiff]] = {}
        self._log = log_file or sys.stdout  # progress output destination

    def _print(self, *args, **kwargs):
        """Print progress to log (stderr when --json, stdout otherwise)."""
        kwargs.setdefault("file", self._log)
        print(*args, **kwargs)

    def connect(self):
        self._print(f"\n  Connecting to Python DB...", end=" ", flush=True)
        self.py_conn = psycopg2.connect(self.python_dsn)
        self.py_conn.set_session(readonly=True, autocommit=True)
        self._print(ok("OK"))

        self._print(f"  Connecting to Rust DB...", end=" ", flush=True)
        self.rs_conn = psycopg2.connect(self.rust_dsn)
        self.rs_conn.set_session(readonly=True, autocommit=True)
        self._print(ok("OK"))

    def close(self):
        if self.py_conn:
            self.py_conn.close()
        if self.rs_conn:
            self.rs_conn.close()

    # ── Schema check ─────────────────────────────────────────────────────────

    def _get_columns(self, conn, table_name: str) -> dict[str, str]:
        """Returns {column_name: data_type} for the given table."""
        with conn.cursor() as cur:
            cur.execute(
                """
                SELECT column_name, data_type
                FROM information_schema.columns
                WHERE table_name = %s
                ORDER BY ordinal_position
                """,
                (table_name,),
            )
            return {row[0]: row[1] for row in cur.fetchall()}

    def _py_table(self, spec: TableSpec) -> str:
        """Return the table name to use on the Python side."""
        return spec.python_name or spec.name

    def check_schema(self, spec: TableSpec) -> list[DbDiff]:
        diffs: list[DbDiff] = []
        py_cols = self._get_columns(self.py_conn, self._py_table(spec))
        rs_cols = self._get_columns(self.rs_conn, spec.name)

        if not py_cols and not rs_cols:
            return diffs  # table doesn't exist on either side

        if not py_cols:
            diffs.append(DbDiff(spec.name, "SCHEMA_MISSING", column="(entire table)"))
            return diffs
        if not rs_cols:
            diffs.append(DbDiff(spec.name, "SCHEMA_EXTRA", column="(entire table)"))
            return diffs

        all_skip = GLOBAL_SKIP_FIELDS | spec.skip_fields

        for col, dtype in py_cols.items():
            if col in all_skip:
                continue
            if col not in rs_cols:
                diffs.append(DbDiff(spec.name, "SCHEMA_MISSING", column=col))
            elif rs_cols[col] != dtype:
                diffs.append(
                    DbDiff(spec.name, "SCHEMA_TYPE", column=col, py_val=dtype, rs_val=rs_cols[col])
                )

        for col in rs_cols:
            if col in all_skip:
                continue
            if col not in py_cols:
                diffs.append(DbDiff(spec.name, "SCHEMA_EXTRA", column=col))

        return diffs

    # ── Count check ──────────────────────────────────────────────────────────

    def _count_rows(self, conn, table_name: str, safe_filter: bytes | None = None, safe_col: str | None = None) -> int | None:
        """Count rows in a table. Returns None if the table doesn't exist."""
        try:
            with conn.cursor() as cur:
                if safe_filter and safe_col:
                    cur.execute(
                        f"SELECT COUNT(*) FROM {table_name} WHERE {safe_col} = %s",
                        (psycopg2.Binary(safe_filter),),
                    )
                else:
                    cur.execute(f"SELECT COUNT(*) FROM {table_name}")
                return cur.fetchone()[0]
        except psycopg2.errors.UndefinedTable:
            conn.rollback()
            return None

    def check_counts(self, spec: TableSpec, safe_filter: bytes | None = None) -> list[DbDiff]:
        diffs: list[DbDiff] = []
        safe_col = spec.safe_col if safe_filter else None
        py_count = self._count_rows(self.py_conn, self._py_table(spec), safe_filter, safe_col)
        rs_count = self._count_rows(self.rs_conn, spec.name, safe_filter, safe_col)

        if py_count is None or rs_count is None:
            return diffs

        if rs_count > py_count:
            diffs.append(DbDiff(spec.name, "COUNT", py_val=py_count, rs_val=rs_count))

        return diffs

    # ── Data check ───────────────────────────────────────────────────────────

    def _fetch_pks(
        self, conn, spec: TableSpec, safe_filter: bytes | None, limit: int
    ) -> list[tuple]:
        """Fetch PK tuples from the table."""
        pk_list = ", ".join(spec.pk_cols)
        where = ""
        params: list[Any] = []
        if safe_filter and spec.safe_col:
            where = f"WHERE {spec.safe_col} = %s"
            params.append(psycopg2.Binary(safe_filter))
        params.append(limit)

        try:
            with conn.cursor() as cur:
                cur.execute(
                    f"SELECT {pk_list} FROM {spec.name} {where} ORDER BY {pk_list} LIMIT %s",
                    params,
                )
                rows = cur.fetchall()
                return [tuple(row) for row in rows]
        except psycopg2.errors.UndefinedTable:
            conn.rollback()
            return []

    def _fetch_rows_by_pks(
        self, conn, spec: TableSpec, pks: list[tuple]
    ) -> dict[tuple, dict]:
        """Fetch full rows keyed by PK tuple."""
        if not pks:
            return {}

        n_pk = len(spec.pk_cols)

        if n_pk == 1:
            pk_col = spec.pk_cols[0]
            pk_values = [pk[0] for pk in pks]
            # Use ANY for single-column PKs
            with conn.cursor(cursor_factory=psycopg2.extras.RealDictCursor) as cur:
                cur.execute(
                    f"SELECT * FROM {spec.name} WHERE {pk_col} = ANY(%s)",
                    (pk_values,),
                )
                rows = cur.fetchall()
            return {(row[pk_col],): dict(row) for row in rows}
        else:
            # Compound PK — use VALUES list
            pk_cols_str = ", ".join(spec.pk_cols)
            placeholders = ", ".join(
                "(" + ", ".join("%s" for _ in range(n_pk)) + ")" for _ in pks
            )
            flat_values = []
            for pk in pks:
                flat_values.extend(pk)

            with conn.cursor(cursor_factory=psycopg2.extras.RealDictCursor) as cur:
                cur.execute(
                    f"SELECT * FROM {spec.name} WHERE ({pk_cols_str}) IN (VALUES {placeholders})",
                    flat_values,
                )
                rows = cur.fetchall()
            return {
                tuple(row[c] for c in spec.pk_cols): dict(row) for row in rows
            }

    @staticmethod
    def _values_equal(a: Any, b: Any) -> bool:
        """Compare two database values, handling type coercion."""
        if a is None and b is None:
            return True
        if a is None or b is None:
            return False

        # bytes / memoryview
        if isinstance(a, (bytes, memoryview)) and isinstance(b, (bytes, memoryview)):
            return bytes(a) == bytes(b)

        # Decimal normalization
        if isinstance(a, Decimal) and isinstance(b, Decimal):
            return a.normalize() == b.normalize()

        # int vs Decimal
        if isinstance(a, (int, Decimal)) and isinstance(b, (int, Decimal)):
            return Decimal(a) == Decimal(b)

        # datetime — compare as UTC
        if isinstance(a, datetime) and isinstance(b, datetime):
            a_utc = a.astimezone(timezone.utc) if a.tzinfo else a
            b_utc = b.astimezone(timezone.utc) if b.tzinfo else b
            return a_utc == b_utc

        # lists (BYTEA arrays, etc.)
        if isinstance(a, list) and isinstance(b, list):
            if len(a) != len(b):
                return False
            return all(DbParityChecker._values_equal(x, y) for x, y in zip(a, b))

        return a == b

    def check_data(
        self, spec: TableSpec, sample: int, safe_filter: bytes | None = None
    ) -> list[DbDiff]:
        # Use alternative join strategy if configured (for tables with auto-increment PKs)
        if spec.alt_join:
            return self._check_data_alt_join(spec, sample)

        diffs: list[DbDiff] = []
        all_skip = GLOBAL_SKIP_FIELDS | spec.skip_fields

        # Build a spec variant for the Python side (may use different table/column names)
        py_spec = TableSpec(
            name=self._py_table(spec),
            pk_cols=spec.python_pk_cols or spec.pk_cols,
            safe_col=spec.safe_col,
            skip_fields=spec.skip_fields,
        )

        # Fetch PK sample from Python (5x to maximise intersection)
        py_pks = self._fetch_pks(self.py_conn, py_spec, safe_filter, sample * 5)
        if not py_pks:
            return diffs

        # Fetch matching rows from both sides
        py_rows = self._fetch_rows_by_pks(self.py_conn, py_spec, py_pks)
        rs_rows = self._fetch_rows_by_pks(self.rs_conn, spec, py_pks)

        # Intersection
        common_pks = sorted(set(py_rows.keys()) & set(rs_rows.keys()), key=str)
        if len(common_pks) > sample:
            common_pks = common_pks[:sample]

        if not common_pks:
            return diffs

        # Compare field by field
        for pk in common_pks:
            py_row = py_rows[pk]
            rs_row = rs_rows[pk]

            for col in py_row:
                if col in all_skip:
                    continue
                if col not in rs_row:
                    continue  # schema diff already caught this

                py_val = py_row[col]
                rs_val = rs_row[col]

                if not self._values_equal(py_val, rs_val):
                    diffs.append(
                        DbDiff(
                            spec.name,
                            "DATA_MISMATCH",
                            column=col,
                            py_val=py_val,
                            rs_val=rs_val,
                            row_pk=pk,
                        )
                    )

        return diffs

    def _check_data_alt_join(
        self, spec: TableSpec, sample: int
    ) -> list[DbDiff]:
        """Compare rows using an alternative join strategy based on logical keys
        instead of auto-increment PKs."""
        diffs: list[DbDiff] = []
        all_skip = GLOBAL_SKIP_FIELDS | spec.skip_fields
        alt = spec.alt_join
        limit = sample * 5

        py_table = self._py_table(spec)
        # Build the query for each side, replacing table name as needed
        py_sql = alt.join_sql.replace(spec.name, py_table).format(limit=limit)
        rs_sql = alt.join_sql.format(limit=limit)

        try:
            with self.py_conn.cursor(cursor_factory=psycopg2.extras.RealDictCursor) as cur:
                cur.execute(py_sql)
                py_all = [dict(row) for row in cur.fetchall()]
        except psycopg2.errors.UndefinedTable:
            self.py_conn.rollback()
            return diffs

        try:
            with self.rs_conn.cursor(cursor_factory=psycopg2.extras.RealDictCursor) as cur:
                cur.execute(rs_sql)
                rs_all = [dict(row) for row in cur.fetchall()]
        except psycopg2.errors.UndefinedTable:
            self.rs_conn.rollback()
            return diffs

        # Key rows by the logical match columns
        def make_key(row: dict) -> tuple:
            parts = []
            for c in alt.match_cols:
                v = row.get(c)
                if isinstance(v, (bytes, memoryview)):
                    v = bytes(v)
                parts.append(v)
            return tuple(parts)

        py_by_key = {make_key(r): r for r in py_all}
        rs_by_key = {make_key(r): r for r in rs_all}

        common_keys = sorted(set(py_by_key) & set(rs_by_key), key=str)
        if len(common_keys) > sample:
            common_keys = common_keys[:sample]

        # Skip columns that are part of the join machinery or auto-increment IDs
        extra_skip = set(alt.match_cols) | {"id", "internal_tx_id", "trace_address", "_join_tx_id"}

        for key in common_keys:
            py_row = py_by_key[key]
            rs_row = rs_by_key[key]

            for col in py_row:
                if col in all_skip or col in extra_skip:
                    continue
                if col not in rs_row:
                    continue

                py_val = py_row[col]
                rs_val = rs_row[col]

                if not self._values_equal(py_val, rs_val):
                    diffs.append(
                        DbDiff(
                            spec.name,
                            "DATA_MISMATCH",
                            column=col,
                            py_val=py_val,
                            rs_val=rs_val,
                            row_pk=key,
                        )
                    )

        return diffs

    # ── Full run ─────────────────────────────────────────────────────────────

    def run_all(
        self,
        specs: list[TableSpec],
        sample: int = 20,
        safe_filter: bytes | None = None,
        schema_only: bool = False,
        counts_only: bool = False,
    ) -> dict[str, list[DbDiff]]:
        self._print(f"\n{BOLD}{'=' * 50}{RESET}")
        self._print(f"{BOLD} DB Parity Check — Python vs Rust{RESET}")
        self._print(f"{BOLD}{'=' * 50}{RESET}")
        self._print(f"  Python: {_mask_dsn(self.python_dsn)}")
        self._print(f"  Rust:   {_mask_dsn(self.rust_dsn)}")
        if safe_filter:
            self._print(f"  Filter: --safe 0x{safe_filter.hex()}")
        self._print()

        self.connect()

        for spec in specs:
            label = spec.name
            all_diffs: list[DbDiff] = []

            # Schema
            if not counts_only:
                schema_diffs = self.check_schema(spec)
                all_diffs.extend(schema_diffs)

            # Counts
            if not schema_only:
                count_diffs = self.check_counts(spec, safe_filter)
                all_diffs.extend(count_diffs)

            # Data
            if not schema_only and not counts_only:
                data_diffs = self.check_data(spec, sample, safe_filter)
                all_diffs.extend(data_diffs)

            self.results[label] = all_diffs

            # Print inline progress
            self._print_table_result(spec, safe_filter, sample, schema_only, counts_only)

        self.close()
        return self.results

    def _print_table_result(
        self,
        spec: TableSpec,
        safe_filter: bytes | None,
        sample: int,
        schema_only: bool,
        counts_only: bool,
    ):
        diffs = self.results.get(spec.name, [])
        schema_diffs = [d for d in diffs if d.kind.startswith("SCHEMA")]
        count_diffs = [d for d in diffs if d.kind == "COUNT"]
        data_diffs = [d for d in diffs if d.kind == "DATA_MISMATCH"]

        self._print(f"\n{BOLD}[{spec.name}]{RESET}")

        # Schema line
        if not counts_only:
            if schema_diffs:
                for d in schema_diffs:
                    self._print(f"  {err('Schema:')}  {d}")
            else:
                py_cols = self._get_columns(self.py_conn, self._py_table(spec))
                rs_cols = self._get_columns(self.rs_conn, spec.name)
                if py_cols or rs_cols:
                    n = len(set(py_cols) & set(rs_cols))
                    self._print(f"  Schema:  {ok(f'{n} columns match')}")
                else:
                    self._print(f"  Schema:  {dim('table not found on either side')}")

        # Count line
        if not schema_only:
            safe_col = spec.safe_col if safe_filter else None
            py_c = self._count_rows(self.py_conn, self._py_table(spec), safe_filter, safe_col)
            rs_c = self._count_rows(self.rs_conn, spec.name, safe_filter, safe_col)
            if py_c is not None and rs_c is not None:
                delta = rs_c - py_c
                if delta == 0:
                    self._print(f"  Rows:    Python={py_c}  Rust={rs_c}  {ok('match')}")
                elif delta < 0:
                    self._print(
                        f"  Rows:    Python={py_c}  Rust={rs_c}  "
                        f"{warn(f'Rust {delta} (indexing lag)')}"
                    )
                else:
                    self._print(
                        f"  Rows:    Python={py_c}  Rust={rs_c}  "
                        f"{err(f'Rust +{delta} (unexpected)')}"
                    )
            elif py_c is None and rs_c is None:
                self._print(f"  Rows:    {dim('table not found on either side')}")
            elif py_c is None:
                self._print(f"  Rows:    {warn('table not found in Python DB')}")
            else:
                self._print(f"  Rows:    {warn('table not found in Rust DB')}")

        # Data line
        if not schema_only and not counts_only:
            if data_diffs:
                # Group by column
                cols_affected: dict[str, list[DbDiff]] = {}
                for d in data_diffs:
                    cols_affected.setdefault(d.column, []).append(d)
                self._print(f"  Data:    {err(f'{len(data_diffs)} value diff(s)')}")
                for col, col_diffs in cols_affected.items():
                    self._print(f"    {err(f'{col}')} — {len(col_diffs)} row(s) differ")
                    # Show first 3 examples
                    for d in col_diffs[:3]:
                        pk_str = _format_pk(d.row_pk)
                        self._print(
                            f"      pk={pk_str}: "
                            f"Python={_format_value(d.py_val)}  "
                            f"Rust={_format_value(d.rs_val)}"
                        )
                    if len(col_diffs) > 3:
                        self._print(f"      ... and {len(col_diffs) - 3} more")
            else:
                # Check if we had any data to compare
                py_spec_for_check = TableSpec(
                    name=self._py_table(spec),
                    pk_cols=spec.python_pk_cols or spec.pk_cols,
                    safe_col=spec.safe_col,
                )
                py_pks = self._fetch_pks(self.py_conn, py_spec_for_check, safe_filter, 1)
                rs_pks = self._fetch_pks(self.rs_conn, spec, safe_filter, 1)
                if py_pks and rs_pks:
                    self._print(f"  Data:    {ok('all sampled rows match')}")
                elif not py_pks and not rs_pks:
                    self._print(f"  Data:    {dim('no rows to compare')}")
                elif not py_pks:
                    self._print(f"  Data:    {dim('no rows in Python DB')}")
                else:
                    self._print(f"  Data:    {dim('no rows in Rust DB')}")


# ── Helpers ───────────────────────────────────────────────────────────────────


def _mask_dsn(dsn: str) -> str:
    """Mask password in DSN for display."""
    import re
    return re.sub(r"://([^:]+):([^@]+)@", r"://\1:****@", dsn)


def address_to_bytes(addr: str) -> bytes:
    """Convert a 0x-prefixed hex address to 20 bytes."""
    addr = addr.strip()
    if addr.startswith("0x") or addr.startswith("0X"):
        addr = addr[2:]
    return bytes.fromhex(addr.lower())


# ── Reporting ─────────────────────────────────────────────────────────────────


def print_summary(results: dict[str, list[DbDiff]]) -> int:
    schema_issues = 0
    count_issues = 0
    data_issues = 0

    for diffs in results.values():
        for d in diffs:
            if d.kind.startswith("SCHEMA"):
                schema_issues += 1
            elif d.kind == "COUNT":
                count_issues += 1
            elif d.kind == "DATA_MISMATCH":
                data_issues += 1

    total = schema_issues + count_issues + data_issues

    print(f"\n{BOLD}{'=' * 50}{RESET}")
    tables_with_issues = sum(1 for diffs in results.values() if diffs)
    if total == 0:
        print(ok(f"All clear! No issues across {len(results)} tables."))
    else:
        parts = []
        if schema_issues:
            parts.append(f"{schema_issues} schema")
        if count_issues:
            parts.append(f"{count_issues} count")
        if data_issues:
            parts.append(f"{data_issues} data")
        print(
            err(
                f"SUMMARY: {', '.join(parts)} issue(s) "
                f"in {tables_with_issues}/{len(results)} tables."
            )
        )
    print(f"{BOLD}{'=' * 50}{RESET}\n")

    return total


def build_json_report(results: dict[str, list[DbDiff]]) -> dict:
    out = {
        "saved_at": datetime.now(timezone.utc).isoformat(),
        "tables": {},
    }
    total_issues = 0
    for table, diffs in results.items():
        table_out = {
            "schema": [],
            "count": [],
            "data": [],
        }
        for d in diffs:
            entry = {
                "kind": d.kind,
                "column": d.column,
                "python": _format_value(d.py_val),
                "rust": _format_value(d.rs_val),
            }
            if d.row_pk:
                entry["row_pk"] = _format_pk(d.row_pk)
            if d.kind.startswith("SCHEMA"):
                table_out["schema"].append(entry)
            elif d.kind == "COUNT":
                table_out["count"].append(entry)
            else:
                table_out["data"].append(entry)
            total_issues += 1
        out["tables"][table] = table_out

    out["summary"] = {
        "tables_checked": len(results),
        "total_issues": total_issues,
        "ok": total_issues == 0,
    }
    return out


def print_json_report(results: dict[str, list[DbDiff]]) -> int:
    report = build_json_report(results)
    print(json.dumps(report, indent=2, default=str))
    return report["summary"]["total_issues"]


def compare_to_baseline(results: dict[str, list[DbDiff]], baseline_path: str) -> None:
    try:
        with open(baseline_path) as f:
            baseline = json.load(f)
    except (FileNotFoundError, json.JSONDecodeError) as e:
        print(warn(f"Could not load baseline {baseline_path!r}: {e}"))
        return

    saved_at = baseline.get("saved_at", "unknown")

    # Build sets of diff keys from baseline
    baseline_keys: set[str] = set()
    for table, table_data in baseline.get("tables", {}).items():
        for category in ("schema", "count", "data"):
            for d in table_data.get(category, []):
                key = f"{d['kind']}:{table}"
                if d.get("column"):
                    key += f":{d['column']}"
                baseline_keys.add(key)

    # Build sets from current
    current_keys: set[str] = set()
    for table, diffs in results.items():
        for d in diffs:
            current_keys.add(d.key())

    fixed = sorted(baseline_keys - current_keys)
    regressed = sorted(current_keys - baseline_keys)
    persisting = sorted(baseline_keys & current_keys)

    print(f"\n{BOLD}{'=' * 50}{RESET}")
    print(f"{BOLD} Regression Summary vs baseline (saved {saved_at}){RESET}")
    print(f"{BOLD}{'=' * 50}{RESET}")

    if fixed:
        print(f"\n{GREEN}  Fixed ({len(fixed)}):{RESET}")
        for k in fixed:
            print(f"    {ok(k)}")
    if regressed:
        print(f"\n{RED}  Regressed ({len(regressed)}):{RESET}")
        for k in regressed:
            print(f"    {err(k)}")
    if persisting:
        print(f"\n{DIM}  Persisting ({len(persisting)}):{RESET}")
        for k in persisting:
            print(f"    {dim(k)}")

    if not fixed and not regressed:
        print(f"\n  No change vs baseline.")
    print(f"{BOLD}{'=' * 50}{RESET}\n")


# ── Entry point ───────────────────────────────────────────────────────────────


def main():
    parser = argparse.ArgumentParser(
        description="DB parity check: Python vs Rust Safe TX service"
    )
    parser.add_argument("--python-dsn", default=PYTHON_DSN, help="Python DB DSN")
    parser.add_argument("--rust-dsn", default=RUST_DSN, help="Rust DB DSN")
    parser.add_argument(
        "--tables",
        help="Comma-separated list of tables to check (default: all)",
    )
    parser.add_argument(
        "--safe",
        metavar="ADDRESS",
        help="Filter Safe-related tables by this address",
    )
    parser.add_argument(
        "--sample",
        type=int,
        default=20,
        help="Max rows to sample per table (default: 20)",
    )
    parser.add_argument("--schema-only", action="store_true", help="Only compare schemas")
    parser.add_argument("--counts-only", action="store_true", help="Only compare row counts")
    parser.add_argument("--json", action="store_true", help="Output JSON report")
    parser.add_argument("--save", metavar="FILE", help="Save JSON results to FILE")
    parser.add_argument(
        "--diff-from", metavar="FILE", help="Compare against a saved baseline FILE"
    )
    args = parser.parse_args()

    # Determine which tables to check
    if args.tables:
        table_names = [t.strip() for t in args.tables.split(",")]
        specs = []
        for name in table_names:
            if name in TABLE_BY_NAME:
                specs.append(TABLE_BY_NAME[name])
            else:
                print(err(f"Unknown table: {name}"))
                print(f"  Available: {', '.join(TABLE_BY_NAME.keys())}")
                sys.exit(2)
    else:
        specs = TABLES

    # Parse Safe address
    safe_filter = None
    if args.safe:
        safe_filter = address_to_bytes(args.safe)

    use_json = args.json or bool(args.save)
    log_file = sys.stderr if use_json else sys.stdout

    checker = DbParityChecker(args.python_dsn, args.rust_dsn, log_file=log_file)
    try:
        results = checker.run_all(
            specs,
            sample=args.sample,
            safe_filter=safe_filter,
            schema_only=args.schema_only,
            counts_only=args.counts_only,
        )
    except psycopg2.OperationalError as e:
        print(err(f"\nConnection error: {e}"))
        sys.exit(2)

    if use_json:
        total = print_json_report(results)
    else:
        total = print_summary(results)

    if args.save:
        report = build_json_report(results)
        with open(args.save, "w") as f:
            json.dump(report, f, indent=2, default=str)
        print(dim(f"Results saved to {args.save}"), file=sys.stderr)

    if args.diff_from:
        compare_to_baseline(results, args.diff_from)

    sys.exit(1 if total else 0)


if __name__ == "__main__":
    main()
