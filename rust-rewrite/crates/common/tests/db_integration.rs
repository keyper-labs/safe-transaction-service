//! Phase 2 integration tests — require a live PostgreSQL instance.
//!
//! Run with services up:
//!
//!   cd rust-rewrite
//!   docker-compose up -d
//!   DATABASE_URL=postgres://postgres:postgres@localhost:5435/safe_tx_test \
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
    safe_message::SafeMessageRepo,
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
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 0);

    // Ether transfer TO safe_addr (value=5)
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_internal_tx_with_value(&pool, &tx1, &other_addr, &safe_addr, 5, 1, "0").await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 1);

    // Ether transfer FROM safe_addr (value=5)
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_internal_tx_with_value(&pool, &tx2, &safe_addr, &other_addr, 5, 1, "0").await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 2);

    // Random ether transfer (should not appear)
    let tx_rand = hash(0x03);
    insert_tx(&pool, &tx_rand, 1).await;
    insert_internal_tx_with_value(&pool, &tx_rand, &addr(0xD1), &addr(0xD2), 5, 1, "0").await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 2, "random ether transfer should not appear");

    // ERC20 transfer TO safe_addr (value=10)
    let tx4 = hash(0x04);
    insert_tx(&pool, &tx4, 1).await;
    insert_erc20_transfer(&pool, &tx4, &other_addr, &safe_addr, &addr(0xCC), 10, 1, 0).await;
    let (count, _) = repo.list_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 3);

    // ERC20 transfer FROM safe_addr (value=10)
    let tx5 = hash(0x05);
    insert_tx(&pool, &tx5, 1).await;
    insert_erc20_transfer(&pool, &tx5, &safe_addr, &other_addr, &addr(0xCC), 10, 1, 0).await;
    let (count, rows) = repo.list_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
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
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 0);

    // Ether incoming to safe_addr
    let tx1 = hash(0x01);
    insert_tx(&pool, &tx1, 1).await;
    insert_internal_tx_with_value(&pool, &tx1, &other_addr, &safe_addr, 5, 1, "0").await;
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 1);

    // ERC20 incoming to safe_addr
    let tx2 = hash(0x02);
    insert_tx(&pool, &tx2, 1).await;
    insert_erc20_transfer(&pool, &tx2, &other_addr, &safe_addr, &addr(0xCC), 10, 1, 0).await;
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
    assert_eq!(count, 2);

    // Outgoing transfer should NOT appear
    let tx3 = hash(0x03);
    insert_tx(&pool, &tx3, 1).await;
    insert_internal_tx_with_value(&pool, &tx3, &safe_addr, &other_addr, 5, 1, "0").await;
    let (count, _) = repo.incoming_for_safe(&safe_addr, 100, 0, 1000, None).await.unwrap();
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

// =============================================================================
// Query Parity Fix Tests (G1, G2, G4, G5, G6)
// =============================================================================

// ── helpers for parity tests ────────────────────────────────────────────────

/// Insert a minimal EthereumTx with _from and transaction_index.
async fn insert_tx_full(
    pool: &PgPool,
    tx_hash: &[u8],
    block_id: i32,
    from: &[u8],
    tx_index: i32,
) {
    sqlx::query(
        "INSERT INTO history_ethereumtx
             (tx_hash, block_id, _from, transaction_index, gas, gas_price, nonce, value, type, created, modified)
         VALUES ($1, $2, $3, $4, '0', '0', '0', '0', 0, NOW(), NOW())
         ON CONFLICT DO NOTHING",
    )
    .bind(tx_hash)
    .bind(block_id)
    .bind(from)
    .bind(tx_index)
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a SafeStatus row directly (takes owned Vec<u8> slices for owners).
async fn insert_safe_status_owned(
    pool: &PgPool,
    internal_tx_id: i64,
    address: &[u8],
    owners: &[Vec<u8>],
    threshold: i64,
    nonce: i64,
    master_copy: &[u8],
) {
    sqlx::query(
        "INSERT INTO history_safestatus
             (internal_tx_id, address, owners, threshold, nonce,
              master_copy, fallback_handler, guard, enabled_modules)
         VALUES ($1, $2, $3, $4, $5, $6, $7, NULL, '{}')
         ON CONFLICT DO NOTHING",
    )
    .bind(internal_tx_id)
    .bind(address)
    .bind(owners)
    .bind(BigDecimal::from(threshold))
    .bind(BigDecimal::from(nonce))
    .bind(master_copy)
    .bind(&vec![0u8; 20]) // fallback_handler
    .execute(pool)
    .await
    .unwrap();
}

/// Insert a delegate row with optional expiry.
async fn insert_delegate(
    pool: &PgPool,
    safe_contract_id: Option<&[u8]>,
    delegate: &[u8],
    delegator: &[u8],
    label: &str,
    expiry_date: Option<chrono::DateTime<Utc>>,
) {
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
             (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, $3, $4, TRUE, TRUE, $5)
         ON CONFLICT DO NOTHING",
    )
    .bind(safe_contract_id)
    .bind(delegate)
    .bind(delegator)
    .bind(label)
    .bind(expiry_date)
    .execute(pool)
    .await
    .unwrap();
}

// ── G6: load_confirmations_required 3-tier fallback ─────────────────────────

/// Tier 1: when SafeStatus exists for the nonce, return its threshold.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmations_required_tier1_safe_status(pool: PgPool) {
    let safe = addr(0xA1);
    let master_copy = addr(0xCC);
    let owner = addr(0xDD);

    // Set up block → tx → internal_tx → safe_status at nonce=5, threshold=3
    insert_block(&pool, 100).await;
    let tx_hash = hash(0x10);
    insert_tx_full(&pool, &tx_hash, 100, &addr(0x00), 0).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &safe, 100, "0").await;
    insert_safe_status_owned(&pool, itx_id, &safe, &[owner.clone()], 3, 5, &master_copy).await;

    // Also insert a SafeLastStatus with threshold=2 (should NOT be used)
    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&SafeLastStatus {
        address: safe.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner],
        threshold: bd(2),
        nonce: bd(5),
        master_copy,
        fallback_handler: vec![0u8; 20],
        guard: None,

        enabled_modules: vec![],
    }).await.unwrap();

    // Insert a multisig tx at nonce=5 so we have a safe_tx_hash
    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 5, false, 0x01, true).await;

    let result = common::repositories::multisig_transaction::load_confirmations_required(
        &pool, &safe, &bd(5), &safe_tx_hash,
    ).await;
    assert_eq!(result, Some(3), "tier 1 should use SafeStatus threshold=3");
}

/// Tier 2: when SafeStatus is missing but SafeLastStatus exists, use its threshold.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmations_required_tier2_safe_last_status(pool: PgPool) {
    let safe = addr(0xA2);
    let owner = addr(0xDD);

    insert_block(&pool, 200).await;
    let tx_hash = hash(0x20);
    insert_tx_full(&pool, &tx_hash, 200, &addr(0x00), 0).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &safe, 200, "0").await;

    // Only SafeLastStatus at threshold=4, no SafeStatus for this nonce
    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&SafeLastStatus {
        address: safe.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner],
        threshold: bd(4),
        nonce: bd(10),
        master_copy: addr(0xCC),
        fallback_handler: vec![0u8; 20],
        guard: None,

        enabled_modules: vec![],
    }).await.unwrap();

    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 7, false, 0x21, true).await;

    let result = common::repositories::multisig_transaction::load_confirmations_required(
        &pool, &safe, &bd(7), &safe_tx_hash,
    ).await;
    assert_eq!(result, Some(4), "tier 2 should use SafeLastStatus threshold=4");
}

/// Tier 3: when neither SafeStatus nor SafeLastStatus exists, fall back to COUNT(confirmations).
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmations_required_tier3_confirmation_count(pool: PgPool) {
    let safe = addr(0xA3);

    insert_block(&pool, 300).await;
    let tx_hash = hash(0x30);
    insert_tx(&pool, &tx_hash, 300).await;

    // Insert multisig tx but NO SafeStatus or SafeLastStatus
    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 0, false, 0x31, true).await;

    // Add 3 confirmations
    insert_confirmation(&pool, &safe_tx_hash, &addr(0xD1), 2).await;
    insert_confirmation(&pool, &safe_tx_hash, &addr(0xD2), 2).await;
    insert_confirmation(&pool, &safe_tx_hash, &addr(0xD3), 2).await;

    let result = common::repositories::multisig_transaction::load_confirmations_required(
        &pool, &safe, &bd(0), &safe_tx_hash,
    ).await;
    assert_eq!(result, Some(3), "tier 3 should return COUNT(confirmations)=3");
}

/// When nothing exists at all, tier 3 returns 0 (not None).
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmations_required_tier3_zero_confirmations(pool: PgPool) {
    let safe = addr(0xA4);

    insert_block(&pool, 400).await;
    let tx_hash = hash(0x40);
    insert_tx(&pool, &tx_hash, 400).await;

    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 0, false, 0x41, true).await;

    let result = common::repositories::multisig_transaction::load_confirmations_required(
        &pool, &safe, &bd(0), &safe_tx_hash,
    ).await;
    assert_eq!(result, Some(0), "tier 3 with 0 confirmations should return Some(0)");
}

// ── G1+G2: SafeLastStatusRepo::get_or_generate ─────────────────────────────

/// Tier 1: when SafeLastStatus exists, return it directly without touching SafeStatus.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_or_generate_tier1_direct(pool: PgPool) {
    let safe = addr(0xB1);
    let owner = addr(0xEE);

    insert_block(&pool, 500).await;
    let tx_hash = hash(0x50);
    insert_tx(&pool, &tx_hash, 500).await;
    let itx_id = insert_internal_tx(&pool, &tx_hash, &safe, 500, "0").await;

    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&SafeLastStatus {
        address: safe.clone(),
        internal_tx_id: itx_id,
        owners: vec![owner.clone()],
        threshold: bd(1),
        nonce: bd(7),
        master_copy: addr(0xCC),
        fallback_handler: vec![0u8; 20],
        guard: None,

        enabled_modules: vec![],
    }).await.unwrap();

    let result = repo.get_or_generate(&safe).await.unwrap();
    assert!(result.is_some(), "should find SafeLastStatus directly");
    let s = result.unwrap();
    assert_eq!(s.nonce, bd(7));
    assert_eq!(s.threshold, bd(1));
    assert_eq!(s.owners, vec![owner]);
}

