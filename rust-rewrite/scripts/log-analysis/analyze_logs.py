#!/usr/bin/env python3
"""
Analyze parsed log files from the Loki fetcher.

Usage:
    python3 analyze_logs.py output/loki_worker_*.log
    python3 analyze_logs.py output/loki_worker_*.log --report crashes
    python3 analyze_logs.py output/loki_worker_*.log --report indexing
    python3 analyze_logs.py output/loki_worker_*.log --report all
"""

import argparse
import re
import sys
from collections import Counter, defaultdict
from datetime import datetime


LOG_PATTERN = re.compile(
    r"\[(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2})\] \[(\w+)/(\w+)\] (.*)"
)


def parse_log_file(path: str) -> list[dict]:
    """Parse a log file into structured entries."""
    entries = []
    with open(path) as f:
        for line in f:
            line = line.rstrip()
            m = LOG_PATTERN.match(line)
            if m:
                ts_str, container, pod_suffix, message = m.groups()
                ts = datetime.strptime(ts_str, "%Y-%m-%d %H:%M:%S")

                # Extract log level
                level = "INFO"
                for lvl in ["ERROR", "WARN", "DEBUG", "TRACE"]:
                    if lvl in message:
                        level = lvl
                        break

                # Extract module
                module = "unknown"
                mod_match = re.search(r"(\w+::\w+(?:::\w+)*)\s*:", message)
                if mod_match:
                    module = mod_match.group(1)

                entries.append({
                    "ts": ts,
                    "container": container,
                    "pod": pod_suffix,
                    "level": level,
                    "module": module,
                    "message": message,
                    "raw": line,
                })
            else:
                entries.append({
                    "ts": None,
                    "container": "?",
                    "pod": "?",
                    "level": "?",
                    "module": "?",
                    "message": line,
                    "raw": line,
                })
    return entries


def report_summary(entries: list[dict]):
    """High-level summary of the log file."""
    print("\n=== SUMMARY ===")
    if not entries:
        print("  No entries found.")
        return

    dated = [e for e in entries if e["ts"]]
    if dated:
        print(f"  Time range: {dated[0]['ts']} → {dated[-1]['ts']}")
    print(f"  Total lines: {len(entries)}")

    # Level counts
    levels = Counter(e["level"] for e in entries)
    print(f"  Levels: {dict(levels)}")

    # Pod instances
    pods = set((e["container"], e["pod"]) for e in entries if e["pod"] != "?")
    print(f"  Pod instances: {len(pods)}")
    for container, pod in sorted(pods):
        pod_entries = [e for e in entries if e["pod"] == pod]
        dated_pod = [e for e in pod_entries if e["ts"]]
        if dated_pod:
            print(f"    {container}/{pod}: {dated_pod[0]['ts']} → {dated_pod[-1]['ts']} ({len(pod_entries)} lines)")

    # Module breakdown
    modules = Counter(e["module"] for e in entries if e["module"] != "unknown")
    print(f"\n  Top modules:")
    for mod, count in modules.most_common(10):
        print(f"    {mod}: {count}")


def report_crashes(entries: list[dict]):
    """Analyze worker restarts and crash patterns."""
    print("\n=== CRASH / RESTART ANALYSIS ===")

    startups = [e for e in entries if "worker starting" in e["message"] or "worker_starting" in e["message"].lower()]
    print(f"  Worker startups found: {len(startups)}")
    for e in startups:
        print(f"    [{e['ts']}] [{e['pod']}] {e['message']}")

    # Look for OOM / panic / killed signals
    crash_keywords = ["panic", "OOM", "Killed", "SIGKILL", "SIGTERM", "signal", "abort"]
    crashes = [e for e in entries if any(kw.lower() in e["message"].lower() for kw in crash_keywords)]
    if crashes:
        print(f"\n  Crash signals found: {len(crashes)}")
        for e in crashes:
            print(f"    [{e['ts']}] [{e['pod']}] {e['message']}")
    else:
        print(f"\n  No explicit crash signals in logs (OOM kills are invisible to the process)")

    # Detect gaps between last log and next startup
    if len(startups) >= 2:
        print(f"\n  Gaps between restarts:")
        dated = [e for e in entries if e["ts"]]
        for i in range(1, len(startups)):
            # Find last log before this startup
            startup_ts = startups[i]["ts"]
            prev_logs = [e for e in dated if e["ts"] < startup_ts]
            if prev_logs:
                last_before = prev_logs[-1]
                gap = (startup_ts - last_before["ts"]).total_seconds()
                print(f"    Restart at {startup_ts} (pod {startups[i]['pod']})")
                print(f"      Last log before: {last_before['ts']} ({last_before['message'][:80]})")
                print(f"      Gap: {gap:.0f}s")


