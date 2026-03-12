#!/usr/bin/env python3
"""
Generate SQL to fix corrupted block timestamps in the Rust production DB.

Reads block numbers from stdin (one per line), batch-fetches real timestamps
from RPC, and outputs SQL UPDATE statements to stdout.

Usage:
  # 1. Extract corrupted block numbers from pod:
  kubectl exec worker-0 -n sonic-rust -- sh -c \
    'PGPASSWORD=... psql -h 10.73.176.184 -U postgres -d sonic_rust -t -A \
     -c "SELECT number FROM history_ethereumblock WHERE timestamp >= '"'"'2026-03-08'"'"' AND number < 70000000 ORDER BY number;"' \
    > /tmp/corrupted_blocks.txt

  # 2. Generate SQL:
  python3 gen_timestamp_fix.py < /tmp/corrupted_blocks.txt > /tmp/fix_timestamps.sql

  # 3. Apply SQL via pod:
  cat /tmp/fix_timestamps.sql | kubectl exec -i worker-0 -n sonic-rust -- sh -c \
    'PGPASSWORD=... psql -h 10.73.176.184 -U postgres -d sonic_rust'
"""
import json
import sys
import time
import urllib.request
from datetime import datetime, timezone

RPC_URL = "https://rpc.soniclabs.com"
BATCH_SIZE = 50
DELAY_BETWEEN_BATCHES = 0.3  # seconds


def fetch_block_timestamps(block_numbers: list[int]) -> dict[int, int]:
    """Batch-fetch block timestamps via eth_getBlockByNumber."""
    requests = []
    for bn in block_numbers:
        requests.append({
            "jsonrpc": "2.0",
            "method": "eth_getBlockByNumber",
            "params": [hex(bn), False],
            "id": bn,
        })

    data = json.dumps(requests).encode()
    req = urllib.request.Request(
        RPC_URL,
        data=data,
        headers={"Content-Type": "application/json"},
    )

    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            results = json.loads(resp.read())
    except Exception as e:
        print(f"-- ERROR: RPC batch failed: {e}", file=sys.stderr)
        return {}

    timestamps = {}
    for r in results:
        block_id = r.get("id")
        result = r.get("result")
        if result and result.get("timestamp"):
            ts_hex = result["timestamp"]
            ts_dec = int(ts_hex, 16)
            timestamps[block_id] = ts_dec
        else:
            print(f"-- WARN: block {block_id} returned no timestamp", file=sys.stderr)

    return timestamps


def main():
    # Read block numbers from stdin
    block_numbers = []
    for line in sys.stdin:
        line = line.strip()
        if line and line.isdigit():
            block_numbers.append(int(line))

    if not block_numbers:
        print("-- No block numbers provided", file=sys.stderr)
        sys.exit(1)

    print(f"-- Timestamp backfill for {len(block_numbers)} corrupted blocks")
    print(f"-- Generated: {datetime.now(timezone.utc).isoformat()}")
    print(f"-- RPC: {RPC_URL}")
    print()
    print("BEGIN;")
    print()

    # Create temp table for efficient batch update
    print("-- Temp table with correct timestamps")
    print("CREATE TEMP TABLE _fix_timestamps (block_number BIGINT PRIMARY KEY, correct_ts TIMESTAMPTZ);")
    print()

    total = len(block_numbers)
    fetched = 0
    errors = 0

    for i in range(0, total, BATCH_SIZE):
        batch = block_numbers[i : i + BATCH_SIZE]
        print(f"-- Batch {i // BATCH_SIZE + 1}/{(total + BATCH_SIZE - 1) // BATCH_SIZE} ({len(batch)} blocks)", file=sys.stderr)

        timestamps = fetch_block_timestamps(batch)

        for bn in batch:
            if bn in timestamps:
                ts = timestamps[bn]
                ts_iso = datetime.fromtimestamp(ts, tz=timezone.utc).strftime(
                    "%Y-%m-%d %H:%M:%S+00"
                )
                print(
                    f"INSERT INTO _fix_timestamps VALUES ({bn}, '{ts_iso}');"
                )
                fetched += 1
            else:
                print(f"-- SKIP: block {bn} - no timestamp from RPC")
                errors += 1

        if i + BATCH_SIZE < total:
            time.sleep(DELAY_BETWEEN_BATCHES)

    print()
    print(f"-- Fetched {fetched}/{total} timestamps ({errors} errors)")
    print()

    # Step 1: Update blocks
    print("-- Step 1: Fix history_ethereumblock timestamps")
    print("""UPDATE history_ethereumblock b
SET timestamp = f.correct_ts
FROM _fix_timestamps f
WHERE b.number = f.block_number
  AND b.timestamp >= '2026-03-08';""")
    print()

    # Step 2: Cascade to ERC20 transfers
    print("-- Step 2: Fix history_erc20transfer timestamps")
    print("""UPDATE history_erc20transfer t
SET timestamp = f.correct_ts
FROM _fix_timestamps f
WHERE t.block_number = f.block_number
  AND t.timestamp >= '2026-03-08';""")
    print()

    # Step 3: Cascade to ERC721 transfers
    print("-- Step 3: Fix history_erc721transfer timestamps")
    print("""UPDATE history_erc721transfer t
SET timestamp = f.correct_ts
FROM _fix_timestamps f
WHERE t.block_number = f.block_number
  AND t.timestamp >= '2026-03-08';""")
    print()

    # Step 4: Cascade to internal txs
    print("-- Step 4: Fix history_internaltx timestamps")
    print("""UPDATE history_internaltx t
SET timestamp = f.correct_ts
FROM _fix_timestamps f
WHERE t.block_number = f.block_number
  AND t.timestamp >= '2026-03-08';""")
    print()

    # Step 5: Cascade to safe relevant transactions (join via ethereum_tx)
    print("-- Step 5: Fix history_saferelevanttransaction timestamps")
    print("""UPDATE history_saferelevanttransaction srt
SET timestamp = f.correct_ts
FROM history_ethereumtx etx
JOIN _fix_timestamps f ON etx.block_id = f.block_number
WHERE srt.ethereum_tx_id = etx.tx_hash
  AND srt.timestamp >= '2026-03-08';""")
    print()

    print("-- Cleanup")
    print("DROP TABLE _fix_timestamps;")
    print()
    print("COMMIT;")
    print()
    print(f"-- Done. {fetched} block timestamps corrected.")

    print(f"\nDone: {fetched} fetched, {errors} errors", file=sys.stderr)


if __name__ == "__main__":
    main()