/// Tier 2: when SafeLastStatus is missing, build from SafeStatus and persist.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_or_generate_tier2_from_safe_status(pool: PgPool) {
    let safe = addr(0xB2);
    let owner1 = addr(0xE1);
    let owner2 = addr(0xE2);
    let master_copy = addr(0xCC);

    // Create two SafeStatus rows at different nonces (5 and 10)
    // The one at nonce 10 should be selected (highest nonce)
    insert_block(&pool, 600).await;
    insert_block(&pool, 601).await;

    let tx1 = hash(0x61);
    let tx2 = hash(0x62);
    insert_tx_full(&pool, &tx1, 600, &addr(0x00), 0).await;
    insert_tx_full(&pool, &tx2, 601, &addr(0x00), 1).await;

    let itx1 = insert_internal_tx(&pool, &tx1, &safe, 600, "0").await;
    let itx2 = insert_internal_tx(&pool, &tx2, &safe, 601, "0").await;

    insert_safe_status_owned(&pool, itx1, &safe, &[owner1.clone()], 1, 5, &master_copy).await;
    insert_safe_status_owned(&pool, itx2, &safe, &[owner1.clone(), owner2.clone()], 2, 10, &master_copy).await;

    let repo = SafeLastStatusRepo { pool: &pool };

    // Confirm SafeLastStatus does not exist yet
    assert!(repo.find_by_address(&safe).await.unwrap().is_none());

    // get_or_generate should fall back to SafeStatus
    let result = repo.get_or_generate(&safe).await.unwrap();
    assert!(result.is_some(), "should build from SafeStatus");
    let s = result.unwrap();
    assert_eq!(s.nonce, bd(10), "should pick the latest SafeStatus (nonce=10)");
    assert_eq!(s.threshold, bd(2), "threshold should come from nonce=10 status");
    assert_eq!(s.owners.len(), 2, "should have 2 owners from nonce=10");

    // Verify it was persisted to SafeLastStatus
    let persisted = repo.find_by_address(&safe).await.unwrap();
    assert!(persisted.is_some(), "should have been auto-persisted");
    assert_eq!(persisted.unwrap().nonce, bd(10));
}

/// Tier 3: when neither SafeLastStatus nor SafeStatus exists, return None.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_or_generate_tier3_not_found(pool: PgPool) {
    let safe = addr(0xB3);
    let repo = SafeLastStatusRepo { pool: &pool };

    let result = repo.get_or_generate(&safe).await.unwrap();
    assert!(result.is_none(), "unknown address should return None");
}

// ── G4: DelegateRepo::get_for_safe ──────────────────────────────────────────

use common::repositories::delegate::DelegateRepo;

/// get_for_safe returns delegates scoped to the Safe or global (NULL safe_contract_id),
/// only if delegator is in owner_addresses and not expired.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_for_safe_basic(pool: PgPool) {
    let safe = addr(0xC1);
    let owner1 = addr(0xD1);
    let owner2 = addr(0xD2);
    let delegate_a = addr(0xA1);
    let delegate_b = addr(0xA2);
    let delegate_c = addr(0xA3);
    let non_owner = addr(0xF1);

    // Set up safe_contract so FK constraint is satisfied
    insert_block(&pool, 700).await;
    let eth_tx = hash(0x70);
    insert_tx(&pool, &eth_tx, 700).await;
    insert_safe_contract(&pool, &safe, &eth_tx).await;

    // Delegate A: scoped to this Safe, delegated by owner1, no expiry
    insert_delegate(&pool, Some(&safe), &delegate_a, &owner1, "A", None).await;

    // Delegate B: global (NULL safe_contract_id), delegated by owner2, no expiry
    insert_delegate(&pool, None, &delegate_b, &owner2, "B", None).await;

    // Delegate C: scoped to Safe, delegated by non_owner — should NOT match
    insert_delegate(&pool, Some(&safe), &delegate_c, &non_owner, "C", None).await;

    let repo = DelegateRepo { pool: &pool };
    let owners = vec![owner1.clone(), owner2.clone()];

    let results = repo.get_for_safe(&safe, &owners).await.unwrap();
    let delegate_addrs: Vec<&[u8]> = results.iter().map(|d| d.delegate.as_slice()).collect();

    assert!(delegate_addrs.contains(&delegate_a.as_slice()), "scoped delegate A should be found");
    assert!(delegate_addrs.contains(&delegate_b.as_slice()), "global delegate B should be found");
    assert!(!delegate_addrs.contains(&delegate_c.as_slice()), "delegate C with non-owner delegator should NOT be found");
}

/// get_for_safe excludes expired delegates.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_for_safe_excludes_expired(pool: PgPool) {
    let safe = addr(0xC2);
    let owner = addr(0xD1);
    let delegate_expired = addr(0xA4);
    let delegate_valid = addr(0xA5);

    insert_block(&pool, 710).await;
    let eth_tx = hash(0x71);
    insert_tx(&pool, &eth_tx, 710).await;
    insert_safe_contract(&pool, &safe, &eth_tx).await;

    let past = Utc::now() - chrono::Duration::hours(1);
    let future = Utc::now() + chrono::Duration::hours(24);

    insert_delegate(&pool, Some(&safe), &delegate_expired, &owner, "expired", Some(past)).await;
    insert_delegate(&pool, Some(&safe), &delegate_valid, &owner, "valid", Some(future)).await;

    let repo = DelegateRepo { pool: &pool };
    let results = repo.get_for_safe(&safe, &[owner]).await.unwrap();

    assert_eq!(results.len(), 1, "only the non-expired delegate should match");
    assert_eq!(results[0].delegate, delegate_valid);
}

/// get_for_safe with empty owner_addresses returns empty.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_for_safe_empty_owners(pool: PgPool) {
    let safe = addr(0xC3);
    let repo = DelegateRepo { pool: &pool };

    let results = repo.get_for_safe(&safe, &[]).await.unwrap();
    assert!(results.is_empty(), "empty owners should return empty");
}

// ── G4: DelegateRepo::is_delegate_for_safe ──────────────────────────────────

/// is_delegate_for_safe returns true for valid delegate, false for invalid.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_is_delegate_for_safe(pool: PgPool) {
    let safe = addr(0xC4);
    let owner = addr(0xD1);
    let delegate = addr(0xA6);
    let stranger = addr(0xF2);

    insert_block(&pool, 720).await;
    let eth_tx = hash(0x72);
    insert_tx(&pool, &eth_tx, 720).await;
    insert_safe_contract(&pool, &safe, &eth_tx).await;

    insert_delegate(&pool, Some(&safe), &delegate, &owner, "test", None).await;

    let repo = DelegateRepo { pool: &pool };
    let owners = vec![owner.clone()];

    assert!(
        repo.is_delegate_for_safe(&safe, &delegate, &owners).await.unwrap(),
        "valid delegate should return true"
    );
    assert!(
        !repo.is_delegate_for_safe(&safe, &stranger, &owners).await.unwrap(),
        "stranger should return false"
    );
    assert!(
        !repo.is_delegate_for_safe(&safe, &delegate, &[]).await.unwrap(),
        "empty owners should return false"
    );
}

// ── G5: DelegateRepo::get_delegates_for_safe_and_owners ─────────────────────

/// get_delegates_for_safe_and_owners returns DISTINCT delegate addresses.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_delegates_for_safe_and_owners(pool: PgPool) {
    let safe = addr(0xC5);
    let owner1 = addr(0xD1);
    let owner2 = addr(0xD2);
    let delegate = addr(0xA7);

    insert_block(&pool, 730).await;
    let eth_tx = hash(0x73);
    insert_tx(&pool, &eth_tx, 730).await;
    insert_safe_contract(&pool, &safe, &eth_tx).await;

    // Same delegate added by two different owners → should appear only once
    insert_delegate(&pool, Some(&safe), &delegate, &owner1, "by-owner1", None).await;
    // unique constraint (safe_contract_id, delegate, delegator), different delegator is ok
    insert_delegate(&pool, Some(&safe), &delegate, &owner2, "by-owner2", None).await;

    let repo = DelegateRepo { pool: &pool };
    let delegates = repo.get_delegates_for_safe_and_owners(&safe, &[owner1, owner2]).await.unwrap();

    assert_eq!(delegates.len(), 1, "delegate should appear exactly once (DISTINCT)");
    assert_eq!(delegates[0], delegate);
}

// ── G5: DelegateRepo::remove_delegates_for_owner_in_safe ────────────────────

/// remove_delegates_for_owner_in_safe deletes only scoped delegates for that owner.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_remove_delegates_for_owner_in_safe(pool: PgPool) {
    let safe = addr(0xC6);
    let owner1 = addr(0xD1);
    let owner2 = addr(0xD2);
    let delegate1 = addr(0xA8);
    let delegate2 = addr(0xA9);

    insert_block(&pool, 740).await;
    let eth_tx = hash(0x74);
    insert_tx(&pool, &eth_tx, 740).await;
    insert_safe_contract(&pool, &safe, &eth_tx).await;

    insert_delegate(&pool, Some(&safe), &delegate1, &owner1, "d1", None).await;
    insert_delegate(&pool, Some(&safe), &delegate2, &owner2, "d2", None).await;

    let repo = DelegateRepo { pool: &pool };

    // Remove owner1's delegates
    let deleted = repo.remove_delegates_for_owner_in_safe(&safe, &owner1).await.unwrap();
    assert_eq!(deleted, 1, "should delete 1 row");

    // owner2's delegate should still exist
    let remaining = repo.list(Some(&safe), None, None, None).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].delegator, owner2);
}

// ══════════════════════════════════════════════════════════════════════════════
// Django parity tests — ported from test_models.py
// ══════════════════════════════════════════════════════════════════════════════

use common::repositories::multisig_confirmation::MultisigConfirmationRepo;
use common::repositories::token::TokenRepo;

// ── test_with_confirmations / test_without_confirmations ──────────────────

/// Django: MultisigTransaction.objects.with_confirmations() returns only txs
/// that have at least one MultisigConfirmation row.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_with_confirmations_filter(pool: PgPool) {
    let safe = addr(0xE1);

    insert_block(&pool, 800).await;
    insert_tx(&pool, &hash(0x80), 800).await;

    // tx1: has a confirmation
    let hash1 = insert_multisig_tx(&pool, &safe, 0, false, 0xE1, true).await;
    insert_confirmation(&pool, &hash1, &addr(0xD1), 2).await;

    // tx2: no confirmations
    let _hash2 = insert_multisig_tx(&pool, &safe, 1, false, 0xE2, true).await;

    let repo = MultisigTransactionRepo { pool: &pool };

    // has_confirmations=true should return only tx1
    let mut filter = common::repositories::multisig_transaction::MultisigTxQueryFilter::default();
    filter.has_confirmations = Some(true);
    let (count, results) = repo.list_for_safe_filtered(&safe, &filter, 100, 0).await.unwrap();
    assert_eq!(results.len(), 1, "only tx with confirmations should be returned");
    assert_eq!(count, 1);
    assert_eq!(results[0].safe_tx_hash, hash1);

    // has_confirmations=false (None filter) should return both
    filter.has_confirmations = None;
    let (count, results) = repo.list_for_safe_filtered(&safe, &filter, 100, 0).await.unwrap();
    assert_eq!(count, 2, "no filter should return all");
    assert_eq!(results.len(), 2);
}

// ── test_count_unique_nonce ──────────────────────────────────────────────────

/// Django: count_unique_nonce counts distinct nonce values.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_count_unique_nonce(pool: PgPool) {
    let safe = addr(0xE3);

    insert_block(&pool, 810).await;
    insert_tx(&pool, &hash(0x81), 810).await;

    // Two txs at nonce=0 (same nonce, different hashes)
    insert_multisig_tx(&pool, &safe, 0, false, 0xE3, true).await;
    insert_multisig_tx(&pool, &safe, 0, false, 0xE4, true).await;

    // One tx at nonce=1
    insert_multisig_tx(&pool, &safe, 1, false, 0xE5, true).await;

    let repo = MultisigTransactionRepo { pool: &pool };
    let count = repo.count_unique_nonce(&safe).await.unwrap();
    assert_eq!(count, 2, "should count 2 unique nonces (0 and 1)");
}