def report_indexing(entries: list[dict]):
    """Analyze indexing progress from completed scan logs."""
    print("\n=== INDEXING PROGRESS ===")

    # ERC20 scans
    erc20_pattern = re.compile(
        r"index_erc20_events: completed scan\s+"
        r"from=(\d+)\s+to=(\d+)\s+inserted=(\d+)\s+elapsed_ms=(\d+)\s+new_limit=(\d+)"
    )
    erc20_scans = []
    for e in entries:
        m = erc20_pattern.search(e["message"])
        if m:
            erc20_scans.append({
                "ts": e["ts"],
                "pod": e["pod"],
                "from": int(m.group(1)),
                "to": int(m.group(2)),
                "inserted": int(m.group(3)),
                "elapsed_ms": int(m.group(4)),
                "limit": int(m.group(5)),
            })

    if erc20_scans:
        print(f"\n  ERC20 Indexer:")
        print(f"    Total scans: {len(erc20_scans)}")
        print(f"    Block range: {erc20_scans[0]['from']:,} → {erc20_scans[-1]['to']:,}")
        total_blocks = erc20_scans[-1]["to"] - erc20_scans[0]["from"]
        print(f"    Total blocks scanned: {total_blocks:,}")
        total_inserted = sum(s["inserted"] for s in erc20_scans)
        print(f"    Total inserted: {total_inserted:,}")
        avg_elapsed = sum(s["elapsed_ms"] for s in erc20_scans) / len(erc20_scans)
        print(f"    Avg cycle time: {avg_elapsed:.0f}ms")
        min_elapsed = min(s["elapsed_ms"] for s in erc20_scans)
        max_elapsed = max(s["elapsed_ms"] for s in erc20_scans)
        print(f"    Cycle time range: {min_elapsed}ms → {max_elapsed}ms")

        # Throughput
        if erc20_scans[0]["ts"] and erc20_scans[-1]["ts"]:
            duration_s = (erc20_scans[-1]["ts"] - erc20_scans[0]["ts"]).total_seconds()
            if duration_s > 0:
                blocks_per_sec = total_blocks / duration_s
                print(f"    Throughput: {blocks_per_sec:.0f} blocks/sec")
                print(f"    ETA to 64.7M: {(64_700_000 - erc20_scans[-1]['to']) / blocks_per_sec / 3600:.1f} hours")

        # Adaptive limit changes
        limits = [s["limit"] for s in erc20_scans]
        limit_changes = [(i, limits[i]) for i in range(1, len(limits)) if limits[i] != limits[i - 1]]
        if limit_changes:
            print(f"    Adaptive limit changes: {len(limit_changes)}")
            for i, lim in limit_changes[-5:]:
                print(f"      Scan #{i}: → {lim}")
    else:
        print(f"\n  ERC20 Indexer: No completed scans found")

    # Safe events scans
    safe_pattern = re.compile(
        r"index_safe_events.*completed scan\s+"
        r"from=(\d+)\s+to=(\d+)\s+inserted=(\d+)\s+elapsed_ms=(\d+)"
    )
    safe_scans = []
    for e in entries:
        m = safe_pattern.search(e["message"])
        if m:
            safe_scans.append({
                "ts": e["ts"],
                "pod": e["pod"],
                "from": int(m.group(1)),
                "to": int(m.group(2)),
                "inserted": int(m.group(3)),
                "elapsed_ms": int(m.group(4)),
            })

    if safe_scans:
        print(f"\n  Safe Events Indexer:")
        print(f"    Total scans: {len(safe_scans)}")
        print(f"    Block range: {safe_scans[0]['from']:,} → {safe_scans[-1]['to']:,}")
        total_blocks = safe_scans[-1]["to"] - safe_scans[0]["from"]
        print(f"    Total blocks scanned: {total_blocks:,}")
        total_inserted = sum(s["inserted"] for s in safe_scans)
        print(f"    Total inserted: {total_inserted:,}")
    else:
        print(f"\n  Safe Events Indexer: No completed scans found")

    # Reorg checker
    reorg_entries = [e for e in entries if "check_reorgs" in e["message"] or "reorg" in e["message"].lower()]
    if reorg_entries:
        print(f"\n  Reorg Checker:")
        print(f"    Total reorg-related logs: {len(reorg_entries)}")
        bulk = [e for e in reorg_entries if "bulk-confirmed" in e["message"]]
        if bulk:
            print(f"    Bulk-confirm events: {len(bulk)}")
            for e in bulk:
                print(f"      [{e['ts']}] {e['message'][:100]}")
        warnings = [e for e in reorg_entries if "cannot fetch" in e["message"].lower()]
        print(f"    'Cannot fetch block' warnings: {len(warnings)}")
    else:
        print(f"\n  Reorg Checker: No reorg-related logs found")

    # Sync status
    sync_entries = [e for e in entries if "check_sync_status" in e["message"]]
    if sync_entries:
        print(f"\n  Sync Status Checks: {len(sync_entries)}")
        # Extract ERC20 block progress
        erc20_sync = re.compile(r"erc20_block=(\d+)\s+current_block=(\d+)")
        for e in sync_entries[-3:]:
            m = erc20_sync.search(e["message"])
            if m:
                erc20_blk = int(m.group(1))
                current_blk = int(m.group(2))
                pct = erc20_blk / current_blk * 100
                print(f"    [{e['ts']}] ERC20: {erc20_blk:,} / {current_blk:,} ({pct:.1f}%)")


