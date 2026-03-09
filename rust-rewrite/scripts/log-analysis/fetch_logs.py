#!/usr/bin/env python3
"""
Fetch logs from Loki for the sonic-rust namespace.

Usage:
    # First, port-forward Loki:
    kubectl port-forward -n monitoring svc/loki 3100:3100

    # Then fetch logs:
    python3 fetch_logs.py --hours 7 --container worker
    python3 fetch_logs.py --hours 24 --container worker --filter "ERROR|WARN|panic"
    python3 fetch_logs.py --hours 2 --all-containers
"""

import argparse
import json
import os
import re
import subprocess
import sys
import time
from datetime import datetime, timezone
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from urllib.error import URLError

LOKI_URL = os.environ.get("LOKI_URL", "http://localhost:3100")
NAMESPACE = os.environ.get("LOKI_NAMESPACE", "sonic-rust")
OUTPUT_DIR = os.path.join(os.path.dirname(__file__), "output")


def fetch_loki(query: str, start_ns: int, end_ns: int, limit: int = 5000) -> dict:
    """Query Loki's query_range endpoint."""
    params = urlencode({
        "query": query,
        "start": str(start_ns),
        "end": str(end_ns),
        "limit": str(limit),
        "direction": "forward",
    })
    url = f"{LOKI_URL}/loki/api/v1/query_range?{params}"
    try:
        req = Request(url)
        with urlopen(req, timeout=30) as resp:
            return json.loads(resp.read())
    except URLError as e:
        print(f"ERROR: Cannot connect to Loki at {LOKI_URL}")
        print(f"  Make sure port-forward is running:")
        print(f"  kubectl port-forward -n monitoring svc/loki 3100:3100")
        print(f"  Detail: {e}")
        sys.exit(1)


def strip_ansi(text: str) -> str:
    """Remove ANSI escape codes."""
    return re.sub(r"\x1b\[[0-9;]*m", "", text)


def parse_results(data: dict) -> list[tuple[int, str, str, str]]:
    """Parse Loki response into sorted list of (timestamp_ns, pod, container, line)."""
    lines = []
    for stream in data.get("data", {}).get("result", []):
        meta = stream.get("stream", {})
        pod = meta.get("pod", "unknown")
        container = meta.get("container", "unknown")
        for ts, line in stream.get("values", []):
            clean = strip_ansi(line).strip()
            if clean:
                lines.append((int(ts), pod, container, clean))
    lines.sort(key=lambda x: x[0])
    return lines


def save_raw(data: dict, filename: str):
    """Save raw Loki JSON response."""
    os.makedirs(OUTPUT_DIR, exist_ok=True)
    path = os.path.join(OUTPUT_DIR, filename)
    with open(path, "w") as f:
        json.dump(data, f, indent=2)
    print(f"  Raw JSON saved to {path}")


def save_parsed(lines: list, filename: str):
    """Save parsed log lines to a text file."""
    os.makedirs(OUTPUT_DIR, exist_ok=True)
    path = os.path.join(OUTPUT_DIR, filename)
    with open(path, "w") as f:
        for ts, pod, container, line in lines:
            t = datetime.fromtimestamp(ts / 1e9, tz=timezone.utc).strftime("%Y-%m-%d %H:%M:%S")
            short_pod = pod.rsplit("-", 1)[-1][:5] if "-" in pod else pod[:8]
            f.write(f"[{t}] [{container}/{short_pod}] {line}\n")
    print(f"  Parsed logs saved to {path} ({len(lines)} lines)")
    return path


def main():
    parser = argparse.ArgumentParser(description="Fetch logs from Loki for sonic-rust")
    parser.add_argument("--hours", type=float, default=6, help="Hours of logs to fetch (default: 6)")
    parser.add_argument("--container", type=str, default="worker", help="Container name (default: worker)")
    parser.add_argument("--all-containers", action="store_true", help="Fetch all containers")
    parser.add_argument("--filter", type=str, default=None, help="Regex filter for log lines (Loki pipeline)")
    parser.add_argument("--limit", type=int, default=5000, help="Max log lines to fetch (default: 5000)")
    parser.add_argument("--loki-url", type=str, default=None, help="Override Loki URL")
    parser.add_argument("--namespace", type=str, default=None, help="Override namespace")
    args = parser.parse_args()

    global LOKI_URL, NAMESPACE
    if args.loki_url:
        LOKI_URL = args.loki_url
    if args.namespace:
        NAMESPACE = args.namespace

    now = time.time()
    start_ns = int((now - args.hours * 3600) * 1e9)
    end_ns = int(now * 1e9)

    # Build LogQL query
    if args.all_containers:
        query = f'{{namespace="{NAMESPACE}"}}'
    else:
        query = f'{{namespace="{NAMESPACE}",container="{args.container}"}}'

    if args.filter:
        query += f' |~ "({args.filter})"'

    print(f"Fetching logs from Loki...")
    print(f"  Query: {query}")
    print(f"  Range: last {args.hours}h ({args.limit} max lines)")

    data = fetch_loki(query, start_ns, end_ns, args.limit)

    # Check response
    status = data.get("status", "unknown")
    if status != "success":
        print(f"ERROR: Loki returned status={status}")
        sys.exit(1)

    stats = data.get("data", {}).get("stats", {}).get("summary", {})
    total_returned = stats.get("totalEntriesReturned", 0)
    print(f"  Loki returned {total_returned} entries")

    # Save raw
    ts_str = datetime.now().strftime("%Y%m%d_%H%M%S")
    container_str = "all" if args.all_containers else args.container
    raw_file = f"loki_raw_{container_str}_{ts_str}.json"
    save_raw(data, raw_file)

    # Parse and save
    lines = parse_results(data)
    parsed_file = f"loki_{container_str}_{ts_str}.log"
    path = save_parsed(lines, parsed_file)

    # Print tail
    print(f"\n--- Last 30 lines ---")
    for ts, pod, container, line in lines[-30:]:
        t = datetime.fromtimestamp(ts / 1e9, tz=timezone.utc).strftime("%H:%M:%S")
        short_pod = pod.rsplit("-", 1)[-1][:5] if "-" in pod else pod[:8]
        print(f"[{t}] [{container}/{short_pod}] {line}")


if __name__ == "__main__":
    main()