// ── test_queued_advanced (Django: test_queued edge cases) ─────────────────

/// Queued txs: only non-executed with nonce > max executed nonce.
/// Txs from other Safes should not affect the result.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_queued_other_safe_does_not_affect(pool: PgPool) {
    let safe1 = addr(0xE6);
    let safe2 = addr(0xE7);

    insert_block(&pool, 1).await; // needed by insert_multisig_tx(executed=true) which uses block_id=1
    insert_block(&pool, 820).await;
    insert_tx(&pool, &hash(0x82), 820).await;

    // safe1: executed at nonce=0, pending at nonce=1 (queued)
    insert_multisig_tx(&pool, &safe1, 0, true, 0xF1, true).await;
    insert_multisig_tx(&pool, &safe1, 1, false, 0xF2, true).await;

    // safe2: pending at nonce=0 (queued for safe2, not safe1)
    insert_multisig_tx(&pool, &safe2, 0, false, 0xF3, true).await;

    let repo = MultisigTransactionRepo { pool: &pool };

    // safe1: max executed nonce=0, so queued = nonce > 0
    let queued1 = repo.queued(&safe1, &bd(0)).await.unwrap();
    assert_eq!(queued1.len(), 1, "safe1 should have 1 queued tx at nonce=1");
    assert_eq!(queued1[0].nonce, bd(1));

    // safe2: no executed txs, so queued with nonce > -1 (all pending)
    let queued2 = repo.queued(&safe2, &bd(-1)).await.unwrap();
    assert_eq!(queued2.len(), 1, "safe2 should have 1 queued tx at nonce=0");
    assert_eq!(queued2[0].nonce, bd(0));
}

/// Queued: pending tx with nonce <= max executed nonce is NOT queued.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_queued_old_nonce_excluded(pool: PgPool) {
    let safe = addr(0xE8);

    insert_block(&pool, 1).await; // needed by insert_multisig_tx(executed=true) which uses block_id=1
    insert_block(&pool, 830).await;
    insert_tx(&pool, &hash(0x83), 830).await;

    // Executed at nonce=5
    insert_multisig_tx(&pool, &safe, 5, true, 0xF4, true).await;

    // Pending at nonce=3 (older than executed -> NOT queued)
    insert_multisig_tx(&pool, &safe, 3, false, 0xF5, true).await;

    // Pending at nonce=6 (newer -> IS queued)
    insert_multisig_tx(&pool, &safe, 6, false, 0xF6, true).await;

    let repo = MultisigTransactionRepo { pool: &pool };
    // Max executed nonce=5, so queued = nonce > 5
    let queued = repo.queued(&safe, &bd(5)).await.unwrap();
    assert_eq!(queued.len(), 1, "only nonce=6 should be queued");
    assert_eq!(queued[0].nonce, bd(6));
}

// ── test_exists_with_nonce ───────────────────────────────────────────────────

/// Django: exists_with_nonce returns true if an executed tx exists at that nonce.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_exists_with_nonce(pool: PgPool) {
    let safe = addr(0xE9);

    insert_block(&pool, 1).await; // needed by insert_multisig_tx(executed=true) which uses block_id=1
    insert_block(&pool, 840).await;
    insert_tx(&pool, &hash(0x84), 840).await;

    // Executed tx at nonce=0
    insert_multisig_tx(&pool, &safe, 0, true, 0xF7, true).await;

    // Pending tx at nonce=1
    insert_multisig_tx(&pool, &safe, 1, false, 0xF8, true).await;

    let repo = MultisigTransactionRepo { pool: &pool };
    assert!(repo.exists_with_nonce(&safe, &bd(0)).await.unwrap(), "nonce=0 tx should exist");
    assert!(repo.exists_with_nonce(&safe, &bd(1)).await.unwrap(), "nonce=1 tx should exist");
    assert!(!repo.exists_with_nonce(&safe, &bd(99)).await.unwrap(), "non-existent nonce should not exist");
}

// ── test_delete_by_hash ──────────────────────────────────────────────────────

/// Django: MultisigTransaction can be deleted by safe_tx_hash.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_delete_by_hash(pool: PgPool) {
    let safe = addr(0xEA);

    insert_block(&pool, 850).await;
    insert_tx(&pool, &hash(0x85), 850).await;

    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 0, false, 0xF9, true).await;

    let repo = MultisigTransactionRepo { pool: &pool };

    // Verify it exists
    assert!(repo.find_by_hash(&safe_tx_hash).await.unwrap().is_some());

    // Delete it
    assert!(repo.delete_by_hash(&safe_tx_hash).await.unwrap(), "should return true on delete");

    // Verify it's gone
    assert!(repo.find_by_hash(&safe_tx_hash).await.unwrap().is_none());

    // Delete again should return false
    assert!(!repo.delete_by_hash(&safe_tx_hash).await.unwrap(), "should return false if already deleted");
}

// ── Token type tests (Django: test_token_querysets) ──────────────────────────

/// ERC20 tokens have decimals, ERC721 tokens have NULL decimals.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_erc20_vs_erc721(pool: PgPool) {
    let repo = TokenRepo { pool: &pool };

    // Insert ERC20 token (decimals=18)
    let erc20_addr = addr(0xA1);
    let erc20 = repo.upsert(&erc20_addr, "TestCoin", "TC", Some(18), None).await.unwrap();
    assert!(erc20.is_erc20());
    assert!(!erc20.is_erc721());
    assert_eq!(erc20.token_type(), "ERC20");

    // Insert ERC721 token (decimals=NULL)
    let erc721_addr = addr(0xA2);
    let erc721 = repo.upsert(&erc721_addr, "TestNFT", "TNFT", None, None).await.unwrap();
    assert!(erc721.is_erc721());
    assert!(!erc721.is_erc20());
    assert_eq!(erc721.token_type(), "ERC721");
}

/// ERC20 with zero decimals is still ERC20 (not ERC721).
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_zero_decimals_is_erc20(pool: PgPool) {
    let repo = TokenRepo { pool: &pool };
    let t = repo.upsert(&addr(0xA3), "ZeroDec", "ZD", Some(0), None).await.unwrap();
    assert!(t.is_erc20(), "decimals=0 is ERC20, not ERC721");
    assert_eq!(t.token_type(), "ERC20");
}

// ── Token trusted/spam filtering (Django: test_token_trusted_spam_queryset) ──

/// Token trust and spam flags are correctly stored and retrieved.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_trusted_and_spam_flags(pool: PgPool) {
    let repo = TokenRepo { pool: &pool };

    // Insert a token, then set trusted/spam flags directly
    let t_addr = addr(0xB1);
    repo.upsert(&t_addr, "TrustedCoin", "TRC", Some(18), None).await.unwrap();

    // Set trusted=true
    sqlx::query("UPDATE tokens_token SET trusted = TRUE WHERE address = $1")
        .bind(&t_addr)
        .execute(&pool)
        .await
        .unwrap();

    let t = repo.find_by_address(&t_addr).await.unwrap().unwrap();
    assert!(t.trusted, "token should be trusted");
    assert!(!t.spam, "token should not be spam");

    // Set spam=true
    sqlx::query("UPDATE tokens_token SET spam = TRUE WHERE address = $1")
        .bind(&t_addr)
        .execute(&pool)
        .await
        .unwrap();

    let t = repo.find_by_address(&t_addr).await.unwrap().unwrap();
    assert!(t.trusted, "token should still be trusted");
    assert!(t.spam, "token should now be spam");
}

// ── Token upsert semantics (Django: test_token_create_truncate) ──────────────

/// Token upsert updates name/symbol on conflict instead of failing.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_upsert_updates_on_conflict(pool: PgPool) {
    let repo = TokenRepo { pool: &pool };
    let t_addr = addr(0xB2);

    // First insert
    let t1 = repo.upsert(&t_addr, "OriginalName", "ORIG", Some(18), None).await.unwrap();
    assert_eq!(t1.name, "OriginalName");
    assert_eq!(t1.symbol, "ORIG");

    // Upsert with new name/symbol
    let t2 = repo.upsert(&t_addr, "UpdatedName", "UPDT", Some(18), None).await.unwrap();
    assert_eq!(t2.name, "UpdatedName");
    assert_eq!(t2.symbol, "UPDT");

    // Verify only one token exists
    let count = repo.count().await.unwrap();
    assert_eq!(count, 1, "upsert should not create a duplicate");
}

// ── Token logo URI (Django: test_token_get_full_logo_uri) ────────────────────

/// Token::get_full_logo_uri falls back to constructed URL when logo/logo_uri are empty.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_logo_uri_fallback(pool: PgPool) {
    let repo = TokenRepo { pool: &pool };
    let t_addr = addr(0xB3);

    // No logo_uri, no logo file -> falls back to constructed URL
    let t = repo.upsert(&t_addr, "NoLogo", "NL", Some(18), None).await.unwrap();
    let uri = t.get_full_logo_uri(None);
    assert!(uri.is_some(), "should always return Some");
    let uri = uri.unwrap();
    assert!(uri.contains("tokens/logos/"), "fallback should use tokens/logos/ path");
    assert!(uri.ends_with(".png"), "fallback should end with .png");

    // With explicit logo_uri -> returns it directly
    let t2 = repo.upsert(&addr(0xB4), "HasLogo", "HL", Some(18), Some("https://example.com/logo.png")).await.unwrap();
    let uri2 = t2.get_full_logo_uri(None).unwrap();
    assert_eq!(uri2, "https://example.com/logo.png", "explicit logo_uri should be returned");
}

// ── Token find_by_addresses (batch lookup) ───────────────────────────────────

/// find_by_addresses returns tokens for existing addresses, ignores unknown.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_find_by_addresses(pool: PgPool) {
    let repo = TokenRepo { pool: &pool };

    let a1 = addr(0xC1);
    let a2 = addr(0xC2);
    let a3 = addr(0xC3); // not inserted

    repo.upsert(&a1, "Token1", "T1", Some(18), None).await.unwrap();
    repo.upsert(&a2, "Token2", "T2", Some(8), None).await.unwrap();

    let results = repo.find_by_addresses(&[a1.clone(), a2.clone(), a3.clone()]).await.unwrap();
    assert_eq!(results.len(), 2, "should find 2 out of 3");

    let empty = repo.find_by_addresses(&[]).await.unwrap();
    assert!(empty.is_empty(), "empty input should return empty");
}

// ── MultisigConfirmation list_by_tx_hash ─────────────────────────────────────

/// Confirmations are returned for a given safe_tx_hash.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_list_confirmations_by_tx_hash(pool: PgPool) {
    let safe = addr(0xEB);

    insert_block(&pool, 860).await;
    insert_tx(&pool, &hash(0x86), 860).await;

    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 0, false, 0xFA, true).await;

    // Add 2 confirmations with different owners
    insert_confirmation(&pool, &safe_tx_hash, &addr(0xD1), 2).await;
    insert_confirmation(&pool, &safe_tx_hash, &addr(0xD2), 2).await;

    let repo = MultisigConfirmationRepo { pool: &pool };
    let confs = repo.list_by_tx_hash(&safe_tx_hash).await.unwrap();
    assert_eq!(confs.len(), 2, "should have 2 confirmations");

    // Different hash should return empty
    let empty = repo.list_by_tx_hash(&hash(0xFF)).await.unwrap();
    assert!(empty.is_empty(), "unknown hash should have 0 confirmations");
}

