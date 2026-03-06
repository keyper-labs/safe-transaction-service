#!/usr/bin/env bash
set -euo pipefail

echo "=== Applying database migrations ==="
for f in /migrations/*.sql; do
  echo "  Applying $(basename "$f") ..."
  # Migrations use CREATE TABLE IF NOT EXISTS but ALTER TABLE ADD CONSTRAINT
  # has no IF NOT EXISTS, so we tolerate "already exists" errors on re-runs.
  psql "$DATABASE_URL" -v ON_ERROR_STOP=0 -f "$f" --quiet 2>&1 | grep -v "already exists" || true
done

echo "=== Seeding Creator Testnet contracts ==="
psql "$DATABASE_URL" -f /seed/seed_creator_testnet.sql --quiet

echo "=== Seeding multisig transaction data ==="
psql "$DATABASE_URL" -f /seed/seed_multisig_data.sql --quiet

echo "=== Database ready ==="
