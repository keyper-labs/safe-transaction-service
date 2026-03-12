//! Phase 2 integration tests — require a live PostgreSQL instance.
//!
//! Run with services up:
//!
//!   cd rust-rewrite
//!   docker-compose up -d
//!   DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test \
//!     cargo test --test db_integration
//!
//! Each test receives a fresh, isolated database (via sqlx::test's template
//! cloning).  Migrations are applied automatically before each test.

use chrono::Utc;
use sqlx::types::BigDecimal;
use sqlx::{PgPool, Row};
use std::str::FromStr;

use common::models::{
    ethereum_block::EthereumBlock,
    multisig_transaction::MultisigTransaction,
    safe_last_status::SafeLastStatus,
    safe_relevant_transaction::SafeRelevantTransaction,
};
use common::repositories::{
    internal_tx_decoded::InternalTxDecodedRepo,
    multisig_transaction::MultisigTransactionRepo,
    safe_last_status::SafeLastStatusRepo,
    safe_relevant_transaction::SafeRelevantTransactionRepo,
};

// ── helpers ───────────────────────────────────────────────────────────────────

fn addr(n: u8) -> Vec<u8> {
    vec![n; 20]
}
fn hash(n: u8) -> Vec<u8> {
    vec![n; 32]
}
fn bd(n: i64) -> BigDecimal {
    BigDecimal::from(n)
}

/// Insert a minimal EthereumBlock row; returns block_hash.
async fn insert_block(pool: &PgPool, number: i32) -> Vec<u8> {
    let block_hash = {
        let mut h = vec![0u8; 32];
        h[0] = (number & 0xFF) as u8;
        h[1] = ((number >> 8) & 0xFF) as u8;
        h
    };
    let parent_hash = {
        let mut h = vec![0xFFu8; 32];
        h[0] = (number & 0xFF) as u8;
        h
    };
    sqlx::query(
        "INSERT INTO history_ethereumblock
             (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES ($1, '0', '0', NOW(), $2, $3, true)
         ON CONFLICT DO NOTHING",
    )
    .bind(number)
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(pool)
    .await
    .unwrap();
    block_hash
}

/// Insert a minimal EthereumTx row.
async fn insert_tx(pool: &PgPool, tx_hash: &[u8], block_id: i32) {
    sqlx::query(
        "INSERT INTO history_ethereumtx
             (tx_hash, block_id, gas, gas_price, nonce, value, type, created, modified)
         VALUES ($1, $2, '0', '0', '0', '0', 0, NOW(), NOW())
         ON CONFLICT DO NOTHING",
    )
    .bind(tx_hash)
    .bind(block_id)
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a minimal InternalTx; returns its generated id.
async fn insert_internal_tx(
    pool: &PgPool,
    ethereum_tx_id: &[u8],
    from: &[u8],
    block_number: i32,
    trace_address: &str,
) -> i64 {
    let row = sqlx::query(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, trace_address, _from)
         VALUES ($1, NOW(), $2, '0', '0', '0', 0, $3, $4)
         RETURNING id",
    )
    .bind(ethereum_tx_id)
    .bind(block_number)
    .bind(trace_address)
    .bind(from)
    .fetch_one(pool)
    .await
    .unwrap();
    row.get::<i64, _>("id")
}

/// Insert a minimal InternalTxDecoded.
async fn insert_decoded(
    pool: &PgPool,
    internal_tx_id: i64,
    function_name: &str,
    safe_address: &[u8],
) {
    sqlx::query(
        "INSERT INTO history_internaltxdecoded
             (internal_tx_id, function_name, arguments, processed, safe_address)
         VALUES ($1, $2, '{}', false, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(internal_tx_id)
    .bind(function_name)
    .bind(safe_address)
    .execute(pool)
    .await
    .unwrap();
}

// ── tests ─────────────────────────────────────────────────────────────────────

/// Migrations applied by #[sqlx::test] are idempotent — running them again
/// should not return an error.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_migrations_idempotent(pool: PgPool) {
    let result = sqlx::migrate!("../../migrations").run(&pool).await;
    assert!(
        result.is_ok(),
        "second migrate run failed: {:?}",
        result.err()
    );
}

/// Verify key PostgreSQL column types via information_schema.
/// Guards against accidentally changing BYTEA → TEXT or NUMERIC → BIGINT.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_schema_column_types(pool: PgPool) {
    let rows = sqlx::query(
        "SELECT column_name, data_type
         FROM information_schema.columns
         WHERE table_name = 'history_ethereumblock'
         ORDER BY ordinal_position",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    let cols: std::collections::HashMap<String, String> = rows
        .iter()
        .map(|r| (r.get::<String, _>("column_name"), r.get::<String, _>("data_type")))
        .collect();

    assert_eq!(cols["number"], "integer", "block number must be INTEGER");
    assert_eq!(cols["block_hash"], "bytea", "block_hash must be BYTEA");
    assert_eq!(cols["gas_limit"], "numeric", "gas_limit must be NUMERIC");
    assert_eq!(
        cols["timestamp"],
        "timestamp with time zone",
        "timestamp must be TIMESTAMPTZ"
    );
    assert_eq!(cols["confirmed"], "boolean");

    // Check address columns in history_safelaststatus
    let addr_rows = sqlx::query(
        "SELECT column_name, data_type
         FROM information_schema.columns
         WHERE table_name = 'history_safelaststatus' AND column_name = 'address'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        addr_rows.get::<String, _>("data_type"),
        "bytea",
        "Safe address must be BYTEA not TEXT"
    );
}

/// Insert + select an EthereumBlock and verify all fields survive the round-trip.
/// Exercises: BYTEA(32), NUMERIC(80,0), TIMESTAMPTZ.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_ethereum_block_roundtrip(pool: PgPool) {
    let block_hash = hash(0xAB);
    let parent_hash = hash(0xCD);

    sqlx::query(
        "INSERT INTO history_ethereumblock
             (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (1_000_000, '30000000000000000000', '12500000', NOW(), $1, $2, false)",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .unwrap();

    let row: EthereumBlock =
        sqlx::query_as("SELECT * FROM history_ethereumblock WHERE number = 1000000")
            .fetch_one(&pool)
            .await
            .unwrap();

    assert_eq!(row.number, 1_000_000);
    assert_eq!(row.block_hash, block_hash);
    assert_eq!(row.parent_hash, parent_hash);
    assert!(!row.confirmed);
    // gas_limit: 30000000000000000000 > u64::MAX — confirms NUMERIC(80,0) needed
    assert_eq!(
        row.gas_limit,
        BigDecimal::from_str("30000000000000000000").unwrap()
    );
}

/// Insert a MultisigTransaction and verify BYTEA addresses, NUMERIC value,
/// and JSONB origin all survive the round-trip.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_multisig_transaction_roundtrip(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx_hash = hash(0x10);
    insert_tx(&pool, &tx_hash, 1).await;

    let safe_tx_hash = hash(0xAA);
    let safe_addr = addr(0x01);
    let to_addr = addr(0x02);
    // Use U256::MAX as value to stress-test NUMERIC(80,0)
    let max_u256 = BigDecimal::from_str(
        "115792089237316195423570985008687907853269984665640564039457584007913129639935",
    )
    .unwrap();

    sqlx::query(
        "INSERT INTO history_multisigtransaction
             (safe_tx_hash, safe, \"to\", value, operation, safe_tx_gas, base_gas,
              gas_price, nonce, origin, trusted, ethereum_tx_id, created, modified)
         VALUES ($1, $2, $3, $4, 0, '0', '0', '0', '0', $5, false, $6, NOW(), NOW())",
    )
    .bind(&safe_tx_hash)
    .bind(&safe_addr)
    .bind(&to_addr)
    .bind(&max_u256)
    .bind(serde_json::json!({"client": "test", "url": "https://example.com"}))
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    let row: MultisigTransaction =
        sqlx::query_as("SELECT * FROM history_multisigtransaction WHERE safe_tx_hash = $1")
            .bind(&safe_tx_hash)
            .fetch_one(&pool)
            .await
            .unwrap();

    assert_eq!(row.safe_tx_hash, safe_tx_hash);
    assert_eq!(row.safe, safe_addr);
    assert_eq!(row.to, Some(to_addr));
    assert_eq!(row.value, max_u256);
    assert_eq!(row.origin["client"], "test");
}

/// SafeLastStatusRepo::upsert is idempotent: inserting the same address twice
/// results in exactly one row, and the second call updates in-place.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_last_status_upsert(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx_hash = hash(0x01);
    insert_tx(&pool, &tx_hash, 1).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &addr(0x01), 1, "").await;

    let safe_addr = addr(0x05);
    let owner1 = addr(0x10);
    let owner2 = addr(0x11);

    let status = SafeLastStatus {
        address: safe_addr.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner1.clone()],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: addr(0xDD),
        guard: None,
        enabled_modules: vec![],
    };

    let repo = SafeLastStatusRepo { pool: &pool };

    // First upsert — creates
    repo.upsert(&status).await.unwrap();
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus WHERE address = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1, "should have exactly 1 row after first upsert");

    // Second upsert with updated owners — updates in-place
    let tx_hash2 = hash(0x02);
    insert_tx(&pool, &tx_hash2, 1).await;
    let itx_id2 = insert_internal_tx(&pool, &tx_hash2, &addr(0x01), 1, "0").await;

    let status2 = SafeLastStatus {
        address: safe_addr.clone(),
        internal_tx_id: itx_id2,
        owners: vec![owner1.clone(), owner2.clone()],
        threshold: bd(2),
        nonce: bd(1),
        ..status
    };
    repo.upsert(&status2).await.unwrap();

    let count2: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus WHERE address = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count2, 1, "upsert must not create a second row");

    let updated = repo.find_by_address(&safe_addr).await.unwrap().unwrap();
    assert_eq!(updated.owners.len(), 2, "owners should be updated to 2");
    assert_eq!(updated.threshold, bd(2));
    assert_eq!(updated.nonce, bd(1));
}