def report_errors(entries: list[dict]):
    """Detailed error analysis."""
    print("\n=== ERROR ANALYSIS ===")
    errors = [e for e in entries if e["level"] in ("ERROR", "WARN")]
    if not errors:
        print("  No errors or warnings found.")
        return

    print(f"  Total errors: {len([e for e in errors if e['level'] == 'ERROR'])}")
    print(f"  Total warnings: {len([e for e in errors if e['level'] == 'WARN'])}")

    # Group by message pattern
    patterns = Counter()
    for e in errors:
        # Normalize numbers out of message for grouping
        normalized = re.sub(r"\d+", "N", e["message"])
        # Truncate for grouping
        key = normalized[:120]
        patterns[key] += 1

    print(f"\n  Error patterns (top 10):")
    for pattern, count in patterns.most_common(10):
        print(f"    [{count}x] {pattern[:100]}")

    # Unique errors (last 10)
    print(f"\n  Last 10 errors/warnings:")
    for e in errors[-10:]:
        print(f"    [{e['ts']}] [{e['level']}] {e['message'][:120]}")


def report_locks(entries: list[dict]):
    """Analyze distributed lock activity."""
    print("\n=== LOCK ANALYSIS ===")
    lock_entries = [e for e in entries if "lock" in e["message"].lower()]
    if not lock_entries:
        print("  No lock-related logs found.")
        return

    print(f"  Total lock-related logs: {len(lock_entries)}")
    acquired = [e for e in lock_entries if "acquired" in e["message"].lower()]
    released = [e for e in lock_entries if "released" in e["message"].lower() or "dropped" in e["message"].lower()]
    failed = [e for e in lock_entries if "failed" in e["message"].lower() or "already" in e["message"].lower()]

    print(f"    Acquired: {len(acquired)}")
    print(f"    Released: {len(released)}")
    print(f"    Failed/contention: {len(failed)}")

    if failed:
        print(f"\n  Lock failures:")
        for e in failed[-10:]:
            print(f"    [{e['ts']}] {e['message'][:120]}")


def main():
    parser = argparse.ArgumentParser(description="Analyze sonic-rust worker logs")
    parser.add_argument("logfile", help="Path to parsed log file")
    parser.add_argument(
        "--report",
        choices=["summary", "crashes", "indexing", "errors", "locks", "all"],
        default="all",
        help="Report type (default: all)",
    )
    args = parser.parse_args()

    print(f"Analyzing: {args.logfile}")
    entries = parse_log_file(args.logfile)

    reports = {
        "summary": report_summary,
        "crashes": report_crashes,
        "indexing": report_indexing,
        "errors": report_errors,
        "locks": report_locks,
    }

    if args.report == "all":
        for name, func in reports.items():
            func(entries)
    else:
        reports[args.report](entries)


if __name__ == "__main__":
    main()