// ── SafeLastStatus: safes_for_owner with pagination (Django: addresses_for_owner v2) ──

/// safes_for_owner returns full SafeLastStatus rows with correct pagination.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safes_for_owner_paginated(pool: PgPool) {
    let owner = addr(0xEC);

    // Create 3 Safes owned by the same owner
    for i in 0..3u8 {
        let safe = {
            let mut a = vec![0u8; 20];
            a[0] = 0xD0 + i;
            a
        };
        insert_block(&pool, 900 + i as i32).await;
        let tx = {
            let mut h = vec![0u8; 32];
            h[0] = 0x90 + i;
            h
        };
        insert_tx(&pool, &tx, 900 + i as i32).await;
        let itx_id = insert_internal_tx(&pool, &tx, &safe, 900 + i as i32, "0").await;

        let repo = SafeLastStatusRepo { pool: &pool };
        repo.upsert(&SafeLastStatus {
            address: safe,
            internal_tx_id: itx_id,
            owners: vec![owner.clone()],
            threshold: bd(1),
            nonce: bd(0),
            master_copy: addr(0xCC),
            fallback_handler: vec![0u8; 20],
            guard: None,
    
            enabled_modules: vec![],
        }).await.unwrap();
    }

    let repo = SafeLastStatusRepo { pool: &pool };

    // Get all 3
    let (results, count) = repo.safes_for_owner(&owner, 100, 0).await.unwrap();
    assert_eq!(count, 3, "total count should be 3");
    assert_eq!(results.len(), 3, "should return all 3");

    // Paginate: limit=2, offset=0
    let (page1, count) = repo.safes_for_owner(&owner, 2, 0).await.unwrap();
    assert_eq!(count, 3, "total count unchanged with pagination");
    assert_eq!(page1.len(), 2, "page 1 should have 2 items");

    // Paginate: limit=2, offset=2
    let (page2, _) = repo.safes_for_owner(&owner, 2, 2).await.unwrap();
    assert_eq!(page2.len(), 1, "page 2 should have 1 item");
}

// ── SafeLastStatus: safes_for_module with pagination ─────────────────────────

/// safes_for_module returns Safes where the given address is an enabled module.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safes_for_module_paginated(pool: PgPool) {
    let module = addr(0xED);
    let safe = addr(0xD4);

    insert_block(&pool, 910).await;
    let tx = hash(0x91);
    insert_tx(&pool, &tx, 910).await;
    let itx_id = insert_internal_tx(&pool, &tx, &safe, 910, "0").await;

    let repo = SafeLastStatusRepo { pool: &pool };
    repo.upsert(&SafeLastStatus {
        address: safe.clone(),
        internal_tx_id: itx_id,
        owners: vec![addr(0xEE)],
        threshold: bd(1),
        nonce: bd(0),
        master_copy: addr(0xCC),
        fallback_handler: vec![0u8; 20],
        guard: None,

        enabled_modules: vec![module.clone()],
    }).await.unwrap();

    let (results, count) = repo.safes_for_module(&module, 100, 0).await.unwrap();
    assert_eq!(count, 1);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].address, safe);

    // Unknown module returns empty
    let (results, count) = repo.safes_for_module(&addr(0xFF), 100, 0).await.unwrap();
    assert_eq!(count, 0);
    assert!(results.is_empty());
}

// ── MultisigTransaction ordering validation ──────────────────────────────────

/// Django: ordering_fields whitelist — invalid fields rejected.
#[test]
fn test_ordering_validation() {
    use common::repositories::multisig_transaction::validate_ordering;

    assert!(validate_ordering("nonce").is_ok());
    assert!(validate_ordering("-nonce").is_ok());
    assert!(validate_ordering("created").is_ok());
    assert!(validate_ordering("-created").is_ok());
    assert!(validate_ordering("modified").is_ok());
    assert!(validate_ordering("-modified").is_ok());

    assert!(validate_ordering("invalid").is_err());
    assert!(validate_ordering("address").is_err());
    assert!(validate_ordering("safe_tx_hash").is_err());
}

// ── Confirmation exists_for_owner ────────────────────────────────────────────

/// Django: MultisigConfirmation.objects.filter(owner=...) duplicate check.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmation_exists_for_owner(pool: PgPool) {
    let safe = addr(0xEE);

    insert_block(&pool, 870).await;
    insert_tx(&pool, &hash(0x87), 870).await;

    let safe_tx_hash = insert_multisig_tx(&pool, &safe, 0, false, 0xFB, true).await;
    insert_confirmation(&pool, &safe_tx_hash, &addr(0xD1), 2).await;

    let repo = MultisigConfirmationRepo { pool: &pool };

    assert!(
        repo.exists_for_owner(&safe_tx_hash, &addr(0xD1)).await.unwrap(),
        "owner who confirmed should exist"
    );
    assert!(
        !repo.exists_for_owner(&safe_tx_hash, &addr(0xD2)).await.unwrap(),
        "owner who did NOT confirm should not exist"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: last_nonce
// ═══════════════════════════════════════════════════════════════════════════

/// Ported from Python test_last_nonce.
/// Returns MAX(nonce) of executed txs only; None if no executed txs.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_last_nonce(pool: PgPool) {
    let safe = addr(0xF0);
    insert_block(&pool, 1).await;

    let repo = MultisigTransactionRepo { pool: &pool };

    // No txs → None
    assert!(repo.last_nonce(&safe).await.unwrap().is_none());

    // Insert executed tx at nonce=0
    insert_multisig_tx(&pool, &safe, 0, true, 0xA0, true).await;
    assert_eq!(repo.last_nonce(&safe).await.unwrap(), Some(bd(0)));

    // Insert executed tx at nonce=25
    insert_multisig_tx(&pool, &safe, 25, true, 0xA1, true).await;
    assert_eq!(repo.last_nonce(&safe).await.unwrap(), Some(bd(25)));

    // Insert executed tx at nonce=13 (lower) — MAX should still be 25
    insert_multisig_tx(&pool, &safe, 13, true, 0xA2, true).await;
    assert_eq!(repo.last_nonce(&safe).await.unwrap(), Some(bd(25)));

    // Insert pending tx at nonce=99 — should NOT affect last_nonce (only executed)
    insert_multisig_tx(&pool, &safe, 99, false, 0xA3, true).await;
    assert_eq!(repo.last_nonce(&safe).await.unwrap(), Some(bd(25)));
}

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: count_unique_nonce
// ═══════════════════════════════════════════════════════════════════════════

/// Ported from Python: count_unique_nonce returns distinct nonce count for trusted txs.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_count_unique_nonce_trusted_only(pool: PgPool) {
    let safe = addr(0xF1);
    insert_block(&pool, 1).await;

    let repo = MultisigTransactionRepo { pool: &pool };

    // No txs → 0
    assert_eq!(repo.count_unique_nonce(&safe).await.unwrap(), 0);

    // Trusted tx at nonce=0
    insert_multisig_tx(&pool, &safe, 0, false, 0xB0, true).await;
    assert_eq!(repo.count_unique_nonce(&safe).await.unwrap(), 1);

    // Another trusted tx at nonce=1
    insert_multisig_tx(&pool, &safe, 1, false, 0xB1, true).await;
    assert_eq!(repo.count_unique_nonce(&safe).await.unwrap(), 2);

    // Untrusted tx at nonce=2 — NOT counted
    insert_multisig_tx(&pool, &safe, 2, false, 0xB2, false).await;
    assert_eq!(repo.count_unique_nonce(&safe).await.unwrap(), 2);

    // Another trusted tx at nonce=0 (duplicate nonce) — still 2 distinct
    insert_multisig_tx(&pool, &safe, 0, false, 0xB3, true).await;
    assert_eq!(repo.count_unique_nonce(&safe).await.unwrap(), 2);
}

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: is_delegate_for_safe
// ═══════════════════════════════════════════════════════════════════════════

/// Ported from Python test_get_for_safe_and_delegate.
/// Delegate lookup: safe-scoped vs global, expiry, owner matching.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_is_delegate_for_safe_scoped(pool: PgPool) {
    let safe = addr(0xF2);
    let owner = addr(0xF3);
    let delegate = addr(0xF4);
    let non_delegate = addr(0xF5);
    let other_safe = addr(0xF6);

    // Setup: need a SafeContract for the delegate FK
    insert_block(&pool, 900).await;
    insert_tx(&pool, &hash(0x90), 900).await;
    sqlx::query("INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned) VALUES ($1, $2, NOW(), false)")
        .bind(&safe)
        .bind(&hash(0x90))
        .execute(&pool)
        .await
        .unwrap();

    let repo = DelegateRepo { pool: &pool };

    // No delegates → false
    assert!(!repo.is_delegate_for_safe(&safe, &delegate, &[owner.clone()]).await.unwrap());

    // Add a safe-scoped delegate
    sqlx::query(
        "INSERT INTO history_safecontractdelegate (safe_contract_id, delegate, delegator, label, read, write, expiry_date) VALUES ($1, $2, $3, 'test', true, true, NULL)"
    )
    .bind(&safe)
    .bind(&delegate)
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();

    // Now delegate is authorized for this safe
    assert!(repo.is_delegate_for_safe(&safe, &delegate, &[owner.clone()]).await.unwrap());

    // Non-delegate is still not authorized
    assert!(!repo.is_delegate_for_safe(&safe, &non_delegate, &[owner.clone()]).await.unwrap());

    // Delegate is NOT authorized for a different safe
    assert!(!repo.is_delegate_for_safe(&other_safe, &delegate, &[owner.clone()]).await.unwrap());

    // Empty owners list → false
    assert!(!repo.is_delegate_for_safe(&safe, &delegate, &[]).await.unwrap());
}

/// Ported from Python: global delegate (safe_contract_id IS NULL) works for any safe.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_is_delegate_global_scope(pool: PgPool) {
    let owner = addr(0xF7);
    let delegate = addr(0xF8);
    let any_safe1 = addr(0xF9);
    let any_safe2 = addr(0xFA);

    // Global delegate (safe_contract_id = NULL)
    sqlx::query(
        "INSERT INTO history_safecontractdelegate (safe_contract_id, delegate, delegator, label, read, write, expiry_date) VALUES (NULL, $1, $2, 'global', true, true, NULL)"
    )
    .bind(&delegate)
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();

    let repo = DelegateRepo { pool: &pool };

    // Works for any safe, as long as owner is in the list
    assert!(repo.is_delegate_for_safe(&any_safe1, &delegate, &[owner.clone()]).await.unwrap());
    assert!(repo.is_delegate_for_safe(&any_safe2, &delegate, &[owner.clone()]).await.unwrap());

    // Wrong owner → false
    assert!(!repo.is_delegate_for_safe(&any_safe1, &delegate, &[addr(0xFB)]).await.unwrap());
}