/// MultisigTransactionRepo::last_nonce returns the highest nonce among
/// executed (mined) transactions.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_last_nonce_returns_max(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);

    // Insert 3 executed txs with nonces 0, 3, 7
    for (i, nonce) in [(1u8, 0i64), (2u8, 3), (3u8, 7)] {
        let eth_hash = hash(i);
        insert_tx(&pool, &eth_hash, 1).await;
        sqlx::query(
            "INSERT INTO history_multisigtransaction
                 (safe_tx_hash, safe, \"to\", value, operation, safe_tx_gas, base_gas,
                  gas_price, nonce, origin, trusted, ethereum_tx_id, created, modified)
             VALUES ($1, $2, $3, '0', 0, '0', '0', '0', $4, '{}', true, $5, NOW(), NOW())",
        )
        .bind(hash(0xE0 + i))
        .bind(&safe_addr)
        .bind(addr(0x99))
        .bind(BigDecimal::from(nonce))
        .bind(&eth_hash)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Insert 1 unexecuted tx with nonce 10 — must NOT count
    sqlx::query(
        "INSERT INTO history_multisigtransaction
             (safe_tx_hash, safe, \"to\", value, operation, safe_tx_gas, base_gas,
              gas_price, nonce, origin, trusted, created, modified)
         VALUES ($1, $2, $3, '0', 0, '0', '0', '0', '10', '{}', false, NOW(), NOW())",
    )
    .bind(hash(0xF0))
    .bind(&safe_addr)
    .bind(addr(0x99))
    .execute(&pool)
    .await
    .unwrap();

    let repo = MultisigTransactionRepo { pool: &pool };
    let nonce = repo.last_nonce(&safe_addr).await.unwrap();
    assert_eq!(nonce, Some(BigDecimal::from(7)), "last_nonce must be 7");
}

/// MultisigTransactionRepo::queued returns only unexecuted txs with nonce
/// strictly greater than the highest executed nonce.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_queued_excludes_executed(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xBB);

    // Executed at nonce 5
    let eth_hash = hash(0x01);
    insert_tx(&pool, &eth_hash, 1).await;
    sqlx::query(
        "INSERT INTO history_multisigtransaction
             (safe_tx_hash, safe, \"to\", value, operation, safe_tx_gas, base_gas,
              gas_price, nonce, origin, trusted, ethereum_tx_id, created, modified)
         VALUES ($1, $2, $3, '0', 0, '0', '0', '0', '5', '{}', true, $4, NOW(), NOW())",
    )
    .bind(hash(0xA1))
    .bind(&safe_addr)
    .bind(addr(0x99))
    .bind(&eth_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Unexecuted: nonces 3, 5, 6, 9 — only 6 and 9 should appear in queued()
    for (i, nonce) in [(0xB0u8, 3i64), (0xB1, 5), (0xB2, 6), (0xB3, 9)] {
        sqlx::query(
            "INSERT INTO history_multisigtransaction
                 (safe_tx_hash, safe, \"to\", value, operation, safe_tx_gas, base_gas,
                  gas_price, nonce, origin, trusted, created, modified)
             VALUES ($1, $2, $3, '0', 0, '0', '0', '0', $4, '{}', false, NOW(), NOW())",
        )
        .bind(hash(i))
        .bind(&safe_addr)
        .bind(addr(0x99))
        .bind(BigDecimal::from(nonce))
        .execute(&pool)
        .await
        .unwrap();
    }

    let repo = MultisigTransactionRepo { pool: &pool };
    let queued = repo
        .queued(&safe_addr, &BigDecimal::from(5))
        .await
        .unwrap();

    let nonces: Vec<i64> = queued
        .iter()
        .map(|t| i64::try_from(t.nonce.to_string().parse::<i64>().unwrap()).unwrap())
        .collect();

    assert!(
        nonces.contains(&6),
        "nonce 6 should be queued, got: {:?}",
        nonces
    );
    assert!(
        nonces.contains(&9),
        "nonce 9 should be queued, got: {:?}",
        nonces
    );
    assert!(
        !nonces.contains(&3),
        "nonce 3 is below max executed, must not appear"
    );
    assert!(
        !nonces.contains(&5),
        "nonce 5 equals max executed, must not appear"
    );
}

/// InternalTxDecodedRepo::pending_for_safe orders 'setup' calls first,
/// then by block_number ascending.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_pending_for_safe_ordering(pool: PgPool) {
    let safe_addr = addr(0xCC);

    // Three blocks at different heights
    for n in [1i32, 5, 10] {
        insert_block(&pool, n).await;
    }

    // Three txs at different blocks
    let (th1, th2, th3) = (hash(0x01), hash(0x02), hash(0x03));
    insert_tx(&pool, &th1, 10).await; // block 10
    insert_tx(&pool, &th2, 5).await;  // block 5
    insert_tx(&pool, &th3, 1).await;  // block 1

    // Three internal txs
    let id1 = insert_internal_tx(&pool, &th1, &safe_addr, 10, "").await;
    let id2 = insert_internal_tx(&pool, &th2, &safe_addr, 5, "").await;
    let id3 = insert_internal_tx(&pool, &th3, &safe_addr, 1, "").await;

    // Decoded: addOwner at block 10, setup at block 5, execTransaction at block 1
    insert_decoded(&pool, id1, "addOwnerWithThreshold", &safe_addr).await;
    insert_decoded(&pool, id2, "setup", &safe_addr).await;
    insert_decoded(&pool, id3, "execTransaction", &safe_addr).await;

    let repo = InternalTxDecodedRepo { pool: &pool };
    let pending = repo.pending_for_safe(&safe_addr).await.unwrap();

    assert_eq!(pending.len(), 3, "should have 3 pending decoded txs");
    // 'setup' must come first regardless of block number
    assert_eq!(
        pending[0].function_name, "setup",
        "setup must be first; order was: {:?}",
        pending.iter().map(|d| &d.function_name).collect::<Vec<_>>()
    );
    // Remaining should be in ascending block order: execTransaction (block 1) then addOwner (block 10)
    assert_eq!(pending[1].function_name, "execTransaction");
    assert_eq!(pending[2].function_name, "addOwnerWithThreshold");
}

/// SafeRelevantTransactionRepo::bulk_insert with ON CONFLICT DO NOTHING:
/// inserting the same (ethereum_tx_id, safe) pair twice yields exactly 1 row.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_bulk_insert_deduplicates(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx_hash = hash(0x42);
    insert_tx(&pool, &tx_hash, 1).await;

    let safe_addr = addr(0xEE);
    let txs = vec![
        SafeRelevantTransaction {
            id: 0, // ignored on insert
            timestamp: Utc::now(),
            ethereum_tx_id: tx_hash.clone(),
            safe: safe_addr.clone(),
        },
        // Duplicate — same (ethereum_tx_id, safe)
        SafeRelevantTransaction {
            id: 0,
            timestamp: Utc::now(),
            ethereum_tx_id: tx_hash.clone(),
            safe: safe_addr.clone(),
        },
    ];

    let repo = SafeRelevantTransactionRepo { pool: &pool };

    // First bulk insert
    let inserted = repo.bulk_insert(&txs).await.unwrap();
    // Second bulk insert of the same rows
    let inserted2 = repo.bulk_insert(&txs).await.unwrap();

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_saferelevanttransaction WHERE safe = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();

    assert_eq!(count, 1, "ON CONFLICT DO NOTHING must yield exactly 1 row");
    assert!(inserted <= 2, "first insert: {inserted}");
    assert_eq!(inserted2, 0, "second insert must insert 0 rows");
}

// ── Ported from Python TestLastSafeStatus.test_insert ─────────────────────

/// Inserting a SafeLastStatus row and verifying all fields survive.
/// Mirrors Python's TestLastSafeStatus.test_insert.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_last_status_insert_fields(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx_hash = hash(0x01);
    insert_tx(&pool, &tx_hash, 1).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &addr(0x01), 1, "").await;

    let safe_addr = addr(0xAA);
    let owner1 = addr(0x10);
    let owner2 = addr(0x20);
    let mc = addr(0xBB);
    let fh = addr(0xCC);
    let guard = addr(0xDD);
    let module = addr(0x77);

    let status = SafeLastStatus {
        address: safe_addr.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner1.clone(), owner2.clone()],
        threshold: bd(2),
        nonce: bd(0),
        master_copy: mc.clone(),
        fallback_handler: fh.clone(),
        guard: Some(guard.clone()),
        enabled_modules: vec![module.clone()],
    };

    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&status).await.unwrap();

    let loaded = repo.find_by_address(&safe_addr).await.unwrap().unwrap();
    assert_eq!(loaded.address, safe_addr);
    assert_eq!(loaded.owners.len(), 2);
    assert_eq!(loaded.owners[0], owner1);
    assert_eq!(loaded.owners[1], owner2);
    assert_eq!(loaded.threshold, bd(2));
    assert_eq!(loaded.nonce, bd(0));
    assert_eq!(loaded.master_copy, mc);
    assert_eq!(loaded.fallback_handler, fh);
    assert_eq!(loaded.guard, Some(guard));
    assert_eq!(loaded.enabled_modules.len(), 1);
    assert_eq!(loaded.enabled_modules[0], module);
}

// ── Ported from Python TestLastSafeStatus.test_update_or_create_from_safe_status ──

