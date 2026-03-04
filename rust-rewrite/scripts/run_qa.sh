#!/usr/bin/env bash
# Run QA tests: starts Docker services, runs migrations, then executes tests.
# Make executable with: chmod +x scripts/run_qa.sh
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR/.."

echo "=== Stopping any existing QA services ==="
docker compose -f docker-compose.qa.yml down -v 2>/dev/null || true

echo "=== Starting PostgreSQL and Redis ==="
docker compose -f docker-compose.qa.yml up -d postgres redis

echo "=== Waiting for PostgreSQL to be ready ==="
until docker compose -f docker-compose.qa.yml exec -T postgres pg_isready -U postgres -d safe_tx_test 2>/dev/null; do
  echo "  waiting..."
  sleep 2
done
echo "PostgreSQL is ready."

echo "=== Running DB migrations ==="
export DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test
cargo sqlx migrate run --source migrations/ 2>&1

echo "=== Running unit tests ==="
cargo test --workspace 2>&1
echo "Unit tests: OK"

echo "=== Running integration tests ==="
DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test \
  cargo test --test '*' -- --ignored --test-threads=1 2>&1 || {
    echo "Integration tests: FAILED"
    exit 1
  }

echo ""
echo "=== All QA tests passed! ==="