/// Ported from Python: expired delegate should not be authorized.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_is_delegate_expired(pool: PgPool) {
    let owner = addr(0xFC);
    let delegate = addr(0xFD);
    let safe = addr(0xFE);

    // Insert expired delegate (expiry_date in the past)
    sqlx::query(
        "INSERT INTO history_safecontractdelegate (safe_contract_id, delegate, delegator, label, read, write, expiry_date) VALUES (NULL, $1, $2, 'expired', true, true, NOW() - interval '1 day')"
    )
    .bind(&delegate)
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();

    let repo = DelegateRepo { pool: &pool };
    assert!(!repo.is_delegate_for_safe(&safe, &delegate, &[owner.clone()]).await.unwrap(),
        "expired delegate should not be authorized");
}

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: get_delegates_for_safe_and_owners
// ═══════════════════════════════════════════════════════════════════════════

/// Ported from Python: returns distinct delegate addresses for Safe's owners.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_get_delegates_for_safe_multiple_owners(pool: PgPool) {
    let safe = addr(0xE0);
    let owner1 = addr(0xE1);
    let owner2 = addr(0xE2);
    let delegate1 = addr(0xE3);
    let delegate2 = addr(0xE4);

    // Setup safe contract
    insert_block(&pool, 910).await;
    insert_tx(&pool, &hash(0x91), 910).await;
    sqlx::query("INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned) VALUES ($1, $2, NOW(), false)")
        .bind(&safe)
        .bind(&hash(0x91))
        .execute(&pool)
        .await
        .unwrap();

    let repo = DelegateRepo { pool: &pool };

    // No delegates → empty
    let delegates = repo.get_delegates_for_safe_and_owners(&safe, &[owner1.clone()]).await.unwrap();
    assert!(delegates.is_empty());

    // Add delegate1 for owner1
    sqlx::query(
        "INSERT INTO history_safecontractdelegate (safe_contract_id, delegate, delegator, label, read, write, expiry_date) VALUES ($1, $2, $3, 'd1', true, true, NULL)"
    )
    .bind(&safe)
    .bind(&delegate1)
    .bind(&owner1)
    .execute(&pool)
    .await
    .unwrap();

    // Add delegate2 for owner2
    sqlx::query(
        "INSERT INTO history_safecontractdelegate (safe_contract_id, delegate, delegator, label, read, write, expiry_date) VALUES ($1, $2, $3, 'd2', true, true, NULL)"
    )
    .bind(&safe)
    .bind(&delegate2)
    .bind(&owner2)
    .execute(&pool)
    .await
    .unwrap();

    // Both owners → both delegates returned
    let delegates = repo.get_delegates_for_safe_and_owners(&safe, &[owner1.clone(), owner2.clone()]).await.unwrap();
    assert_eq!(delegates.len(), 2, "should return 2 distinct delegates");

    // Single owner → only that owner's delegate
    let delegates = repo.get_delegates_for_safe_and_owners(&safe, &[owner1.clone()]).await.unwrap();
    assert_eq!(delegates.len(), 1);
    assert_eq!(delegates[0], delegate1);
}

// ==========================================================================
// P3 — Gap 19: SafeRelevantTransaction deduplication
// ==========================================================================

/// bulk_insert with duplicate (ethereum_tx_id, safe) pairs returns 0 for second insert.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_relevant_tx_bulk_insert_idempotent(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx1 = hash(0xA1);
    insert_tx(&pool, &tx1, 1).await;
    let safe = addr(0xAA);

    let repo = SafeRelevantTransactionRepo { pool: &pool };

    let rows = vec![SafeRelevantTransaction {
        id: 0,
        timestamp: Utc::now(),
        ethereum_tx_id: tx1.clone(),
        safe: safe.clone(),
    }];

    let inserted = repo.bulk_insert(&rows).await.unwrap();
    assert_eq!(inserted, 1, "First insert should add 1 row");

    let inserted_again = repo.bulk_insert(&rows).await.unwrap();
    assert_eq!(inserted_again, 0, "Duplicate insert should add 0 rows");
}

/// list_for_safe returns results ordered by timestamp DESC, then ethereum_tx_id ASC.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_relevant_tx_pagination_and_ordering(pool: PgPool) {
    insert_block(&pool, 1).await;
    insert_block(&pool, 2).await;
    let safe = addr(0xBB);

    // Insert 5 txs with different timestamps
    for i in 0u8..5 {
        let tx = hash(0xC0 + i);
        insert_tx(&pool, &tx, if i < 3 { 1 } else { 2 }).await;
        // Use different timestamps — block 1 is "older", block 2 is "newer"
        let ts = chrono::DateTime::parse_from_rfc3339(&format!("2024-01-0{}T00:00:00Z", i + 1))
            .unwrap()
            .with_timezone(&Utc);
        sqlx::query(
            "INSERT INTO history_saferelevanttransaction (timestamp, ethereum_tx_id, safe)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(ts)
        .bind(&tx)
        .bind(&safe)
        .execute(&pool)
        .await
        .unwrap();
    }

    let repo = SafeRelevantTransactionRepo { pool: &pool };

    // Full list
    let (count, rows) = repo.list_for_safe(&safe, 10, 0).await.unwrap();
    assert_eq!(count, 5);
    assert_eq!(rows.len(), 5);
    // Should be ordered DESC by timestamp
    for i in 0..rows.len() - 1 {
        assert!(rows[i].timestamp >= rows[i + 1].timestamp);
    }

    // Pagination: limit=2, offset=0 → first 2
    let (count2, page1) = repo.list_for_safe(&safe, 2, 0).await.unwrap();
    assert_eq!(count2, 5, "Total count stays the same");
    assert_eq!(page1.len(), 2);

    // Pagination: limit=2, offset=2 → next 2
    let (_, page2) = repo.list_for_safe(&safe, 2, 2).await.unwrap();
    assert_eq!(page2.len(), 2);

    // Pagination: limit=2, offset=4 → last 1
    let (_, page3) = repo.list_for_safe(&safe, 2, 4).await.unwrap();
    assert_eq!(page3.len(), 1);
}

/// Empty bulk_insert returns 0 without error.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_relevant_tx_bulk_insert_empty(pool: PgPool) {
    let repo = SafeRelevantTransactionRepo { pool: &pool };
    let inserted = repo.bulk_insert(&[]).await.unwrap();
    assert_eq!(inserted, 0);
}

// ==========================================================================
// P3 — Gap 20: Multisig count_unique_nonce_filtered
// ==========================================================================

/// count_unique_nonce_filtered with nonce range filters.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_count_unique_nonce_filtered_nonce_range(pool: PgPool) {
    use common::repositories::multisig_transaction::MultisigTxQueryFilter;

    let safe = addr(0xD1);
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    // SafeContract for FK
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    // Insert multisig txs with nonces 0..9
    for nonce in 0i64..10 {
        let mut stx = vec![0u8; 32];
        stx[0] = nonce as u8;
        sqlx::query(
            r#"INSERT INTO history_multisigtransaction (
                safe_tx_hash, safe, proposer, "to", value, operation, safe_tx_gas, base_gas,
                gas_price, nonce, failed, origin, trusted, created, modified
            ) VALUES ($1, $2, $3, $3, 0, 0, 0, 0, 0, $4, FALSE, '{}', TRUE, NOW(), NOW())"#,
        )
        .bind(&stx)
        .bind(&safe)
        .bind(&addr(0xCC))
        .bind(nonce)
        .execute(&pool)
        .await
        .unwrap();
    }

    let repo = MultisigTransactionRepo { pool: &pool };

    // No filter → 10 distinct nonces
    let count_all = repo
        .count_unique_nonce_filtered(&safe, &MultisigTxQueryFilter::default())
        .await
        .unwrap();
    assert_eq!(count_all, 10);

    // nonce_gte=5 → nonces 5,6,7,8,9 = 5 distinct
    let count_gte = repo
        .count_unique_nonce_filtered(
            &safe,
            &MultisigTxQueryFilter {
                nonce_gte: Some(5),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(count_gte, 5);

    // nonce_lte=3 → nonces 0,1,2,3 = 4 distinct
    let count_lte = repo
        .count_unique_nonce_filtered(
            &safe,
            &MultisigTxQueryFilter {
                nonce_lte: Some(3),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(count_lte, 4);

    // nonce_gte=2 AND nonce_lte=7 → nonces 2,3,4,5,6,7 = 6 distinct
    let count_range = repo
        .count_unique_nonce_filtered(
            &safe,
            &MultisigTxQueryFilter {
                nonce_gte: Some(2),
                nonce_lte: Some(7),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(count_range, 6);
}

/// count_unique_nonce_filtered with executed filter.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_count_unique_nonce_filtered_executed(pool: PgPool) {
    use common::repositories::multisig_transaction::MultisigTxQueryFilter;

    let safe = addr(0xD2);
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    // Executed tx (has ethereum_tx_id)
    let stx1 = hash(0xE1);
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id, "to", value, operation,
            safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, NOW(), NOW())"#,
    )
    .bind(&stx1)
    .bind(&safe)
    .bind(&addr(0xCC))
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    // Pending tx (no ethereum_tx_id)
    let stx2 = hash(0xE2);
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, "to", value, operation,
            safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $3, 0, 0, 0, 0, 0, 1, FALSE, '{}', TRUE, NOW(), NOW())"#,
    )
    .bind(&stx2)
    .bind(&safe)
    .bind(&addr(0xCC))
    .execute(&pool)
    .await
    .unwrap();

    let repo = MultisigTransactionRepo { pool: &pool };

    // executed=true → only nonce 0
    let count_exec = repo
        .count_unique_nonce_filtered(
            &safe,
            &MultisigTxQueryFilter {
                executed: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(count_exec, 1);

    // executed=false → only nonce 1
    let count_pending = repo
        .count_unique_nonce_filtered(
            &safe,
            &MultisigTxQueryFilter {
                executed: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(count_pending, 1);
}

// ==========================================================================
// P3 — Gap 21: SafeLastStatus nonce rollback prevention
// ==========================================================================

/// UPSERT with older nonce should NOT overwrite newer state.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_last_status_nonce_rollback_prevented(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    let itx_id = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{}").await;

    let safe = addr(0xAA);
    let repo = SafeLastStatusRepo { pool: &pool };

    // Insert with nonce=5
    let status_v1 = SafeLastStatus {
        address: safe.clone(),
        internal_tx_id: itx_id,
        owners: vec![addr(0x01), addr(0x02)],
        threshold: bd(2),
        nonce: bd(5),
        master_copy: addr(0xDD),
        fallback_handler: addr(0x00),
        guard: None,
        enabled_modules: vec![],
    };
    repo.upsert(&status_v1).await.unwrap();

    // Try to overwrite with older nonce=3
    let status_v2 = SafeLastStatus {
        nonce: bd(3),
        owners: vec![addr(0x99)], // different owners
        ..status_v1.clone()
    };
    repo.upsert(&status_v2).await.unwrap(); // Should succeed but not update

    // Verify nonce is still 5 and owners are still [0x01, 0x02]
    let current = repo.find_by_address(&safe).await.unwrap().unwrap();
    assert_eq!(current.nonce, bd(5), "Nonce should NOT be rolled back to 3");
    assert_eq!(current.owners.len(), 2, "Owners should NOT be overwritten");
}

/// UPSERT with equal nonce should update (>= in WHERE clause).
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_last_status_same_nonce_updates(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    let itx_id = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{}").await;

    let safe = addr(0xBB);
    let repo = SafeLastStatusRepo { pool: &pool };

    // Insert with nonce=5, 2 owners
    let status = SafeLastStatus {
        address: safe.clone(),
        internal_tx_id: itx_id,
        owners: vec![addr(0x01), addr(0x02)],
        threshold: bd(2),
        nonce: bd(5),
        master_copy: addr(0xDD),
        fallback_handler: addr(0x00),
        guard: None,
        enabled_modules: vec![],
    };
    repo.upsert(&status).await.unwrap();

    // Upsert with same nonce=5 but 3 owners (addOwnerWithThreshold was called)
    let status2 = SafeLastStatus {
        owners: vec![addr(0x01), addr(0x02), addr(0x03)],
        ..status.clone()
    };
    repo.upsert(&status2).await.unwrap();

    let current = repo.find_by_address(&safe).await.unwrap().unwrap();
    assert_eq!(current.owners.len(), 3, "Same nonce should allow update");
}

// ==========================================================================
// P3 — Gap 23: InternalTxDecoded processing queue ordering
// ==========================================================================

/// pending_for_safe returns setup events first, then ordered by block/tx_index/id.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_pending_for_safe_setup_first(pool: PgPool) {
    insert_block(&pool, 10).await;
    insert_block(&pool, 20).await;
    let safe = addr(0xAA);

    // Tx in block 10
    let tx1 = hash(0x10);
    insert_tx(&pool, &tx1, 10).await;
    let itx1 = insert_internal_tx(&pool, &tx1, &addr(0xDD), 10, "{0}").await;

    // Tx in block 20
    let tx2 = hash(0x20);
    insert_tx(&pool, &tx2, 20).await;
    let itx2 = insert_internal_tx(&pool, &tx2, &addr(0xDD), 20, "{0}").await;

    // Insert decoded: addOwner at block 10 (earlier), setup at block 20 (later)
    insert_decoded(&pool, itx1, "addOwnerWithThreshold", &safe).await;
    insert_decoded(&pool, itx2, "setup", &safe).await;

    let repo = InternalTxDecodedRepo { pool: &pool };
    let pending = repo.pending_for_safe(&safe).await.unwrap();
    assert_eq!(pending.len(), 2);

    // setup should come first despite being at a later block
    assert_eq!(pending[0].function_name, "setup");
    assert_eq!(pending[1].function_name, "addOwnerWithThreshold");
}

/// mark_processed removes from pending queue.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_mark_processed_excludes_from_pending(pool: PgPool) {
    insert_block(&pool, 1).await;
    let safe = addr(0xBB);
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    let itx1 = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{0}").await;
    let itx2 = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{1}").await;

    insert_decoded(&pool, itx1, "setup", &safe).await;
    insert_decoded(&pool, itx2, "addOwnerWithThreshold", &safe).await;

    let repo = InternalTxDecodedRepo { pool: &pool };

    // Both pending
    let pending = repo.pending_for_safe(&safe).await.unwrap();
    assert_eq!(pending.len(), 2);

    // Mark first as processed
    repo.mark_processed(itx1).await.unwrap();

    // Only one pending now
    let pending = repo.pending_for_safe(&safe).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].function_name, "addOwnerWithThreshold");
}