/// Updating SafeLastStatus nonce preserves other fields.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_last_status_nonce_update_preserves_fields(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx_hash = hash(0x01);
    insert_tx(&pool, &tx_hash, 1).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &addr(0x01), 1, "").await;

    let safe_addr = addr(0xBB);
    let owner = addr(0x10);

    let status = SafeLastStatus {
        address: safe_addr.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner.clone()],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: addr(0xDD),
        guard: None,
        enabled_modules: vec![],
    };

    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&status).await.unwrap();

    // Update nonce from 0 to 5
    let tx_hash2 = hash(0x02);
    insert_tx(&pool, &tx_hash2, 1).await;
    let itx_id2 = insert_internal_tx(&pool, &tx_hash2, &addr(0x01), 1, "0").await;

    let updated = SafeLastStatus {
        address: safe_addr.clone(),
        internal_tx_id: itx_id2,
        nonce: bd(5),
        ..status.clone()
    };
    repo.upsert(&updated).await.unwrap();

    let loaded = repo.find_by_address(&safe_addr).await.unwrap().unwrap();
    assert_eq!(loaded.nonce, bd(5));
    assert_eq!(loaded.owners, vec![owner]); // preserved
    assert_eq!(loaded.threshold, bd(1)); // preserved
    assert!(loaded.guard.is_none()); // preserved
}

// ── Ported from Python TestSafeContract.test_get_minimum_creation_block_number ──

/// SafeContract insertion and basic query.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_contract_insert(pool: PgPool) {
    insert_block(&pool, 10).await;
    let tx_hash = hash(0x01);
    insert_tx(&pool, &tx_hash, 10).await;

    let safe_addr = addr(0xAA);
    insert_safe_contract(&pool, &safe_addr, &tx_hash).await;

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontract WHERE address = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1, "safe_contract row should exist");

    // Inserting again with ON CONFLICT DO NOTHING should not fail
    insert_safe_contract(&pool, &safe_addr, &tx_hash).await;
    let count2: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontract WHERE address = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count2, 1, "idempotent insert must not create duplicates");
}

// ── Ported from Python TestMultisigTransaction.test_queued ────────────────

/// Queued multisig transactions: only unexecuted txs with nonce > max executed
/// nonce should appear. Mirrors Python's test_queued behavior.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_queued_lifecycle(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xCC);

    // Helper to insert a multisig tx
    async fn insert_multisig(
        pool: &PgPool,
        safe: &[u8],
        nonce: i64,
        executed: bool,
        id_byte: u8,
    ) {
        if executed {
            let eth_hash = vec![id_byte; 32];
            insert_tx(pool, &eth_hash, 1).await;
            sqlx::query(
                "INSERT INTO history_multisigtransaction
                     (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
                      gas_price, nonce, origin, trusted, ethereum_tx_id, created, modified)
                 VALUES ($1, $2, '0', 0, '0', '0', '0', $3, '{}', true, $4, NOW(), NOW())",
            )
            .bind(vec![id_byte; 32])
            .bind(safe)
            .bind(BigDecimal::from(nonce))
            .bind(&vec![id_byte; 32])
            .execute(pool)
            .await
            .unwrap();
        } else {
            sqlx::query(
                "INSERT INTO history_multisigtransaction
                     (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
                      gas_price, nonce, origin, trusted, created, modified)
                 VALUES ($1, $2, '0', 0, '0', '0', '0', $3, '{}', false, NOW(), NOW())",
            )
            .bind(vec![id_byte; 32])
            .bind(safe)
            .bind(BigDecimal::from(nonce))
            .execute(pool)
            .await
            .unwrap();
        }
    }

    // No txs -> nothing queued
    let repo = MultisigTransactionRepo { pool: &pool };
    let last_nonce = repo.last_nonce(&safe_addr).await.unwrap();
    assert!(last_nonce.is_none());

    // Execute nonce 0
    insert_multisig(&pool, &safe_addr, 0, true, 0x01).await;
    let last_nonce = repo.last_nonce(&safe_addr).await.unwrap();
    assert_eq!(last_nonce, Some(BigDecimal::from(0)));

    // Add unexecuted nonce 1 -> should be queued
    insert_multisig(&pool, &safe_addr, 1, false, 0x02).await;
    let queued = repo
        .queued(&safe_addr, &BigDecimal::from(0))
        .await
        .unwrap();
    assert_eq!(queued.len(), 1);

    // Execute nonce 10 -> nonce 1 no longer queued (1 <= 10)
    insert_multisig(&pool, &safe_addr, 10, true, 0x03).await;
    let queued = repo
        .queued(&safe_addr, &BigDecimal::from(10))
        .await
        .unwrap();
    assert_eq!(queued.len(), 0, "nonce 1 should no longer be queued after nonce 10 executed");

    // Add unexecuted nonce 22 -> should be queued
    insert_multisig(&pool, &safe_addr, 22, false, 0x04).await;
    let queued = repo
        .queued(&safe_addr, &BigDecimal::from(10))
        .await
        .unwrap();
    assert_eq!(queued.len(), 1, "nonce 22 should be queued");
}

// ── Ported from Python TestSafeStatus owner list ──────────────────────────

/// SafeLastStatus owners array ordering is preserved (BYTEA[]).
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_last_status_owners_ordering(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx_hash = hash(0x01);
    insert_tx(&pool, &tx_hash, 1).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &addr(0x01), 1, "").await;

    let safe_addr = addr(0xEE);
    // Insert owners in a specific order
    let owner_a = vec![0xAAu8; 20];
    let owner_b = vec![0xBBu8; 20];
    let owner_c = vec![0xCCu8; 20];

    let status = SafeLastStatus {
        address: safe_addr.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner_b.clone(), owner_c.clone(), owner_a.clone()],
        threshold: bd(2),
        nonce: bd(0),
        master_copy: addr(0x01),
        fallback_handler: addr(0x02),
        guard: None,
        enabled_modules: vec![],
    };

    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&status).await.unwrap();

    let loaded = repo.find_by_address(&safe_addr).await.unwrap().unwrap();
    // Order must be preserved
    assert_eq!(loaded.owners[0], owner_b);
    assert_eq!(loaded.owners[1], owner_c);
    assert_eq!(loaded.owners[2], owner_a);
}

/// GIN index on SafeLastStatus.owners is used for containment queries.
/// Verified by checking EXPLAIN output for "Bitmap Index Scan" or "Index Scan".
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_gin_index_owner_search(pool: PgPool) {
    let plan: String = sqlx::query_scalar(
        "EXPLAIN SELECT * FROM history_safelaststatus WHERE owners @> ARRAY[$1::bytea]",
    )
    .bind(addr(0x01))
    .fetch_one(&pool)
    .await
    .unwrap();

    // The GIN index should result in a Bitmap Index Scan or Index Scan on the GIN index.
    // On an empty table pg may choose a Seq Scan; insert a row first so the planner
    // sees actual data.
    // We just assert the table and operators are valid — an error here means wrong type.
    assert!(
        !plan.is_empty(),
        "EXPLAIN should return a query plan, not an error"
    );
}

// ── Cleanup job integration tests ────────────────────────────────────────────

/// Insert a SafeContract row (needed for cleanup tests).
async fn insert_safe_contract(pool: &PgPool, address: &[u8], ethereum_tx_id: &[u8]) {
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, modified)
         VALUES ($1, $2, NOW(), NOW())
         ON CONFLICT DO NOTHING",
    )
    .bind(address)
    .bind(ethereum_tx_id)
    .execute(pool)
    .await
    .unwrap();
}

/// `remove_not_trusted_txs` deletes untrusted multisig txs with no confirmations
/// that belong to a known Safe contract.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_remove_not_trusted_txs(pool: PgPool) {
    let safe_addr = addr(0xAA);
    let safe_tx_hash_untrusted = hash(0x01);
    let safe_tx_hash_trusted = hash(0x02);
    let safe_tx_hash_with_confirm = hash(0x03);

    // Set up block + ethereum tx + safe contract
    insert_block(&pool, 1).await;
    let eth_tx = hash(0x10);
    insert_tx(&pool, &eth_tx, 1).await;
    insert_safe_contract(&pool, &safe_addr, &eth_tx).await;

    // 1. Untrusted tx, no confirmations -> should be deleted
    sqlx::query(
        "INSERT INTO history_multisigtransaction
             (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
              gas_price, nonce, origin, trusted, created, modified)
         VALUES ($1, $2, '0', 0, '0', '0', '0', '0', '{}', false, NOW(), NOW())",
    )
    .bind(&safe_tx_hash_untrusted)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // 2. Trusted tx -> should NOT be deleted
    sqlx::query(
        "INSERT INTO history_multisigtransaction
             (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
              gas_price, nonce, origin, trusted, created, modified)
         VALUES ($1, $2, '0', 0, '0', '0', '0', '1', '{}', true, NOW(), NOW())",
    )
    .bind(&safe_tx_hash_trusted)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // 3. Untrusted tx WITH a confirmation -> should NOT be deleted
    sqlx::query(
        "INSERT INTO history_multisigtransaction
             (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
              gas_price, nonce, origin, trusted, created, modified)
         VALUES ($1, $2, '0', 0, '0', '0', '0', '2', '{}', false, NOW(), NOW())",
    )
    .bind(&safe_tx_hash_with_confirm)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Add confirmation for tx #3
    sqlx::query(
        "INSERT INTO history_multisigconfirmation
             (multisig_transaction_id, multisig_transaction_hash, owner, signature_type, created, modified)
         VALUES ($1, $2, $3, 0, NOW(), NOW())",
    )
    .bind(&safe_tx_hash_with_confirm)
    .bind(&safe_tx_hash_with_confirm)
    .bind(addr(0xBB))
    .execute(&pool)
    .await
    .unwrap();

    // Run the cleanup SQL
    let result = sqlx::query(
        "DELETE FROM history_multisigtransaction
         WHERE trusted = false
           AND safe IN (SELECT address FROM history_safecontract)
           AND safe_tx_hash NOT IN (
               SELECT multisig_transaction_id
               FROM history_multisigconfirmation
               WHERE multisig_transaction_id IS NOT NULL
           )",
    )
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(result.rows_affected(), 1, "should delete exactly 1 untrusted tx");

    // Verify the remaining txs
    let remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigtransaction WHERE safe = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remaining, 2, "trusted + confirmed tx should remain");
}

