#!/bin/bash
# backfill_timestamps.sh — Fix corrupted block timestamps in Rust production DB
# Repairs ~6,083 blocks where fetch_block_timestamp() fell back to Utc::now()
#
# Usage (from worker pod):
#   PGPASSWORD=... psql_host=10.73.176.184 rpc_url=https://rpc.soniclabs.com bash /tmp/backfill_timestamps.sh
#
# Or dry-run:
#   DRY_RUN=1 PGPASSWORD=... psql_host=10.73.176.184 rpc_url=https://rpc.soniclabs.com bash /tmp/backfill_timestamps.sh

set -euo pipefail

DB_HOST="${psql_host:-10.73.176.184}"
DB_USER="${DB_USER:-postgres}"
DB_NAME="${DB_NAME:-sonic_rust}"
RPC_URL="${rpc_url:-https://rpc.soniclabs.com}"
DRY_RUN="${DRY_RUN:-0}"
BATCH_SIZE="${BATCH_SIZE:-50}"

psql_cmd() {
  PGPASSWORD="${PGPASSWORD}" psql -h "$DB_HOST" -U "$DB_USER" -d "$DB_NAME" -t -A "$@"
}

echo "=== Timestamp Backfill Script ==="
echo "DB: $DB_HOST / $DB_NAME"
echo "RPC: $RPC_URL"
echo "DRY_RUN: $DRY_RUN"
echo ""

# Step 1: Get all corrupted block numbers
echo "[Step 1] Fetching corrupted block numbers..."
BLOCKS=$(psql_cmd -c "SELECT number FROM history_ethereumblock WHERE timestamp >= '2026-03-08' AND number < 70000000 ORDER BY number;")
TOTAL=$(echo "$BLOCKS" | wc -l | tr -d ' ')
echo "Found $TOTAL corrupted blocks"

if [ "$TOTAL" -eq 0 ]; then
  echo "No corrupted blocks found. Nothing to do."
  exit 0
fi

# Step 2: Batch-fetch real timestamps via RPC and update DB
UPDATED=0
ERRORS=0
BATCH_BLOCKS=()