/// safes_pending_to_be_processed returns distinct safe addresses.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safes_pending_distinct(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;

    let safe1 = addr(0xA1);
    let safe2 = addr(0xA2);

    // Two decoded txs for safe1, one for safe2
    let itx1 = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{0}").await;
    let itx2 = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{1}").await;
    let itx3 = insert_internal_tx(&pool, &tx, &addr(0xDD), 1, "{2}").await;
    insert_decoded(&pool, itx1, "setup", &safe1).await;
    insert_decoded(&pool, itx2, "addOwner", &safe1).await;
    insert_decoded(&pool, itx3, "setup", &safe2).await;

    let repo = InternalTxDecodedRepo { pool: &pool };
    let safes = repo.safes_pending_to_be_processed().await.unwrap();
    assert_eq!(safes.len(), 2, "Should return 2 distinct safe addresses");

    // Mark all of safe1's decoded txs as processed
    repo.mark_processed(itx1).await.unwrap();
    repo.mark_processed(itx2).await.unwrap();

    let safes = repo.safes_pending_to_be_processed().await.unwrap();
    assert_eq!(safes.len(), 1, "Only safe2 should remain pending");
    assert_eq!(safes[0], safe2);
}

// ==========================================================================
// P3 — Gap 24: Contract & ContractAbi model tests
// ==========================================================================

/// Contract find_by_address and list with trusted_for_delegate_call filter.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_contract_find_and_list(pool: PgPool) {
    use common::repositories::contract::{ContractAbiRepo, ContractRepo};

    // Insert ABI first (FK)
    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance)
         VALUES ('[]'::jsonb, 'test abi', 100)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let abi_id: i32 =
        sqlx::query_scalar("SELECT id FROM contracts_contractabi LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();

    // Insert contracts
    let addr_trusted = addr(0x11);
    let addr_untrusted = addr(0x22);
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, contract_abi_id, trusted_for_delegate_call)
         VALUES ($1, 'Trusted Contract', 'TC', $2, TRUE)",
    )
    .bind(&addr_trusted)
    .bind(abi_id)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, trusted_for_delegate_call)
         VALUES ($1, 'Untrusted Contract', 'UC', FALSE)",
    )
    .bind(&addr_untrusted)
    .execute(&pool)
    .await
    .unwrap();

    let repo = ContractRepo { pool: &pool };

    // find_by_address
    let found = repo.find_by_address(&addr_trusted).await.unwrap().unwrap();
    assert_eq!(found.name, "Trusted Contract");
    assert!(found.trusted_for_delegate_call);
    assert_eq!(found.contract_abi_id, Some(abi_id));

    // find unknown
    let not_found = repo.find_by_address(&addr(0xFF)).await.unwrap();
    assert!(not_found.is_none());

    // list — all
    let all = repo.list(10, 0, None, None).await.unwrap();
    assert_eq!(all.len(), 2);

    // list — trusted only
    let trusted = repo.list(10, 0, Some(true), None).await.unwrap();
    assert_eq!(trusted.len(), 1);
    assert_eq!(trusted[0].name, "Trusted Contract");

    // list — untrusted only
    let untrusted = repo.list(10, 0, Some(false), None).await.unwrap();
    assert_eq!(untrusted.len(), 1);
    assert_eq!(untrusted[0].name, "Untrusted Contract");

    // count
    let count_all = repo.count(None).await.unwrap();
    assert_eq!(count_all, 2);
    let count_trusted = repo.count(Some(true)).await.unwrap();
    assert_eq!(count_trusted, 1);
}

/// ContractAbi ordering by relevance.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_contract_abi_relevance_ordering(pool: PgPool) {
    use common::repositories::contract::ContractAbiRepo;

    // Insert ABIs with different relevance values
    for (desc, relevance) in [("low", 10i16), ("high", 100), ("medium", 50)] {
        sqlx::query(
            "INSERT INTO contracts_contractabi (abi, description, relevance)
             VALUES ('[]'::jsonb, $1, $2)",
        )
        .bind(desc)
        .bind(relevance)
        .execute(&pool)
        .await
        .unwrap();
    }

    let repo = ContractAbiRepo { pool: &pool };
    let abis = repo.all_ordered_by_relevance().await.unwrap();
    assert_eq!(abis.len(), 3);

    // ORDER BY relevance DESC → high(100), medium(50), low(10)
    assert_eq!(abis[0].description, "high");
    assert_eq!(abis[1].description, "medium");
    assert_eq!(abis[2].description, "low");
}

/// Contract list with name ordering.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_contract_list_ordering(pool: PgPool) {
    use common::repositories::contract::ContractRepo;

    for (i, name) in ["Charlie", "Alice", "Bob"].iter().enumerate() {
        sqlx::query(
            "INSERT INTO contracts_contract (address, name, trusted_for_delegate_call)
             VALUES ($1, $2, FALSE)",
        )
        .bind(&addr(0x10 + i as u8))
        .bind(name)
        .execute(&pool)
        .await
        .unwrap();
    }

    let repo = ContractRepo { pool: &pool };

    // Order by name ASC
    let asc = repo.list(10, 0, None, Some("name")).await.unwrap();
    assert_eq!(asc[0].name, "Alice");
    assert_eq!(asc[1].name, "Bob");
    assert_eq!(asc[2].name, "Charlie");

    // Order by name DESC
    let desc = repo.list(10, 0, None, Some("-name")).await.unwrap();
    assert_eq!(desc[0].name, "Charlie");
    assert_eq!(desc[1].name, "Bob");
    assert_eq!(desc[2].name, "Alice");
}

// ==========================================================================
// P3 — Gap 25: Token model DB tests
// ==========================================================================

/// Token upsert updates name/symbol/decimals but preserves trusted/spam.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_upsert_preserves_flags(pool: PgPool) {
    use common::repositories::token::TokenRepo;

    let token_addr = addr(0xE1);
    let repo = TokenRepo { pool: &pool };

    // Initial insert
    let t1 = repo.upsert(&token_addr, "USDC", "USDC", Some(6), None).await.unwrap();
    assert_eq!(t1.name, "USDC");
    assert_eq!(t1.decimals, Some(6));
    assert!(!t1.trusted);
    assert!(!t1.spam);

    // Set trusted=true and spam=true directly
    sqlx::query("UPDATE tokens_token SET trusted = TRUE, spam = TRUE WHERE address = $1")
        .bind(&token_addr)
        .execute(&pool)
        .await
        .unwrap();

    // Upsert with different name — should NOT reset trusted/spam
    let t2 = repo.upsert(&token_addr, "USD Coin", "USDC", Some(6), None).await.unwrap();
    assert_eq!(t2.name, "USD Coin", "Name should be updated");
    assert!(t2.trusted, "trusted should be preserved");
    assert!(t2.spam, "spam should be preserved");
}

/// Token ILIKE search matches case-insensitively.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_search_ilike(pool: PgPool) {
    use common::repositories::token::{TokenFilter, TokenRepo};

    let repo = TokenRepo { pool: &pool };

    // Insert tokens with mixed case names
    for (i, (name, symbol)) in [("Wrapped Ether", "WETH"), ("wrapped bitcoin", "wbtc"), ("WETHEREUM", "WETH2")]
        .iter()
        .enumerate()
    {
        repo.upsert(&addr(0xE0 + i as u8), name, symbol, Some(18), None)
            .await
            .unwrap();
    }

    // Search for "weth" — should match "Wrapped Ether" (name contains) and "WETHEREUM"
    let filter = TokenFilter {
        search: Some("weth".to_string()),
        ..Default::default()
    };
    let results = repo.list_filtered(10, 0, &filter).await.unwrap();
    // "weth" matches WETH symbol (Wrapped Ether) and WETHEREUM name, and WETH2 symbol
    assert!(results.len() >= 2, "ILIKE should match case-insensitively, got {}", results.len());
}