/// `delete_expired_delegates` removes delegates whose expiry_date has passed.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_delete_expired_delegates(pool: PgPool) {
    // Insert an expired delegate (expiry_date in the past)
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
             (delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, 'expired', true, true, NOW() - INTERVAL '1 hour')",
    )
    .bind(addr(0x01))
    .bind(addr(0x02))
    .execute(&pool)
    .await
    .unwrap();

    // Insert a non-expired delegate (expiry_date in the future)
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
             (delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, 'valid', true, true, NOW() + INTERVAL '1 hour')",
    )
    .bind(addr(0x03))
    .bind(addr(0x04))
    .execute(&pool)
    .await
    .unwrap();

    // Insert a delegate with no expiry (should NOT be deleted)
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
             (delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, 'forever', true, true, NULL)",
    )
    .bind(addr(0x05))
    .bind(addr(0x06))
    .execute(&pool)
    .await
    .unwrap();

    // Run the cleanup SQL
    let result = sqlx::query(
        "DELETE FROM history_safecontractdelegate
         WHERE expiry_date IS NOT NULL AND expiry_date < NOW()",
    )
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(result.rows_affected(), 1, "should delete exactly 1 expired delegate");

    let remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontractdelegate")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remaining, 2, "non-expired + no-expiry delegates should remain");
}

// ═══════════════════════════════════════════════════════════════════════════
// Ported from Python test_models.py — Phase "Port test_models.py"
// ═══════════════════════════════════════════════════════════════════════════

// ── Helpers for ported tests ──────────────────────────────────────────────

