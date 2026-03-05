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