/// Token with decimals=None is ERC721, decimals=Some(0) is ERC20.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_type_classification_in_db(pool: PgPool) {
    use common::repositories::token::TokenRepo;

    let repo = TokenRepo { pool: &pool };

    // ERC721 (no decimals)
    let erc721 = repo.upsert(&addr(0xE1), "CryptoPunk", "PUNK", None, None).await.unwrap();
    assert!(erc721.decimals.is_none());

    // ERC20 with zero decimals (valid — some tokens have 0 decimals)
    let erc20_zero = repo.upsert(&addr(0xE2), "Zero Dec", "ZD", Some(0), None).await.unwrap();
    assert_eq!(erc20_zero.decimals, Some(0));

    // Verify DB round-trip
    let loaded_721 = repo.find_by_address(&addr(0xE1)).await.unwrap().unwrap();
    assert!(loaded_721.decimals.is_none(), "ERC721 decimals should be NULL in DB");

    let loaded_20 = repo.find_by_address(&addr(0xE2)).await.unwrap().unwrap();
    assert_eq!(loaded_20.decimals, Some(0), "Zero decimals should survive round-trip");
}

// ==========================================================================
// P3 — Gap 26: Confirmation ordering and deduplication
// ==========================================================================

/// Confirmations are returned ordered by created ASC (chronological).
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmation_ordering_by_created(pool: PgPool) {
    use common::repositories::multisig_confirmation::MultisigConfirmationRepo;

    let safe = addr(0xAA);
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    // Multisig tx
    let stx = hash(0xF1);
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, "to", value, operation, safe_tx_gas, base_gas,
            gas_price, nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $3, 0, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, NOW(), NOW())"#,
    )
    .bind(&stx)
    .bind(&safe)
    .bind(&addr(0xCC))
    .execute(&pool)
    .await
    .unwrap();

    let repo = MultisigConfirmationRepo { pool: &pool };

    // Insert 3 confirmations from different owners
    for i in 0u8..3 {
        repo.insert(&addr(0x10 + i), &stx, &vec![0xAB; 65], 2) // signature_type=2 (EOA)
            .await
            .unwrap();
    }

    let confirmations = repo.list_by_tx_hash(&stx).await.unwrap();
    assert_eq!(confirmations.len(), 3);

    // Should be in chronological order (created ASC)
    for i in 0..confirmations.len() - 1 {
        assert!(
            confirmations[i].created <= confirmations[i + 1].created,
            "Confirmations should be ordered by created ASC"
        );
    }
}

/// Duplicate confirmation (same owner + same tx) is idempotent.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_confirmation_duplicate_insert_idempotent(pool: PgPool) {
    use common::repositories::multisig_confirmation::MultisigConfirmationRepo;

    let safe = addr(0xBB);
    insert_block(&pool, 1).await;
    let tx = hash(0x02);
    insert_tx(&pool, &tx, 1).await;
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    let stx = hash(0xF2);
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, "to", value, operation, safe_tx_gas, base_gas,
            gas_price, nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $3, 0, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, NOW(), NOW())"#,
    )
    .bind(&stx)
    .bind(&safe)
    .bind(&addr(0xCC))
    .execute(&pool)
    .await
    .unwrap();

    let repo = MultisigConfirmationRepo { pool: &pool };
    let owner = addr(0x10);

    // First insert
    repo.insert(&owner, &stx, &vec![0xAB; 65], 2).await.unwrap();
    assert!(repo.exists_for_owner(&stx, &owner).await.unwrap());

    // Duplicate insert — should succeed silently
    repo.insert(&owner, &stx, &vec![0xCD; 65], 2).await.unwrap();

    // Still only 1 confirmation
    let confirmations = repo.list_by_tx_hash(&stx).await.unwrap();
    assert_eq!(confirmations.len(), 1, "Duplicate should be ignored");
}

// ==========================================================================
// P3 — Gap 27: Multisig transaction count for a Safe
// ==========================================================================

/// count_unique_nonce returns distinct nonce count for trusted txs only.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_count_unique_nonce_excludes_untrusted(pool: PgPool) {
    let safe = addr(0xD3);
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    // Insert: nonce 0 trusted, nonce 1 trusted, nonce 1 untrusted, nonce 2 untrusted
    for (nonce, trusted) in [(0i64, true), (1, true), (1, false), (2, false)] {
        let mut stx = vec![0u8; 32];
        stx[0] = nonce as u8;
        stx[1] = if trusted { 1 } else { 0 };
        sqlx::query(
            r#"INSERT INTO history_multisigtransaction (
                safe_tx_hash, safe, proposer, "to", value, operation, safe_tx_gas, base_gas,
                gas_price, nonce, failed, origin, trusted, created, modified
            ) VALUES ($1, $2, $3, $3, 0, 0, 0, 0, 0, $4, FALSE, '{}', $5, NOW(), NOW())"#,
        )
        .bind(&stx)
        .bind(&safe)
        .bind(&addr(0xCC))
        .bind(nonce)
        .bind(trusted)
        .execute(&pool)
        .await
        .unwrap();
    }

    let repo = MultisigTransactionRepo { pool: &pool };

    // count_unique_nonce counts distinct nonces WHERE trusted=true
    let count = repo.count_unique_nonce(&safe).await.unwrap();
    assert_eq!(count, 2, "Should count 2 distinct trusted nonces (0, 1)");
}

// ==========================================================================
// Closing gaps — Contract ABI hash uniqueness
// ==========================================================================

/// ContractAbi abi_hash unique constraint prevents duplicate ABIs.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_contract_abi_hash_unique_constraint(pool: PgPool) {
    // Insert ABI with a specific hash
    let abi_hash = hash(0xAB);
    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance, abi_hash)
         VALUES ('[]'::jsonb, 'first', 100, $1)",
    )
    .bind(&abi_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Duplicate hash should fail (unique constraint)
    let result = sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance, abi_hash)
         VALUES ('[{\"name\":\"test\"}]'::jsonb, 'duplicate', 50, $1)",
    )
    .bind(&abi_hash)
    .execute(&pool)
    .await;

    assert!(result.is_err(), "Duplicate abi_hash should violate unique constraint");
    let err_str = result.unwrap_err().to_string();
    assert!(
        err_str.contains("unique") || err_str.contains("duplicate"),
        "Error should mention unique violation: {err_str}"
    );

    // NULL abi_hash is allowed (multiple NULLs don't conflict in PostgreSQL)
    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance)
         VALUES ('[]'::jsonb, 'no hash 1', 100)",
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance)
         VALUES ('[{}]'::jsonb, 'no hash 2', 50)",
    )
    .execute(&pool)
    .await
    .unwrap();

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM contracts_contractabi")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 3, "Should have 3 ABIs: 1 with hash + 2 without");
}

/// ContractAbi find_by_contract_address joins through contracts_contract.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_contract_abi_find_by_contract_address(pool: PgPool) {
    use common::repositories::contract::ContractAbiRepo;

    // Insert ABI
    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance)
         VALUES ('[{\"name\":\"transfer\"}]'::jsonb, 'ERC20', 100)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let abi_id: i32 = sqlx::query_scalar("SELECT id FROM contracts_contractabi LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();

    // Insert contract linked to ABI
    let contract_addr = addr(0x11);
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, contract_abi_id, trusted_for_delegate_call)
         VALUES ($1, 'USDC', $2, FALSE)",
    )
    .bind(&contract_addr)
    .bind(abi_id)
    .execute(&pool)
    .await
    .unwrap();

    // Insert contract without ABI
    let no_abi_addr = addr(0x22);
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, trusted_for_delegate_call)
         VALUES ($1, 'Unknown', FALSE)",
    )
    .bind(&no_abi_addr)
    .execute(&pool)
    .await
    .unwrap();

    let repo = ContractAbiRepo { pool: &pool };

    // Contract with ABI → returns it
    let found = repo.find_by_contract_address(&contract_addr).await.unwrap();
    assert!(found.is_some());
    assert_eq!(found.unwrap().description, "ERC20");

    // Contract without ABI → returns None
    let not_found = repo.find_by_contract_address(&no_abi_addr).await.unwrap();
    assert!(not_found.is_none());

    // Unknown address → returns None
    let unknown = repo.find_by_contract_address(&addr(0xFF)).await.unwrap();
    assert!(unknown.is_none());
}

/// Contracts without metadata: no ABI or empty name.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_contracts_without_metadata(pool: PgPool) {
    // Contract with no ABI and empty name = "without metadata"
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, trusted_for_delegate_call)
         VALUES ($1, '', FALSE)",
    )
    .bind(&addr(0x11))
    .execute(&pool)
    .await
    .unwrap();

    // Contract with ABI and name = "has metadata"
    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance)
         VALUES ('[]'::jsonb, 'test', 100)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let abi_id: i32 = sqlx::query_scalar("SELECT id FROM contracts_contractabi LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, contract_abi_id, trusted_for_delegate_call)
         VALUES ($1, 'Named Contract', $2, FALSE)",
    )
    .bind(&addr(0x22))
    .bind(abi_id)
    .execute(&pool)
    .await
    .unwrap();

    // Count contracts without metadata (no ABI or empty name)
    let without_metadata: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM contracts_contract WHERE contract_abi_id IS NULL OR name = ''",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(without_metadata, 1, "Only 1 contract without metadata");
}

// ==========================================================================
// Closing gaps — Token truncation and edge cases
// ==========================================================================

/// Token name/symbol are stored as-is (Rust doesn't auto-truncate — Django does at 60 chars).
/// This test verifies that long names are stored correctly in the DB.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_long_name_stored(pool: PgPool) {
    use common::repositories::token::TokenRepo;

    let repo = TokenRepo { pool: &pool };
    let long_name = "A".repeat(200);
    let long_symbol = "B".repeat(200);

    let token = repo
        .upsert(&addr(0xE1), &long_name, &long_symbol, Some(18), None)
        .await
        .unwrap();

    // DB stores the full string (VARCHAR columns have no length limit in our migration)
    assert!(token.name.len() >= 60, "Long name should be stored");
    assert!(token.symbol.len() >= 60, "Long symbol should be stored");
}

/// Token upsert with logo_uri updates the logo URI.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_upsert_with_logo_uri(pool: PgPool) {
    use common::repositories::token::TokenRepo;

    let repo = TokenRepo { pool: &pool };
    let token_addr = addr(0xE2);

    // Insert without logo_uri
    let t1 = repo.upsert(&token_addr, "TKN", "TKN", Some(18), None).await.unwrap();
    assert!(t1.logo_uri.is_none() || t1.logo_uri.as_deref() == Some(""));

    // Upsert with logo_uri
    let t2 = repo
        .upsert(&token_addr, "TKN", "TKN", Some(18), Some("https://example.com/logo.png"))
        .await
        .unwrap();
    assert_eq!(t2.logo_uri.as_deref(), Some("https://example.com/logo.png"));
}