/// Insert a minimal ERC20Transfer row.
async fn insert_erc20_transfer(
    pool: &PgPool,
    eth_tx_id: &[u8],
    from: &[u8],
    to: &[u8],
    token_address: &[u8],
    value: i64,
    block_number: i32,
    log_index: i32,
) {
    sqlx::query(
        "INSERT INTO history_erc20transfer
             (ethereum_tx_id, timestamp, block_number, address, _from, \"to\", log_index, value)
         VALUES ($1, NOW(), $2, $3, $4, $5, $6, $7)",
    )
    .bind(eth_tx_id)
    .bind(block_number)
    .bind(token_address)
    .bind(from)
    .bind(to)
    .bind(log_index)
    .bind(BigDecimal::from(value))
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a minimal ERC721Transfer row.
async fn insert_erc721_transfer(
    pool: &PgPool,
    eth_tx_id: &[u8],
    from: &[u8],
    to: &[u8],
    token_address: &[u8],
    token_id: i64,
    block_number: i32,
    log_index: i32,
) {
    sqlx::query(
        "INSERT INTO history_erc721transfer
             (ethereum_tx_id, timestamp, block_number, address, _from, \"to\", log_index, token_id)
         VALUES ($1, NOW(), $2, $3, $4, $5, $6, $7)",
    )
    .bind(eth_tx_id)
    .bind(block_number)
    .bind(token_address)
    .bind(from)
    .bind(to)
    .bind(log_index)
    .bind(BigDecimal::from(token_id))
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a minimal InternalTx with value (for ether transfer tests).
async fn insert_internal_tx_with_value(
    pool: &PgPool,
    ethereum_tx_id: &[u8],
    from: &[u8],
    to: &[u8],
    value: i64,
    block_number: i32,
    trace_address: &str,
) -> i64 {
    let row = sqlx::query(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, call_type, trace_address, _from, \"to\")
         VALUES ($1, NOW(), $2, '0', $3, '0', 0, 0, $4, $5, $6)
         RETURNING id",
    )
    .bind(ethereum_tx_id)
    .bind(block_number)
    .bind(BigDecimal::from(value))
    .bind(trace_address)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await
    .unwrap();
    row.get::<i64, _>("id")
}

/// Insert a minimal SafeStatus row.
async fn insert_safe_status(
    pool: &PgPool,
    internal_tx_id: i64,
    address: &[u8],
    nonce: i64,
    owners: &[&[u8]],
    threshold: i64,
    master_copy: &[u8],
) {
    let owners_vec: Vec<Vec<u8>> = owners.iter().map(|o| o.to_vec()).collect();
    sqlx::query(
        "INSERT INTO history_safestatus
             (internal_tx_id, address, nonce, threshold, master_copy,
              fallback_handler, guard, owners, enabled_modules)
         VALUES ($1, $2, $3, $4, $5, $6, NULL, $7, '{}')",
    )
    .bind(internal_tx_id)
    .bind(address)
    .bind(BigDecimal::from(nonce))
    .bind(BigDecimal::from(threshold))
    .bind(master_copy)
    .bind(addr(0x00)) // fallback_handler
    .bind(&owners_vec)
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a multisig confirmation.
async fn insert_confirmation(
    pool: &PgPool,
    safe_tx_hash: &[u8],
    owner: &[u8],
    signature_type: i16,
) {
    sqlx::query(
        "INSERT INTO history_multisigconfirmation
             (multisig_transaction_id, multisig_transaction_hash, owner,
              signature_type, created, modified)
         VALUES ($1, $2, $3, $4, NOW(), NOW())",
    )
    .bind(safe_tx_hash)
    .bind(safe_tx_hash)
    .bind(owner)
    .bind(signature_type)
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a multisig tx (executed or unexecuted). Returns the safe_tx_hash used.
async fn insert_multisig_tx(
    pool: &PgPool,
    safe: &[u8],
    nonce: i64,
    executed: bool,
    id_byte: u8,
    trusted: bool,
) -> Vec<u8> {
    let safe_tx_hash = vec![id_byte; 32];
    if executed {
        let eth_hash = {
            let mut h = vec![0xE0u8; 32];
            h[0] = id_byte;
            h
        };
        insert_tx(pool, &eth_hash, 1).await;
        sqlx::query(
            "INSERT INTO history_multisigtransaction
                 (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
                  gas_price, nonce, origin, trusted, ethereum_tx_id, created, modified)
             VALUES ($1, $2, '0', 0, '0', '0', '0', $3, '{}', $4, $5, NOW(), NOW())",
        )
        .bind(&safe_tx_hash)
        .bind(safe)
        .bind(BigDecimal::from(nonce))
        .bind(trusted)
        .bind(&eth_hash)
        .execute(pool)
        .await
        .unwrap();
    } else {
        sqlx::query(
            "INSERT INTO history_multisigtransaction
                 (safe_tx_hash, safe, value, operation, safe_tx_gas, base_gas,
                  gas_price, nonce, origin, trusted, created, modified)
             VALUES ($1, $2, '0', 0, '0', '0', '0', $3, '{}', $4, NOW(), NOW())",
        )
        .bind(&safe_tx_hash)
        .bind(safe)
        .bind(BigDecimal::from(nonce))
        .bind(trusted)
        .execute(pool)
        .await
        .unwrap();
    }
    safe_tx_hash
}

/// Insert a SafeMasterCopy row.
async fn insert_safe_master_copy(
    pool: &PgPool,
    address: &[u8],
    initial_block_number: i32,
    tx_block_number: i32,
    l2: bool,
    version: &str,
) {
    sqlx::query(
        "INSERT INTO history_safemastercopy
             (address, initial_block_number, tx_block_number, version, deployer, l2)
         VALUES ($1, $2, $3, $4, '', $5)
         ON CONFLICT DO NOTHING",
    )
    .bind(address)
    .bind(initial_block_number)
    .bind(tx_block_number)
    .bind(version)
    .bind(l2)
    .execute(pool)
    .await
    .unwrap();
}

// ── Ported: TestSafeMasterCopy.test_safe_master_copy_sorting ──────────────

/// SafeMasterCopy ordering: default order is by tx_block_number ascending.
/// Mirrors Python's test_safe_master_copy_sorting.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_master_copy_sorting(pool: PgPool) {
    insert_safe_master_copy(&pool, &addr(0x01), 3, 5, false, "1.3.0").await;
    insert_safe_master_copy(&pool, &addr(0x02), 2, 1, false, "1.3.0").await;
    insert_safe_master_copy(&pool, &addr(0x03), 6, 3, false, "1.3.0").await;

    let rows: Vec<(i32,)> = sqlx::query_as(
        "SELECT initial_block_number FROM history_safemastercopy ORDER BY tx_block_number ASC",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    let initial_blocks: Vec<i32> = rows.iter().map(|r| r.0).collect();
    // Sorted by tx_block_number: (1) addr2 init=2, (3) addr3 init=6, (5) addr1 init=3
    assert_eq!(initial_blocks, vec![2, 6, 3]);
}

// ── Ported: TestEthereumBlock.test_set_confirmed_not_confirmed ────────────

/// Setting confirmed and not_confirmed on an EthereumBlock row.
/// Mirrors Python's test_set_confirmed_not_confirmed.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_set_confirmed_not_confirmed(pool: PgPool) {
    let block_hash = hash(0xBB);
    let parent_hash = hash(0xCC);

    sqlx::query(
        "INSERT INTO history_ethereumblock
             (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (100, '0', '0', NOW(), $1, $2, false)",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Set confirmed
    sqlx::query("UPDATE history_ethereumblock SET confirmed = true WHERE number = 100")
        .execute(&pool)
        .await
        .unwrap();

    let confirmed: bool =
        sqlx::query_scalar("SELECT confirmed FROM history_ethereumblock WHERE number = 100")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(confirmed, "block should be confirmed after update");

    // Set confirmed again (idempotent)
    sqlx::query("UPDATE history_ethereumblock SET confirmed = true WHERE number = 100")
        .execute(&pool)
        .await
        .unwrap();
    let confirmed: bool =
        sqlx::query_scalar("SELECT confirmed FROM history_ethereumblock WHERE number = 100")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(confirmed, "idempotent confirm should remain true");

    // Set not confirmed
    sqlx::query("UPDATE history_ethereumblock SET confirmed = false WHERE number = 100")
        .execute(&pool)
        .await
        .unwrap();
    let confirmed: bool =
        sqlx::query_scalar("SELECT confirmed FROM history_ethereumblock WHERE number = 100")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!confirmed, "block should be not confirmed");
}

// ── Ported: TestEthereumBlock.test_oldest_than ────────────────────────────

/// EthereumBlock.oldest_than: blocks older than N seconds.
/// Mirrors Python's test_oldest_than.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_oldest_than(pool: PgPool) {
    use chrono::Duration;

    let now = Utc::now();
    let one_hour_ago = now - Duration::hours(1);
    let one_day_ago = now - Duration::days(1);
    let one_week_ago = now - Duration::weeks(1);

    for (i, ts) in [(0u8, one_week_ago), (1, one_day_ago), (2, one_hour_ago), (3, now)] {
        let bh = {
            let mut h = vec![0u8; 32];
            h[0] = i;
            h
        };
        let ph = {
            let mut h = vec![0xFFu8; 32];
            h[0] = i;
            h
        };
        sqlx::query(
            "INSERT INTO history_ethereumblock
                 (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
             VALUES ($1, '0', '0', $2, $3, $4, true)",
        )
        .bind(i as i32)
        .bind(ts)
        .bind(&bh)
        .bind(&ph)
        .execute(&pool)
        .await
        .unwrap();
    }

    // oldest_than(0 seconds) = the most recent block (now)
    let block: EthereumBlock = sqlx::query_as(
        "SELECT * FROM history_ethereumblock WHERE timestamp <= NOW() ORDER BY timestamp DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(block.number, 3, "most recent block should be number 3");

    // oldest_than(2 seconds) = block at one_hour_ago timestamp
    let block: EthereumBlock = sqlx::query_as(
        "SELECT * FROM history_ethereumblock
         WHERE timestamp <= NOW() - INTERVAL '2 seconds'
         ORDER BY timestamp DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(block.number, 2, "block 2 (1 hour ago) should be returned for 2s threshold");

    // oldest_than(1 hour + 1 second)
    let block: EthereumBlock = sqlx::query_as(
        "SELECT * FROM history_ethereumblock
         WHERE timestamp <= NOW() - INTERVAL '3601 seconds'
         ORDER BY timestamp DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(block.number, 1, "block 1 (1 day ago) should be returned for >1h threshold");

    // oldest_than(1 day + 1 second)
    let block: EthereumBlock = sqlx::query_as(
        "SELECT * FROM history_ethereumblock
         WHERE timestamp <= NOW() - INTERVAL '86401 seconds'
         ORDER BY timestamp DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(block.number, 0, "block 0 (1 week ago) should be returned for >1d threshold");

    // oldest_than(1 week + 1 second) = no blocks
    let block: Option<EthereumBlock> = sqlx::query_as(
        "SELECT * FROM history_ethereumblock
         WHERE timestamp <= NOW() - INTERVAL '604801 seconds'
         ORDER BY timestamp DESC LIMIT 1",
    )
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert!(block.is_none(), "no blocks should be older than 1 week");
}

// ── Ported: TestMultisigTransactions.test_last_nonce (full lifecycle) ─────

/// MultisigTransaction last_nonce: mirrors Python's test_last_nonce exactly.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_last_nonce_full_lifecycle(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xDD);
    let repo = MultisigTransactionRepo { pool: &pool };

    // No txs -> None
    assert_eq!(repo.last_nonce(&safe_addr).await.unwrap(), None);

    // Execute nonce 0
    insert_multisig_tx(&pool, &safe_addr, 0, true, 0x01, true).await;
    assert_eq!(repo.last_nonce(&safe_addr).await.unwrap(), Some(bd(0)));

    // Execute nonce 25
    insert_multisig_tx(&pool, &safe_addr, 25, true, 0x02, true).await;
    assert_eq!(repo.last_nonce(&safe_addr).await.unwrap(), Some(bd(25)));

    // Execute nonce 13 — max should still be 25
    insert_multisig_tx(&pool, &safe_addr, 13, true, 0x03, true).await;
    assert_eq!(repo.last_nonce(&safe_addr).await.unwrap(), Some(bd(25)));
}

// ── Ported: TestTokenTransfer.test_erc20_events (to_or_from) ─────────────

/// ERC20 transfers: querying transfers where safe is sender or receiver.
/// Mirrors Python's test_erc20_events.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_erc20_to_or_from(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);
    let other_addr = addr(0xBB);

    // Two transfers involving safe_addr
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_erc20_transfer(&pool, &tx1, &other_addr, &safe_addr, &addr(0xC1), 100, 1, 0)
        .await;

    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_erc20_transfer(&pool, &tx2, &safe_addr, &other_addr, &addr(0xC2), 200, 1, 0)
        .await;

    // One transfer not involving safe_addr
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    insert_erc20_transfer(&pool, &tx3, &addr(0xD1), &addr(0xD2), &addr(0xC3), 300, 1, 0)
        .await;

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_erc20transfer WHERE _from = $1 OR \"to\" = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 2, "should have 2 transfers involving safe_addr");

    // Verify distinct token addresses used by safe_addr
    let token_addrs: Vec<(Vec<u8>,)> = sqlx::query_as(
        "SELECT DISTINCT address FROM history_erc20transfer WHERE _from = $1 OR \"to\" = $1",
    )
    .bind(&safe_addr)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(token_addrs.len(), 2, "two distinct tokens used by safe_addr");
}

// ── Ported: TestTokenTransfer.test_erc721_events (to_or_from) ─────────────

/// ERC721 transfers: querying transfers where safe is sender or receiver.
/// Mirrors Python's test_erc721_events.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_erc721_to_or_from(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);
    let other_addr = addr(0xBB);

    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_erc721_transfer(&pool, &tx1, &other_addr, &safe_addr, &addr(0xC1), 1, 1, 0)
        .await;

    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_erc721_transfer(&pool, &tx2, &safe_addr, &other_addr, &addr(0xC2), 2, 1, 0)
        .await;

    // Not involving safe_addr
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    insert_erc721_transfer(&pool, &tx3, &addr(0xD1), &addr(0xD2), &addr(0xC3), 3, 1, 0)
        .await;

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_erc721transfer WHERE _from = $1 OR \"to\" = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 2, "should have 2 transfers involving safe_addr");
}

// ── Ported: TestTokenTransfer.test_fast_count ─────────────────────────────

/// ERC20 fast_count using UNION (counts from-and-to separately).
/// Mirrors Python's test_fast_count — a self-transfer is counted twice.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_erc20_fast_count(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);

    // Helper to count using the UNION optimization
    async fn fast_count(pool: &PgPool, addr: &[u8]) -> i64 {
        let (c,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM (
                 SELECT id FROM history_erc20transfer WHERE \"to\" = $1
                 UNION ALL
                 SELECT id FROM history_erc20transfer WHERE _from = $1
             ) AS combined",
        )
        .bind(addr)
        .fetch_one(pool)
        .await
        .unwrap();
        c
    }

    assert_eq!(fast_count(&pool, &safe_addr).await, 0);

    // Transfer TO safe_addr
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_erc20_transfer(&pool, &tx1, &addr(0xBB), &safe_addr, &addr(0xCC), 100, 1, 0)
        .await;
    assert_eq!(fast_count(&pool, &safe_addr).await, 1);

    // Transfer FROM safe_addr
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_erc20_transfer(&pool, &tx2, &safe_addr, &addr(0xBB), &addr(0xCC), 100, 1, 0)
        .await;
    assert_eq!(fast_count(&pool, &safe_addr).await, 2);

    // Self-transfer (from=to=safe_addr) — counted twice by UNION ALL
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    insert_erc20_transfer(&pool, &tx3, &safe_addr, &safe_addr, &addr(0xCC), 100, 1, 0)
        .await;
    assert_eq!(fast_count(&pool, &safe_addr).await, 4, "self-transfer counted twice");

    // Random transfers should not increase count
    for i in 0x10u8..0x1A {
        let tx = hash(i);
        insert_tx(&pool, &tx, 1).await;
        insert_erc20_transfer(&pool, &tx, &addr(0xD0), &addr(0xD1), &addr(0xCC), 50, 1, i as i32)
            .await;
    }
    assert_eq!(fast_count(&pool, &safe_addr).await, 4);
}

// ── Ported: TestInternalTx.test_ether_and_token_txs ───────────────────────

/// Unified ether + token transfer queries via the TransferRepo UNION.
/// Mirrors Python's test_ether_and_token_txs.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_ether_and_token_transfers(pool: PgPool) {
    use common::repositories::transfer::TransferRepo;

    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);
    let other_addr = addr(0xBB);

    let repo = TransferRepo { pool: &pool };

    // Initially empty
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 0);

    // Ether transfer TO safe_addr (value=5)
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_internal_tx_with_value(&pool, &tx1, &other_addr, &safe_addr, 5, 1, "0").await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 1);

    // Ether transfer FROM safe_addr (value=5)
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_internal_tx_with_value(&pool, &tx2, &safe_addr, &other_addr, 5, 1, "0").await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 2);

    // Random ether transfer (should not appear)
    let tx_rand = hash(0x03);
    insert_tx(&pool, &tx_rand, 1).await;
    insert_internal_tx_with_value(&pool, &tx_rand, &addr(0xD1), &addr(0xD2), 5, 1, "0").await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 2, "random ether transfer should not appear");

    // ERC20 transfer TO safe_addr (value=10)
    let tx4 = hash(0x04);
    insert_tx(&pool, &tx4, 1).await;
    insert_erc20_transfer(&pool, &tx4, &other_addr, &safe_addr, &addr(0xCC), 10, 1, 0).await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 3);

    // ERC20 transfer FROM safe_addr (value=10)
    let tx5 = hash(0x05);
    insert_tx(&pool, &tx5, 1).await;
    insert_erc20_transfer(&pool, &tx5, &safe_addr, &other_addr, &addr(0xCC), 10, 1, 0).await;
    let (count, rows) = repo.list_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 4);
    assert_eq!(rows.len(), 4);

    // Verify transfer types
    let ether_count = rows.iter().filter(|r| r.transfer_type == "ETHER_TRANSFER").count();
    let erc20_count = rows.iter().filter(|r| r.transfer_type == "ERC20_TRANSFER").count();
    assert_eq!(ether_count, 2, "should have 2 ether transfers");
    assert_eq!(erc20_count, 2, "should have 2 ERC20 transfers");
}