process_batch() {
  local batch=("$@")
  local batch_size=${#batch[@]}

  if [ "$batch_size" -eq 0 ]; then
    return
  fi

  # Build JSON-RPC batch request
  local requests="["
  local first=1
  for bn in "${batch[@]}"; do
    hex_bn=$(printf "0x%x" "$bn")
    if [ "$first" -eq 1 ]; then
      first=0
    else
      requests+=","
    fi
    requests+="{\"jsonrpc\":\"2.0\",\"method\":\"eth_getBlockByNumber\",\"params\":[\"$hex_bn\",false],\"id\":$bn}"
  done
  requests+="]"

  # Send batch RPC request
  local response
  response=$(curl -s -X POST -H "Content-Type: application/json" -d "$requests" "$RPC_URL" 2>/dev/null) || {
    echo "  ERROR: RPC batch request failed"
    ERRORS=$((ERRORS + batch_size))
    return
  }

  # Parse response — extract id and timestamp for each block
  # Use simple grep/sed since we may not have jq
  # Response format: [{"jsonrpc":"2.0","id":123,"result":{"timestamp":"0x...",...}},...]

  # Try jq first, fallback to manual parsing
  if command -v jq &>/dev/null; then
    echo "$response" | jq -r '.[] | "\(.id) \(.result.timestamp // "null")"' | while read -r block_id ts_hex; do
      if [ "$ts_hex" = "null" ] || [ -z "$ts_hex" ]; then
        echo "  WARN: block $block_id returned null timestamp"
        continue
      fi
      ts_dec=$((ts_hex))
      ts_iso=$(date -u -d "@$ts_dec" '+%Y-%m-%d %H:%M:%S+00' 2>/dev/null || date -u -r "$ts_dec" '+%Y-%m-%d %H:%M:%S+00' 2>/dev/null)

      if [ -z "$ts_iso" ]; then
        echo "  WARN: could not parse timestamp for block $block_id: $ts_hex"
        continue
      fi

      if [ "$DRY_RUN" = "1" ]; then
        echo "  DRY_RUN: block $block_id → $ts_iso"
      else
        psql_cmd -c "UPDATE history_ethereumblock SET timestamp = '$ts_iso' WHERE number = $block_id AND timestamp >= '2026-03-08';" >/dev/null
      fi
    done
  else
    # Manual parsing without jq — extract id:timestamp pairs
    # Split response into individual result objects
    local remaining="$response"
    for bn in "${batch[@]}"; do
      # Extract timestamp for this block number from response
      # Look for "id":BN followed by "timestamp":"0x..."
      local ts_hex
      ts_hex=$(echo "$response" | grep -o "\"id\":$bn[^}]*\"timestamp\":\"0x[0-9a-fA-F]*\"" | grep -o "\"timestamp\":\"0x[0-9a-fA-F]*\"" | head -1 | sed 's/"timestamp":"//;s/"//')

      if [ -z "$ts_hex" ]; then
        echo "  WARN: no timestamp found for block $bn in response"
        ERRORS=$((ERRORS + 1))
        continue
      fi

      local ts_dec
      ts_dec=$(printf "%d" "$ts_hex" 2>/dev/null) || {
        echo "  WARN: could not parse hex timestamp $ts_hex for block $bn"
        ERRORS=$((ERRORS + 1))
        continue
      }

      # Convert unix timestamp to ISO format
      local ts_iso
      ts_iso=$(date -u -r "$ts_dec" '+%Y-%m-%d %H:%M:%S+00' 2>/dev/null) || \
      ts_iso=$(date -u -d "@$ts_dec" '+%Y-%m-%d %H:%M:%S+00' 2>/dev/null) || {
        echo "  WARN: could not format timestamp $ts_dec for block $bn"
        ERRORS=$((ERRORS + 1))
        continue
      }

      if [ "$DRY_RUN" = "1" ]; then
        echo "  DRY_RUN: block $bn → $ts_iso (was future)"
        UPDATED=$((UPDATED + 1))
      else
        local result
        result=$(psql_cmd -c "UPDATE history_ethereumblock SET timestamp = '$ts_iso' WHERE number = $bn AND timestamp >= '2026-03-08';")
        UPDATED=$((UPDATED + 1))
      fi
    done
  fi
}

echo ""
echo "[Step 2] Fetching real timestamps from RPC and updating blocks..."

BATCH_BLOCKS=()
COUNT=0

while IFS= read -r block_num; do
  [ -z "$block_num" ] && continue
  BATCH_BLOCKS+=("$block_num")
  COUNT=$((COUNT + 1))

  if [ "${#BATCH_BLOCKS[@]}" -ge "$BATCH_SIZE" ]; then
    echo "  Processing batch... ($COUNT/$TOTAL blocks)"
    process_batch "${BATCH_BLOCKS[@]}"
    BATCH_BLOCKS=()
    # Small delay to avoid RPC rate limiting
    sleep 0.2
  fi
done <<< "$BLOCKS"

# Process remaining
if [ "${#BATCH_BLOCKS[@]}" -gt 0 ]; then
  echo "  Processing final batch... ($COUNT/$TOTAL blocks)"
  process_batch "${BATCH_BLOCKS[@]}"
fi

echo ""
echo "[Step 2 complete] Updated: $UPDATED blocks, Errors: $ERRORS"

if [ "$DRY_RUN" = "1" ]; then
  echo ""
  echo "DRY RUN — no DB changes made. Re-run without DRY_RUN=1 to apply."
  exit 0
fi

echo ""
echo "[Step 3] Cascading timestamp fix to downstream tables..."

# Update ERC20 transfers: join with corrected blocks
echo "  Updating history_erc20transfer..."
RESULT=$(psql_cmd -c "
UPDATE history_erc20transfer t
SET timestamp = b.timestamp
FROM history_ethereumblock b
WHERE t.block_number = b.number
  AND t.timestamp >= '2026-03-08'
  AND t.block_number < 70000000
  AND b.timestamp < '2026-03-08';
")
echo "  → ERC20 transfers: $RESULT"

# Update ERC721 transfers
echo "  Updating history_erc721transfer..."
RESULT=$(psql_cmd -c "
UPDATE history_erc721transfer t
SET timestamp = b.timestamp
FROM history_ethereumblock b
WHERE t.block_number = b.number
  AND t.timestamp >= '2026-03-08'
  AND t.block_number < 70000000
  AND b.timestamp < '2026-03-08';
")
echo "  → ERC721 transfers: $RESULT"

# Update internal txs
echo "  Updating history_internaltx..."
RESULT=$(psql_cmd -c "
UPDATE history_internaltx t
SET timestamp = b.timestamp
FROM history_ethereumblock b
WHERE t.block_number = b.number
  AND t.timestamp >= '2026-03-08'
  AND t.block_number < 70000000
  AND b.timestamp < '2026-03-08';
")
echo "  → Internal txs: $RESULT"

# Update safe relevant transactions — these link via ethereum_tx_id
# Need to join through history_ethereumtx → history_ethereumblock
echo "  Updating history_saferelevanttransaction..."
RESULT=$(psql_cmd -c "
UPDATE history_saferelevanttransaction srt
SET timestamp = b.timestamp
FROM history_ethereumtx etx
JOIN history_ethereumblock b ON etx.block_id = b.number
WHERE srt.ethereum_tx_id = etx.tx_hash
  AND srt.timestamp >= '2026-03-08'
  AND b.timestamp < '2026-03-08';
")
echo "  → Safe relevant txs: $RESULT"

echo ""
echo "=== Backfill complete ==="
echo ""

# Verification
echo "[Verification] Remaining corrupted rows:"
psql_cmd -c "SELECT 'ethereumblock' as tbl, COUNT(*) FROM history_ethereumblock WHERE timestamp >= '2026-03-08' AND number < 70000000;"
psql_cmd -c "SELECT 'erc20transfer' as tbl, COUNT(*) FROM history_erc20transfer WHERE timestamp >= '2026-03-08' AND block_number < 70000000;"
psql_cmd -c "SELECT 'erc721transfer' as tbl, COUNT(*) FROM history_erc721transfer WHERE timestamp >= '2026-03-08' AND block_number < 70000000;"
psql_cmd -c "SELECT 'internaltx' as tbl, COUNT(*) FROM history_internaltx WHERE timestamp >= '2026-03-08' AND block_number < 70000000;"
psql_cmd -c "SELECT 'saferelevanttx' as tbl, COUNT(*) FROM history_saferelevanttransaction WHERE timestamp >= '2026-03-08';"