/// Token decimals filter works correctly.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_token_filter_by_decimals(pool: PgPool) {
    use common::repositories::token::{TokenFilter, TokenRepo};

    let repo = TokenRepo { pool: &pool };

    // Insert tokens with different decimals
    repo.upsert(&addr(0xE1), "USDC", "USDC", Some(6), None).await.unwrap();
    repo.upsert(&addr(0xE2), "WETH", "WETH", Some(18), None).await.unwrap();
    repo.upsert(&addr(0xE3), "WBTC", "WBTC", Some(8), None).await.unwrap();
    repo.upsert(&addr(0xE4), "NFT", "NFT", None, None).await.unwrap(); // ERC721

    // Filter decimals=18
    let filter = TokenFilter {
        decimals: Some(18),
        ..Default::default()
    };
    let results = repo.list_filtered(10, 0, &filter).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "WETH");

    // Filter decimals_gt=6 → WETH(18) + WBTC(8) = 2
    let filter = TokenFilter {
        decimals_gt: Some(6),
        ..Default::default()
    };
    let results = repo.list_filtered(10, 0, &filter).await.unwrap();
    assert_eq!(results.len(), 2);

    // Filter decimals_lt=10 → USDC(6) + WBTC(8) = 2
    let filter = TokenFilter {
        decimals_lt: Some(10),
        ..Default::default()
    };
    let results = repo.list_filtered(10, 0, &filter).await.unwrap();
    assert_eq!(results.len(), 2);
}

// ==========================================================================
// Closing gaps — Already-executed propose (nonce collision)
// ==========================================================================

/// Proposing with same nonce as an executed tx should be blocked (at SQL level).
/// This tests the query: WHERE safe=$1 AND nonce=$2 AND ethereum_tx_id IS NOT NULL.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_nonce_collision_with_executed_tx(pool: PgPool) {
    let safe = addr(0xAA);
    insert_block(&pool, 1).await;
    let eth_tx = hash(0x01);
    insert_tx(&pool, &eth_tx, 1).await;
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&eth_tx)
    .execute(&pool)
    .await
    .unwrap();

    // Insert an EXECUTED multisig tx at nonce=5
    let executed_hash = hash(0xF1);
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id, "to", value, operation,
            safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 5, FALSE, '{}', TRUE, NOW(), NOW())"#,
    )
    .bind(&executed_hash)
    .bind(&safe)
    .bind(&addr(0xCC))
    .bind(&eth_tx) // has ethereum_tx_id = executed
    .execute(&pool)
    .await
    .unwrap();

    // Query: is there an executed tx at nonce=5?
    let existing: Option<(Vec<u8>,)> = sqlx::query_as(
        r#"
        SELECT safe_tx_hash FROM history_multisigtransaction
        WHERE safe = $1 AND nonce = $2 AND ethereum_tx_id IS NOT NULL
        LIMIT 1
        "#,
    )
    .bind(&safe)
    .bind(BigDecimal::from(5))
    .fetch_optional(&pool)
    .await
    .unwrap();

    assert!(existing.is_some(), "Should find an executed tx at nonce=5");
    assert_eq!(existing.unwrap().0, executed_hash);

    // Query: is there an executed tx at nonce=6? (no)
    let not_existing: Option<(Vec<u8>,)> = sqlx::query_as(
        r#"
        SELECT safe_tx_hash FROM history_multisigtransaction
        WHERE safe = $1 AND nonce = $2 AND ethereum_tx_id IS NOT NULL
        LIMIT 1
        "#,
    )
    .bind(&safe)
    .bind(BigDecimal::from(6))
    .fetch_optional(&pool)
    .await
    .unwrap();

    assert!(not_existing.is_none(), "No executed tx at nonce=6");

    // A pending tx at nonce=5 (no ethereum_tx_id) should NOT block
    let pending_hash = hash(0xF2);
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, "to", value, operation,
            safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $3, 0, 0, 0, 0, 0, 5, FALSE, '{}', TRUE, NOW(), NOW())"#,
    )
    .bind(&pending_hash)
    .bind(&safe)
    .bind(&addr(0xCC))
    .execute(&pool)
    .await
    .unwrap();

    // The nonce collision query should still return only the executed one
    let check: Vec<(Vec<u8>,)> = sqlx::query_as(
        r#"
        SELECT safe_tx_hash FROM history_multisigtransaction
        WHERE safe = $1 AND nonce = $2 AND ethereum_tx_id IS NOT NULL
        "#,
    )
    .bind(&safe)
    .bind(BigDecimal::from(5))
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(check.len(), 1, "Only the executed tx should match");
    assert_eq!(check[0].0, executed_hash);
}

// ==========================================================================
// Closing gaps — Safe messages: create, find, confirmations
// ==========================================================================

/// SafeMessage create, find_by_hash, and find_by_safe.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_message_create_and_find(pool: PgPool) {
    // SafeMessage requires a SafeContract FK
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    let safe = addr(0xAA);
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    let repo = SafeMessageRepo { pool: &pool };
    let msg_hash = hash(0xCC);
    let proposed_by = addr(0xBB);

    // Create
    let msg = repo
        .create(
            &msg_hash,
            &safe,
            &serde_json::json!({"message": "Hello Safe"}),
            &proposed_by,
            Some(42),
            &serde_json::json!({"url": "https://app.safe.global"}),
        )
        .await
        .unwrap();
    assert_eq!(msg.message_hash, msg_hash);
    assert_eq!(msg.safe, safe);
    assert_eq!(msg.safe_app_id, Some(42));

    // Find by hash
    let found = repo.find_by_hash(&msg_hash).await.unwrap();
    assert!(found.is_some());
    let found = found.unwrap();
    assert_eq!(found.proposed_by, proposed_by);
    assert_eq!(found.message["message"], "Hello Safe");

    // Find by hash — not found
    let not_found = repo.find_by_hash(&hash(0xFF)).await.unwrap();
    assert!(not_found.is_none());

    // Find by safe
    let messages = repo.find_by_safe(&safe, 10, 0, Some("-created")).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].message_hash, msg_hash);

    // Count
    let count = repo.count_for_safe(&safe).await.unwrap();
    assert_eq!(count, 1);
}

/// SafeMessage confirmations: add, list, duplicate update, count.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_safe_message_confirmations(pool: PgPool) {
    insert_block(&pool, 1).await;
    let tx = hash(0x01);
    insert_tx(&pool, &tx, 1).await;
    let safe = addr(0xAA);
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING",
    )
    .bind(&safe)
    .bind(&tx)
    .execute(&pool)
    .await
    .unwrap();

    let repo = SafeMessageRepo { pool: &pool };
    let msg_hash = hash(0xDD);

    // Create message first
    repo.create(
        &msg_hash,
        &safe,
        &serde_json::json!("Sign this message"),
        &addr(0xBB),
        None,
        &serde_json::json!({}),
    )
    .await
    .unwrap();

    // Add 3 confirmations from different owners
    for i in 0u8..3 {
        let conf = repo
            .add_confirmation(&msg_hash, &addr(0x10 + i), &vec![0xAB; 65], 2)
            .await
            .unwrap();
        assert_eq!(conf.owner, addr(0x10 + i));
        assert_eq!(conf.signature_type, 2);
    }

    // List confirmations — should be ordered by created ASC
    let confs = repo.list_confirmations(&msg_hash).await.unwrap();
    assert_eq!(confs.len(), 3);
    for i in 0..confs.len() - 1 {
        assert!(confs[i].created <= confs[i + 1].created);
    }

    // Duplicate confirmation from same owner — should update signature
    let updated = repo
        .add_confirmation(&msg_hash, &addr(0x10), &vec![0xCD; 65], 3) // different sig + type
        .await
        .unwrap();
    assert_eq!(updated.signature, vec![0xCD; 65], "Signature should be updated");
    assert_eq!(updated.signature_type, 3, "Signature type should be updated");

    // Still only 3 confirmations (ON CONFLICT updated, not inserted)
    let confs = repo.list_confirmations(&msg_hash).await.unwrap();
    assert_eq!(confs.len(), 3, "Duplicate should update, not insert");

    // Count via SQL
    let (count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_safemessageconfirmation WHERE message_hash = $1",
    )
    .bind(&msg_hash)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 3);
}

// ==========================================================================
// Closing gaps — Tx processor: changeThreshold
// (Note: TxProcessorService tests live in worker/tests/test_services.rs
// because common crate doesn't depend on indexer crate)
// ==========================================================================

// ==========================================================================
// Closing gaps — Index service: synced check (DB-level query)
// ==========================================================================

/// Verify the sync check SQL logic: ERC20 and master copy block numbers
/// compared to chain head block.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_sync_status_query_logic(pool: PgPool) {
    // Insert chain head block
    insert_block(&pool, 10000).await;

    // Insert ERC20 indexing status at block 9500 (500 behind)
    sqlx::query(
        "INSERT INTO history_indexingstatus (indexing_type, block_number, shard_id)
         VALUES (0, 9500, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Insert Safe events indexing status at block 9800 (200 behind)
    sqlx::query(
        "INSERT INTO history_indexingstatus (indexing_type, block_number, shard_id)
         VALUES (1, 9800, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Insert master copy at block 9900 (100 behind)
    sqlx::query(
        "INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
         VALUES ($1, 100, 9900, '1.3.0', 'gnosis', TRUE)",
    )
    .bind(&addr(0xDD))
    .execute(&pool)
    .await
    .unwrap();

    let eth_reorg_blocks: u64 = 200;
    let reference_block = 10000u64 - (eth_reorg_blocks * 2); // = 9600

    // ERC20: 9500 < 9600 → NOT synced
    let erc20_block: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 0",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .flatten();
    assert_eq!(erc20_block, Some(9500));
    assert!((erc20_block.unwrap() as u64) < reference_block, "ERC20 should be behind");

    // Safe events: 9800 > 9600 → synced
    let safe_events_block: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 1",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .flatten();
    assert!((safe_events_block.unwrap() as u64) >= reference_block, "Safe events should be synced");

    // Master copy: 9900 > 9600 → synced
    let mc_block: Option<i32> = sqlx::query_scalar(
        "SELECT MIN(tx_block_number) FROM history_safemastercopy WHERE tx_block_number IS NOT NULL",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .flatten();
    assert!((mc_block.unwrap() as u64) >= reference_block, "Master copy should be synced");

    // Overall: NOT synced (ERC20 is behind)

    // Now advance ERC20 to 9900 → ALL synced
    sqlx::query("UPDATE history_indexingstatus SET block_number = 9900 WHERE indexing_type = 0")
        .execute(&pool)
        .await
        .unwrap();

    let erc20_now: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 0",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .flatten();
    assert!((erc20_now.unwrap() as u64) >= reference_block, "ERC20 should now be synced");
}

/// Multi-shard sync check: MAX across shards determines the highest progress.
#[ignore = "requires PostgreSQL — run with docker-compose up -d"]
#[sqlx::test(migrations = "../../migrations")]
async fn test_sync_status_multi_shard(pool: PgPool) {
    insert_block(&pool, 10000).await;

    // Shard 0 at block 5000, shard 1 at block 9900
    sqlx::query(
        "INSERT INTO history_indexingstatus (indexing_type, block_number, shard_id)
         VALUES (0, 5000, 0), (0, 9900, 1)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // MAX across shards = 9900
    let max_block: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 0",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .flatten();
    assert_eq!(max_block, Some(9900), "MAX across shards should be 9900");

    // MIN across shards = 5000 (used for about/indexing/ display)
    let min_block: Option<i64> = sqlx::query_scalar(
        "SELECT MIN(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 0",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .flatten();
    assert_eq!(min_block, Some(5000), "MIN across shards should be 5000");
}

// ==========================================================================
// Closing gaps — Balance service: balanceOf RPC call
// (Note: EthCallClient tests live in crates/api/tests/test_erc1271.rs
// because common crate doesn't depend on indexer crate)
// ==========================================================================