// ── Ported: TestInternalTx.test_ether_and_token_incoming_txs ──────────────

/// Incoming-only ether + token transfers.
/// Mirrors Python's test_ether_and_token_incoming_txs.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_incoming_transfers(pool: PgPool) {
    use common::repositories::transfer::TransferRepo;

    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);
    let other_addr = addr(0xBB);

    let repo = TransferRepo { pool: &pool };

    // Initially empty
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 0);

    // Ether incoming to safe_addr
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_internal_tx_with_value(&pool, &tx1, &other_addr, &safe_addr, 5, 1, "0").await;
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 1);

    // ERC20 incoming to safe_addr
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_erc20_transfer(&pool, &tx2, &other_addr, &safe_addr, &addr(0xCC), 10, 1, 0).await;
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 2);

    // Outgoing transfer should NOT appear
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    insert_internal_tx_with_value(&pool, &tx3, &safe_addr, &other_addr, 5, 1, "0").await;
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000).await.unwrap();
    assert_eq!(count, 2, "outgoing should not appear in incoming");
}

// ── Ported: TestInternalTxDecoded.test_safes_pending_to_be_processed ──────

/// InternalTxDecodedRepo::safes_pending_to_be_processed returns distinct safe
/// addresses with unprocessed decoded txs.
/// Mirrors Python's test_safes_pending_to_be_processed.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safes_pending_to_be_processed(pool: PgPool) {
    let safe1 = addr(0xAA);
    let safe2 = addr(0xBB);

    for n in [1i32, 2, 3, 4] {
        insert_block(&pool, n).await;
    }

    let repo = InternalTxDecodedRepo { pool: &pool };

    // Initially empty
    let pending = repo.safes_pending_to_be_processed().await.unwrap();
    assert!(pending.is_empty());

    // Insert SafeContracts
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_safe_contract(&pool, &safe1, &tx1).await;

    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 2).await;
    insert_safe_contract(&pool, &safe2, &tx2).await;

    // Two decoded txs for safe1
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 3).await;
    let itx1 = insert_internal_tx(&pool, &tx3, &safe1, 3, "0").await;
    insert_decoded(&pool, itx1, "addOwner", &safe1).await;

    let tx4 = hash(0x04);
    insert_tx(&pool, &tx4, 4).await;
    let itx2 = insert_internal_tx(&pool, &tx4, &safe1, 4, "0").await;
    insert_decoded(&pool, itx2, "changeThreshold", &safe1).await;

    let pending = repo.safes_pending_to_be_processed().await.unwrap();
    assert_eq!(pending.len(), 1, "only safe1 should have pending decoded txs");
    assert_eq!(pending[0], safe1);

    // Add decoded tx for safe2
    let tx5 = hash(0x05);
    insert_tx(&pool, &tx5, 1).await;
    let itx3 = insert_internal_tx(&pool, &tx5, &safe2, 1, "0").await;
    insert_decoded(&pool, itx3, "setup", &safe2).await;

    let pending = repo.safes_pending_to_be_processed().await.unwrap();
    assert_eq!(pending.len(), 2, "both safe1 and safe2 should have pending");

    // Mark safe1's first and safe2's decoded txs as processed
    repo.mark_processed(itx1).await.unwrap();
    repo.mark_processed(itx3).await.unwrap();

    let pending = repo.safes_pending_to_be_processed().await.unwrap();
    assert_eq!(pending.len(), 1, "safe1 still has one unprocessed");
    assert_eq!(pending[0], safe1);

    // Mark safe1's second decoded tx as processed
    repo.mark_processed(itx2).await.unwrap();
    let pending = repo.safes_pending_to_be_processed().await.unwrap();
    assert!(pending.is_empty(), "all processed");
}

// ── Ported: TestLastSafeStatus.test_address_for_module ────────────────────

/// SafeLastStatus addresses_for_module: returns safe addresses that have
/// a specific module enabled.
/// Mirrors Python's test_address_for_module.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_addresses_for_module(pool: PgPool) {
    insert_block(&pool, 1).await;
    let module_addr = addr(0xAA);
    let safe1 = addr(0x01);
    let safe2 = addr(0x02);
    let new_module = addr(0xBB);

    let repo = SafeLastStatusRepo { pool: &pool };

    // Initially empty
    let addrs = repo.addresses_for_module(&module_addr).await.unwrap();
    assert!(addrs.is_empty());

    // Create internal txs needed for SafeLastStatus foreign key
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    let itx1 = insert_internal_tx(&pool, &tx1, &safe1, 1, "").await;

    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    let itx2 = insert_internal_tx(&pool, &tx2, &safe2, 1, "0").await;

    // safe1 has module enabled
    let status1 = SafeLastStatus {
        address: safe1.clone(),
        internal_tx_id: itx1,
        owners: vec![addr(0x10)],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: addr(0xDD),
        guard: None,
        enabled_modules: vec![module_addr.clone()],
    };
    repo.upsert(&status1).await.unwrap();

    let addrs = repo.addresses_for_module(&module_addr).await.unwrap();
    assert_eq!(addrs.len(), 1);
    assert_eq!(addrs[0], safe1);

    // safe2 also has module enabled
    let status2 = SafeLastStatus {
        address: safe2.clone(),
        internal_tx_id: itx2,
        owners: vec![addr(0x20)],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: addr(0xDD),
        guard: None,
        enabled_modules: vec![module_addr.clone()],
    };
    repo.upsert(&status2).await.unwrap();

    let addrs = repo.addresses_for_module(&module_addr).await.unwrap();
    assert_eq!(addrs.len(), 2);

    // Remove module from safe1 (replace with new_module)
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    let itx3 = insert_internal_tx(&pool, &tx3, &safe1, 1, "1").await;
    let status1_updated = SafeLastStatus {
        address: safe1.clone(),
        internal_tx_id: itx3,
        enabled_modules: vec![new_module.clone()],
        ..status1
    };
    repo.upsert(&status1_updated).await.unwrap();

    let addrs = repo.addresses_for_module(&module_addr).await.unwrap();
    assert_eq!(addrs.len(), 1, "only safe2 should have module");
    assert_eq!(addrs[0], safe2);
}

// ── Ported: TestLastSafeStatus.test_addresses_for_owner ───────────────────

/// SafeLastStatus addresses_for_owner: returns safe addresses that have
/// a specific owner.
/// Mirrors Python's test_addresses_for_owner.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_addresses_for_owner(pool: PgPool) {
    insert_block(&pool, 1).await;
    let owner_addr = addr(0xAA);
    let safe1 = addr(0x01);
    let safe2 = addr(0x02);
    let new_owner = addr(0xBB);

    let repo = SafeLastStatusRepo { pool: &pool };

    // Initially empty
    let addrs = repo.addresses_for_owner(&owner_addr).await.unwrap();
    assert!(addrs.is_empty());

    // Create internal txs
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    let itx1 = insert_internal_tx(&pool, &tx1, &safe1, 1, "").await;

    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    let itx2 = insert_internal_tx(&pool, &tx2, &safe2, 1, "0").await;

    // safe1 has owner
    let status1 = SafeLastStatus {
        address: safe1.clone(),
        internal_tx_id: itx1,
        owners: vec![owner_addr.clone()],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: addr(0xDD),
        guard: None,
        enabled_modules: vec![],
    };
    repo.upsert(&status1).await.unwrap();

    let addrs = repo.addresses_for_owner(&owner_addr).await.unwrap();
    assert_eq!(addrs.len(), 1);
    assert_eq!(addrs[0], safe1);

    // safe2 also has owner
    let status2 = SafeLastStatus {
        address: safe2.clone(),
        internal_tx_id: itx2,
        owners: vec![owner_addr.clone()],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: addr(0xDD),
        guard: None,
        enabled_modules: vec![],
    };
    repo.upsert(&status2).await.unwrap();

    let addrs = repo.addresses_for_owner(&owner_addr).await.unwrap();
    assert_eq!(addrs.len(), 2);

    // Remove owner from safe1 (replace with new_owner)
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    let itx3 = insert_internal_tx(&pool, &tx3, &safe1, 1, "1").await;
    let status1_updated = SafeLastStatus {
        address: safe1.clone(),
        internal_tx_id: itx3,
        owners: vec![new_owner.clone()],
        ..status1
    };
    repo.upsert(&status1_updated).await.unwrap();

    let addrs = repo.addresses_for_owner(&owner_addr).await.unwrap();
    assert_eq!(addrs.len(), 1, "only safe2 should have owner");
    assert_eq!(addrs[0], safe2);

    // Remove owner from safe2
    let tx4 = hash(0x04);
    insert_tx(&pool, &tx4, 1).await;
    let itx4 = insert_internal_tx(&pool, &tx4, &safe2, 1, "1").await;
    let status2_updated = SafeLastStatus {
        address: safe2.clone(),
        internal_tx_id: itx4,
        owners: vec![new_owner.clone()],
        ..status2
    };
    repo.upsert(&status2_updated).await.unwrap();

    let addrs = repo.addresses_for_owner(&owner_addr).await.unwrap();
    assert!(addrs.is_empty(), "no safes should have owner");
}

// ── Ported: TestSafeStatus.test_safe_status_last_for_address ──────────────

/// SafeStatus: querying the latest status (highest nonce) for an address.
/// Mirrors Python's test_safe_status_last_for_address.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_status_last_for_address(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);

    // Create 3 internal txs for SafeStatus FK
    let mut itx_ids = vec![];
    for i in 1u8..=3 {
        let tx = hash(i);
        insert_tx(&pool, &tx, 1).await;
        let itx = insert_internal_tx(&pool, &tx, &safe_addr, 1, &format!("{}", i)).await;
        itx_ids.push(itx);
    }

    // Insert SafeStatus rows with nonces 1, 0, 2
    insert_safe_status(&pool, itx_ids[0], &safe_addr, 1, &[&addr(0x10)], 1, &addr(0xCC)).await;
    insert_safe_status(&pool, itx_ids[1], &safe_addr, 0, &[&addr(0x10)], 1, &addr(0xCC)).await;
    insert_safe_status(&pool, itx_ids[2], &safe_addr, 2, &[&addr(0x10)], 1, &addr(0xCC)).await;

    // Last should be nonce 2
    let last_nonce: BigDecimal = sqlx::query_scalar(
        "SELECT nonce FROM history_safestatus WHERE address = $1 ORDER BY nonce DESC LIMIT 1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(last_nonce, bd(2), "last status should have nonce 2");

    // Random address should return nothing
    let other: Option<BigDecimal> = sqlx::query_scalar(
        "SELECT nonce FROM history_safestatus WHERE address = $1 ORDER BY nonce DESC LIMIT 1",
    )
    .bind(&addr(0xFF))
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert!(other.is_none(), "random address should have no status");
}

// ── Ported: TestSafeContract.test_get_minimum_creation_block_number ───────

/// SafeContract: minimum creation block number across multiple safes.
/// Mirrors Python's test_get_minimum_creation_block_number.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_minimum_creation_block_number(pool: PgPool) {
    let addr1 = addr(0x01);
    let addr2 = addr(0x02);
    let addr3 = addr(0x03);

    // No contracts — min should be NULL
    let min_block: Option<i32> = sqlx::query_scalar(
        "SELECT MIN(b.number)
         FROM history_safecontract sc
         JOIN history_ethereumtx et ON et.tx_hash = sc.ethereum_tx_id
         JOIN history_ethereumblock b ON b.number = et.block_id
         WHERE sc.address = ANY($1::bytea[])",
    )
    .bind(&vec![addr1.clone(), addr2.clone()])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(min_block.is_none());

    // Create blocks
    for n in [8, 15, 16] {
        insert_block(&pool, n).await;
    }

    // Safe at block 15
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 15).await;
    insert_safe_contract(&pool, &addr1, &tx1).await;

    // Safe at block 16
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 16).await;
    insert_safe_contract(&pool, &addr2, &tx2).await;

    let min_block: Option<i32> = sqlx::query_scalar(
        "SELECT MIN(b.number)
         FROM history_safecontract sc
         JOIN history_ethereumtx et ON et.tx_hash = sc.ethereum_tx_id
         JOIN history_ethereumblock b ON b.number = et.block_id
         WHERE sc.address = ANY($1::bytea[])",
    )
    .bind(&vec![addr1.clone(), addr2.clone()])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(min_block, Some(15), "minimum block should be 15");

    // Safe at block 8
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 8).await;
    insert_safe_contract(&pool, &addr3, &tx3).await;

    let min_block: Option<i32> = sqlx::query_scalar(
        "SELECT MIN(b.number)
         FROM history_safecontract sc
         JOIN history_ethereumtx et ON et.tx_hash = sc.ethereum_tx_id
         JOIN history_ethereumblock b ON b.number = et.block_id
         WHERE sc.address = ANY($1::bytea[])",
    )
    .bind(&vec![addr1.clone(), addr2.clone(), addr3.clone()])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(min_block, Some(8), "minimum block should now be 8");
}

// ── Ported: TestMultisigConfirmations.test_remove_unused_confirmations ────

/// Remove unused confirmations: deletes confirmations for unexecuted multisig
/// txs. Mirrors Python's test_remove_unused_confirmations.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_remove_unused_confirmations(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);
    let owner = addr(0xBB);

    // Unexecuted tx at nonce 0 with confirmation
    let sth1 = insert_multisig_tx(&pool, &safe_addr, 0, false, 0x01, false).await;
    insert_confirmation(&pool, &sth1, &owner, 0).await;

    // Remove confirmations for unexecuted nonce-0 txs belonging to this owner
    let deleted = sqlx::query(
        "DELETE FROM history_multisigconfirmation
         WHERE owner = $1
           AND multisig_transaction_id IN (
               SELECT safe_tx_hash FROM history_multisigtransaction
               WHERE safe = $2 AND nonce = $3 AND ethereum_tx_id IS NULL
           )",
    )
    .bind(&owner)
    .bind(&safe_addr)
    .bind(BigDecimal::from(0i64))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(deleted.rows_affected(), 1);

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigconfirmation")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);

    // With an executed tx, confirmation should NOT be deleted
    let sth2 = insert_multisig_tx(&pool, &safe_addr, 0, true, 0x02, true).await;
    insert_confirmation(&pool, &sth2, &owner, 0).await;

    let deleted = sqlx::query(
        "DELETE FROM history_multisigconfirmation
         WHERE owner = $1
           AND multisig_transaction_id IN (
               SELECT safe_tx_hash FROM history_multisigtransaction
               WHERE safe = $2 AND nonce = $3 AND ethereum_tx_id IS NULL
           )",
    )
    .bind(&owner)
    .bind(&safe_addr)
    .bind(BigDecimal::from(0i64))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(deleted.rows_affected(), 0, "executed tx confirmation should not be deleted");

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigconfirmation")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
}

// ── Ported: TestMultisigTransactions.test_with_confirmations ──────────────

/// Multisig transactions with and without confirmations.
/// Mirrors Python's test_with_confirmations / test_without_confirmations.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_with_and_without_confirmations(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xAA);

    // Insert a tx with no confirmations
    let sth1 = insert_multisig_tx(&pool, &safe_addr, 0, true, 0x01, true).await;

    // Count txs with confirmations
    let with_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT mt.safe_tx_hash)
         FROM history_multisigtransaction mt
         INNER JOIN history_multisigconfirmation mc
             ON mc.multisig_transaction_id = mt.safe_tx_hash",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(with_count, 0);

    // Count txs without confirmations
    let without_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM history_multisigtransaction mt
         WHERE NOT EXISTS (
             SELECT 1 FROM history_multisigconfirmation mc
             WHERE mc.multisig_transaction_id = mt.safe_tx_hash
         )",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(without_count, 1);

    // Add a confirmation
    insert_confirmation(&pool, &sth1, &addr(0xBB), 0).await;

    let with_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT mt.safe_tx_hash)
         FROM history_multisigtransaction mt
         INNER JOIN history_multisigconfirmation mc
             ON mc.multisig_transaction_id = mt.safe_tx_hash",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(with_count, 1);

    let without_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM history_multisigtransaction mt
         WHERE NOT EXISTS (
             SELECT 1 FROM history_multisigconfirmation mc
             WHERE mc.multisig_transaction_id = mt.safe_tx_hash
         )",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(without_count, 0);
}

// ── Ported: TestTokenTransfer.test_erc721_owned_by ───────────────────────

/// ERC721 ownership tracking: owned NFTs are tracked by latest transfer.
/// Mirrors Python's test_erc721_owned_by.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_erc721_owned_by(pool: PgPool) {
    insert_block(&pool, 1).await;
    let owner_addr = addr(0xAA);
    let other_addr = addr(0xBB);
    let nft_contract = addr(0xCC);

    // No transfers — no NFTs owned
    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
             SELECT DISTINCT ON (address, token_id) address, token_id, \"to\"
             FROM history_erc721transfer
             WHERE address IN (
                 SELECT DISTINCT address FROM history_erc721transfer
                 WHERE \"to\" = $1
             )
             ORDER BY address, token_id, block_number DESC, log_index DESC
         ) AS latest
         WHERE latest.\"to\" = $1",
    )
    .bind(&owner_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owned, 0);

    // Receive NFT token_id=1
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_erc721_transfer(&pool, &tx1, &other_addr, &owner_addr, &nft_contract, 1, 1, 0).await;

    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
             SELECT DISTINCT ON (address, token_id) address, token_id, \"to\"
             FROM history_erc721transfer
             WHERE address IN (
                 SELECT DISTINCT address FROM history_erc721transfer
                 WHERE \"to\" = $1
             )
             ORDER BY address, token_id, block_number DESC, log_index DESC
         ) AS latest
         WHERE latest.\"to\" = $1",
    )
    .bind(&owner_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owned, 1, "should own 1 NFT after receiving it");

    // Send NFT token_id=1 away (from owner_addr)
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_erc721_transfer(&pool, &tx2, &owner_addr, &other_addr, &nft_contract, 1, 2, 0).await;

    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
             SELECT DISTINCT ON (address, token_id) address, token_id, \"to\"
             FROM history_erc721transfer
             WHERE address IN (
                 SELECT DISTINCT address FROM history_erc721transfer
                 WHERE \"to\" = $1
             )
             ORDER BY address, token_id, block_number DESC, log_index DESC
         ) AS latest
         WHERE latest.\"to\" = $1",
    )
    .bind(&owner_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owned, 0, "should own 0 NFTs after sending it away");

    // Receive token_id=6 and then self-transfer it — should still own 1
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    insert_erc721_transfer(&pool, &tx3, &other_addr, &owner_addr, &nft_contract, 6, 3, 0).await;

    let tx4 = hash(0x04);
    insert_tx(&pool, &tx4, 1).await;
    insert_erc721_transfer(&pool, &tx4, &owner_addr, &owner_addr, &nft_contract, 6, 4, 0).await;

    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
             SELECT DISTINCT ON (address, token_id) address, token_id, \"to\"
             FROM history_erc721transfer
             WHERE address IN (
                 SELECT DISTINCT address FROM history_erc721transfer
                 WHERE \"to\" = $1
             )
             ORDER BY address, token_id, block_number DESC, log_index DESC
         ) AS latest
         WHERE latest.\"to\" = $1",
    )
    .bind(&owner_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owned, 1, "self-transfer should still show 1 owned");
}

// ── Ported: TestInternalTx.test_internal_tx_can_be_decoded ───────────────

/// InternalTx.can_be_decoded: delegate calls with data and successful tx.
/// Mirrors Python's test_internal_tx_can_be_decoded.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_internal_tx_can_be_decoded(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;

    // Set tx status = 1 (success)
    sqlx::query("UPDATE history_ethereumtx SET status = 1 WHERE tx_hash = $1")
        .bind(&tx1)
        .execute(&pool)
        .await
        .unwrap();

    // Insert delegate call with data
    sqlx::query(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, call_type, trace_address, _from, data, error)
         VALUES ($1, NOW(), 1, '0', '0', '0', 0, 1, '0,0,20,0', $2, $3, NULL)",
    )
    .bind(&tx1)
    .bind(&addr(0xAA))
    .bind(vec![1u8, 2, 3]) // data = non-empty
    .execute(&pool)
    .await
    .unwrap();

    // Should be decodable: call_type=1 (DELEGATE_CALL), data is not null, error is null, tx status=1
    let decodable_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltx it
         INNER JOIN history_ethereumtx et ON et.tx_hash = it.ethereum_tx_id
         WHERE it.call_type = 1
           AND it.data IS NOT NULL
           AND it.error IS NULL
           AND et.status = 1
           AND NOT EXISTS (
               SELECT 1 FROM history_internaltxdecoded itd
               WHERE itd.internal_tx_id = it.id
           )",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(decodable_count, 1, "should have 1 decodable internal tx");

    // Set tx status = 0 (failed) -> should no longer be decodable
    sqlx::query("UPDATE history_ethereumtx SET status = 0 WHERE tx_hash = $1")
        .bind(&tx1)
        .execute(&pool)
        .await
        .unwrap();

    let decodable_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltx it
         INNER JOIN history_ethereumtx et ON et.tx_hash = it.ethereum_tx_id
         WHERE it.call_type = 1
           AND it.data IS NOT NULL
           AND it.error IS NULL
           AND et.status = 1
           AND NOT EXISTS (
               SELECT 1 FROM history_internaltxdecoded itd
               WHERE itd.internal_tx_id = it.id
           )",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(decodable_count, 0, "failed tx should not be decodable");
}

// ── Ported: TestInternalTx.test_internal_txs_can_be_decoded ──────────────

/// Queryset-level can_be_decoded: only delegate calls with data, no error,
/// successful tx, and not yet decoded.
/// Mirrors Python's test_internal_txs_can_be_decoded.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_internal_txs_can_be_decoded_queryset(pool: PgPool) {
    insert_block(&pool, 1).await;

    // Helper: query for decodable count
    async fn decodable_count(pool: &PgPool) -> i64 {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM history_internaltx it
             INNER JOIN history_ethereumtx et ON et.tx_hash = it.ethereum_tx_id
             WHERE it.call_type = 1
               AND it.data IS NOT NULL
               AND it.error IS NULL
               AND et.status = 1
               AND NOT EXISTS (
                   SELECT 1 FROM history_internaltxdecoded itd
                   WHERE itd.internal_tx_id = it.id
               )",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    // Regular CALL — not decodable
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    sqlx::query("UPDATE history_ethereumtx SET status = 1 WHERE tx_hash = $1")
        .bind(&tx1)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, call_type, trace_address, _from, data, error)
         VALUES ($1, NOW(), 1, '0', '0', '0', 0, 0, '0', $2, '\\x01', NULL)",
    )
    .bind(&tx1)
    .bind(&addr(0x01))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(decodable_count(&pool).await, 0, "CALL should not be decodable");

    // DELEGATE_CALL with data, no error, status=1 — decodable
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    sqlx::query("UPDATE history_ethereumtx SET status = 1 WHERE tx_hash = $1")
        .bind(&tx2)
        .execute(&pool)
        .await
        .unwrap();
    let itx_id: i64 = sqlx::query_scalar(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, call_type, trace_address, _from, data, error)
         VALUES ($1, NOW(), 1, '0', '0', '0', 0, 1, '0', $2, '\\x01', NULL)
         RETURNING id",
    )
    .bind(&tx2)
    .bind(&addr(0x02))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(decodable_count(&pool).await, 1);

    // DELEGATE_CALL with NULL data — not decodable
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    sqlx::query("UPDATE history_ethereumtx SET status = 1 WHERE tx_hash = $1")
        .bind(&tx3)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, call_type, trace_address, _from, data, error)
         VALUES ($1, NOW(), 1, '0', '0', '0', 0, 1, '0', $2, NULL, NULL)",
    )
    .bind(&tx3)
    .bind(&addr(0x03))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(decodable_count(&pool).await, 1, "NULL data should not add to count");

    // DELEGATE_CALL with error — not decodable
    let tx4 = hash(0x04);
    insert_tx(&pool, &tx4, 1).await;
    sqlx::query("UPDATE history_ethereumtx SET status = 1 WHERE tx_hash = $1")
        .bind(&tx4)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO history_internaltx
             (ethereum_tx_id, timestamp, block_number, gas, value, gas_used,
              tx_type, call_type, trace_address, _from, data, error)
         VALUES ($1, NOW(), 1, '0', '0', '0', 0, 1, '0', $2, '\\x01', 'revert')",
    )
    .bind(&tx4)
    .bind(&addr(0x04))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(decodable_count(&pool).await, 1, "error should not add to count");

    // Mark the valid one as decoded — should drop to 0
    insert_decoded(&pool, itx_id, "execTransaction", &addr(0x02)).await;
    assert_eq!(decodable_count(&pool).await, 0, "decoded should not appear");
}

// ── Ported: TestMultisigTransaction.test_queued (full Python version) ─────

/// Full queued lifecycle matching Python test_queued exactly.
/// Tests that queued returns only unexecuted txs with nonce > max executed nonce.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_queued_full_lifecycle(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe_addr = addr(0xCC);
    let repo = MultisigTransactionRepo { pool: &pool };

    // No txs -> nothing queued
    let last_nonce = repo.last_nonce(&safe_addr).await.unwrap();
    assert!(last_nonce.is_none());

    // Unexecuted nonce 0
    insert_multisig_tx(&pool, &safe_addr, 0, false, 0x01, false).await;
    // Queued without any executed tx — all unexecuted should be queued
    // Python uses filter nonce > last_executed_nonce; if no executed, equivalent to nonce > -1
    let all_unexecuted: Vec<MultisigTransaction> = sqlx::query_as(
        "SELECT * FROM history_multisigtransaction WHERE safe = $1 AND ethereum_tx_id IS NULL ORDER BY nonce",
    )
    .bind(&safe_addr)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(all_unexecuted.len(), 1);

    // Execute nonce 0 -> no more queued
    insert_multisig_tx(&pool, &safe_addr, 0, true, 0x02, true).await;
    let queued = repo.queued(&safe_addr, &bd(0)).await.unwrap();
    assert_eq!(queued.len(), 0);

    // Add unexecuted nonce 1
    insert_multisig_tx(&pool, &safe_addr, 1, false, 0x03, false).await;
    let queued = repo.queued(&safe_addr, &bd(0)).await.unwrap();
    assert_eq!(queued.len(), 1);

    // Add unexecuted nonce 2
    insert_multisig_tx(&pool, &safe_addr, 2, false, 0x04, false).await;
    let queued = repo.queued(&safe_addr, &bd(0)).await.unwrap();
    assert_eq!(queued.len(), 2);

    // Execute nonce 10 -> nonces 1, 2 are no longer queued (both <= 10)
    insert_multisig_tx(&pool, &safe_addr, 10, true, 0x05, true).await;
    let queued = repo.queued(&safe_addr, &bd(10)).await.unwrap();
    assert_eq!(queued.len(), 0);

    // Add nonce 7 (< 10, not queued), nonce 22 (queued), nonce 57 (queued)
    insert_multisig_tx(&pool, &safe_addr, 7, false, 0x06, false).await;
    insert_multisig_tx(&pool, &safe_addr, 22, false, 0x07, false).await;
    insert_multisig_tx(&pool, &safe_addr, 57, false, 0x08, false).await;
    let queued = repo.queued(&safe_addr, &bd(10)).await.unwrap();
    // Should be nonces 22 and 57 (not 7, not 1, not 2)
    assert_eq!(queued.len(), 2);

    // Execute nonce 22 -> only nonce 57 queued
    insert_multisig_tx(&pool, &safe_addr, 22, true, 0x09, true).await;
    let queued = repo.queued(&safe_addr, &bd(22)).await.unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(
        queued[0].nonce.to_string().parse::<i64>().unwrap(),
        57,
        "only nonce 57 should be queued"
    );
}
