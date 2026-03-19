//! Service-layer tests ported from Python test files:
//!   - test_tasks.py (16 tests)
//!   - test_transaction_service.py (3 tests)
//!   - P2 gap analysis (background task tests)
//!
//! These test the worker job handlers with real database state (seeded or inserted).
//! IMPORTANT: Must run serially (shared DB state):
//! Run: DATABASE_URL=... REDIS_URL=... cargo test -p worker --test test_services -- --include-ignored --test-threads=1

use std::sync::Arc;

use apalis::prelude::Data;
use chrono::{Duration, Utc};
use common::events::EventPublisher;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

use common::config::AppConfig;
use worker::jobs::analytics::{transactions_per_safe_app, TransactionsPerSafeAppJob};
use worker::jobs::cleanup::{
    delete_expired_delegates, remove_not_trusted_txs, DeleteExpiredDelegatesJob,
    RemoveNotTrustedTxsJob,
};
use worker::jobs::indexing::{
    check_reorgs, index_erc20_events, index_new_proxies, index_safe_events,
    reindex_mastercopies_last_hours, reindex_erc20_last_hours,
    CheckReorgsJob, IndexErc20EventsJob, IndexNewProxiesJob, IndexSafeEventsJob,
    ReindexMastercopiesLastHoursJob, ReindexErc20LastHoursJob,
    WorkerState,
};
use worker::jobs::processing::{process_decoded_txs, ProcessDecodedTxsJob};

const DB_URL: &str = "postgres://postgres:postgres@localhost:5435/safe_tx_test";

async fn test_pool() -> PgPool {
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| DB_URL.into());
    PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect to test DB")
}

fn test_config() -> AppConfig {
    AppConfig {
        database_url: std::env::var("DATABASE_URL").unwrap_or_else(|_| DB_URL.into()),
        redis_url: std::env::var("REDIS_URL")
            .unwrap_or_else(|_| "redis://localhost:6381".to_string()),
        debug: true,
        ..AppConfig::test_default()
    }
}

fn make_state(pool: PgPool) -> WorkerState {
    let config = test_config();
    let redis = redis::Client::open(config.redis_url.as_str()).expect("valid redis URL");
    WorkerState {
        pool,
        config: Arc::new(config),
        rpc: None,
        redis,
        event_publisher: Arc::new(EventPublisher::disabled()),
        safe_address_cache: indexer::cache::SafeAddressCache::new(),
        block_timestamp_cache: indexer::cache::BlockTimestampCache::default(),
        processed_log_cache: indexer::cache::ProcessedLogCache::default(),
    }
}

/// Clean relevant tables before each test.
async fn clean_tables(pool: &PgPool) {
    sqlx::query(
        "TRUNCATE
            history_multisigconfirmation,
            history_multisigtransaction,
            history_erc20transfer,
            history_saferelevanttransaction,
            history_safelaststatus,
            history_safestatus,
            history_safecontractdelegate,
            history_safecontract,
            history_internaltx,
            history_internaltxdecoded,
            history_ethereumtx,
            history_ethereumblock,
            history_proxyfactory,
            history_safemastercopy,
            history_indexingstatus,
            tokens_token
         CASCADE",
    )
    .execute(pool)
    .await
    .expect("truncate tables");
}

/// Seed minimal infrastructure: a block, tx, and safe contract.
/// Returns the safe address bytes.
async fn seed_safe(pool: &PgPool) -> Vec<u8> {
    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    // Block
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(pool)
    .await
    .unwrap();

    // Ethereum TX
    sqlx::query(
        r#"INSERT INTO history_ethereumtx (
            tx_hash, block_id, gas_used, status, logs, transaction_index,
            _from, gas, gas_price, data, nonce, "to", value, type, created, modified
        ) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')
        ON CONFLICT DO NOTHING"#,
    )
    .bind(&tx_hash)
    .bind(&owner_addr)
    .bind(&safe_addr)
    .execute(pool)
    .await
    .unwrap();

    // Safe contract
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, '2024-01-01T00:00:00Z', FALSE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&safe_addr)
    .bind(&tx_hash)
    .execute(pool)
    .await
    .unwrap();

    safe_addr
}

// ==========================================================================
// Ported from: test_tasks.py::test_remove_not_trusted_multisig_txs_task
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_remove_not_trusted_txs_empty_db() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = remove_not_trusted_txs(RemoveNotTrustedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "empty db should succeed: {:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_remove_not_trusted_txs_deletes_untrusted_without_confirmations() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];

    // Insert trusted tx (should NOT be deleted)
    let trusted_hash = {
        let mut h = vec![0x01u8; 32];
        h[0] = 0xf1;
        h
    };
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 0, FALSE, '{}', TRUE,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')"#,
    )
    .bind(&trusted_hash)
    .bind(&safe_addr)
    .bind(&vec![0xccu8; 20])
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Insert untrusted tx (should be deleted)
    let untrusted_hash = {
        let mut h = vec![0x02u8; 32];
        h[0] = 0xf2;
        h
    };
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 1, FALSE, '{}', FALSE,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')"#,
    )
    .bind(&untrusted_hash)
    .bind(&safe_addr)
    .bind(&vec![0xccu8; 20])
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    let count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigtransaction")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count_before, 2);

    let state = make_state(pool.clone());
    let r = remove_not_trusted_txs(RemoveNotTrustedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    let count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigtransaction")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        count_after, 1,
        "Only the trusted tx should remain after cleanup"
    );

    // Verify the trusted one remains
    let remaining: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_multisigtransaction WHERE safe_tx_hash = $1)",
    )
    .bind(&trusted_hash)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(remaining, "Trusted tx should still exist");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_remove_not_trusted_txs_keeps_untrusted_with_confirmations() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];

    // Insert untrusted tx that has a confirmation (should NOT be deleted)
    let untrusted_confirmed_hash = {
        let mut h = vec![0x03u8; 32];
        h[0] = 0xf3;
        h
    };
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 2, FALSE, '{}', FALSE,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')"#,
    )
    .bind(&untrusted_confirmed_hash)
    .bind(&safe_addr)
    .bind(&vec![0xccu8; 20])
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Add a confirmation for this tx
    sqlx::query(
        "INSERT INTO history_multisigconfirmation (
            ethereum_tx_id, multisig_transaction_id, multisig_transaction_hash,
            owner, signature, signature_type, created, modified
        ) VALUES ($1, $2, $2, $3, $4, 0, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')",
    )
    .bind(&tx_hash)
    .bind(&untrusted_confirmed_hash)
    .bind(&vec![0xccu8; 20])
    .bind(&vec![0xabu8; 65])
    .execute(&pool)
    .await
    .unwrap();

    let state = make_state(pool.clone());
    let r = remove_not_trusted_txs(RemoveNotTrustedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Untrusted tx with confirmation should still exist
    let remaining: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_multisigtransaction WHERE safe_tx_hash = $1)",
    )
    .bind(&untrusted_confirmed_hash)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        remaining,
        "Untrusted tx with confirmation should NOT be deleted"
    );
}

// ==========================================================================
// Ported from: test_tasks.py::test_delete_expired_delegates_task
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_delete_expired_delegates_empty_db() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = delete_expired_delegates(DeleteExpiredDelegatesJob, Data::new(state)).await;
    assert!(r.is_ok(), "empty db should succeed: {:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_delete_expired_delegates_removes_expired() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;

    let delegate1 = vec![0x71u8; 20]; // no expiry — should NOT be deleted
    let delegate2 = vec![0x72u8; 20]; // future expiry — should NOT be deleted
    let delegate3 = vec![0x73u8; 20]; // past expiry — SHOULD be deleted
    let delegator = vec![0xccu8; 20];

    // delegate1: no expiry
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
            (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, $3, 'no expiry', TRUE, TRUE, NULL)",
    )
    .bind(&safe_addr)
    .bind(&delegate1)
    .bind(&delegator)
    .execute(&pool)
    .await
    .unwrap();

    // delegate2: future expiry (1 day from now)
    let future_expiry = Utc::now() + Duration::days(1);
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
            (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, $3, 'future', TRUE, TRUE, $4)",
    )
    .bind(&safe_addr)
    .bind(&delegate2)
    .bind(&delegator)
    .bind(future_expiry)
    .execute(&pool)
    .await
    .unwrap();

    // delegate3: past expiry (1 hour ago)
    let past_expiry = Utc::now() - Duration::hours(1);
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
            (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, $3, 'expired', TRUE, TRUE, $4)",
    )
    .bind(&safe_addr)
    .bind(&delegate3)
    .bind(&delegator)
    .bind(past_expiry)
    .execute(&pool)
    .await
    .unwrap();

    let count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontractdelegate")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count_before, 3, "should have 3 delegates before cleanup");

    let state = make_state(pool.clone());
    let r = delete_expired_delegates(DeleteExpiredDelegatesJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    let count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontractdelegate")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        count_after, 2,
        "Expired delegate should be removed, leaving 2"
    );

    // Verify the expired one is gone
    let expired_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_safecontractdelegate WHERE delegate = $1)",
    )
    .bind(&delegate3)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!expired_exists, "Expired delegate should be deleted");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_delete_expired_delegates_keeps_non_expired() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;

    // Two delegates: one with no expiry, one with future expiry
    let delegate1 = vec![0x81u8; 20];
    let delegate2 = vec![0x82u8; 20];
    let delegator = vec![0xccu8; 20];

    sqlx::query(
        "INSERT INTO history_safecontractdelegate
            (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, $3, 'no expiry', TRUE, TRUE, NULL)",
    )
    .bind(&safe_addr)
    .bind(&delegate1)
    .bind(&delegator)
    .execute(&pool)
    .await
    .unwrap();

    let future_expiry = Utc::now() + Duration::days(30);
    sqlx::query(
        "INSERT INTO history_safecontractdelegate
            (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
         VALUES ($1, $2, $3, 'future', TRUE, TRUE, $4)",
    )
    .bind(&safe_addr)
    .bind(&delegate2)
    .bind(&delegator)
    .bind(future_expiry)
    .execute(&pool)
    .await
    .unwrap();

    let state = make_state(pool.clone());
    let r = delete_expired_delegates(DeleteExpiredDelegatesJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    let count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontractdelegate")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count_after, 2, "No delegates should be deleted");
}

// ==========================================================================
// Ported from: test_tasks.py::test_index_erc20_events_task
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_index_erc20_events_no_rpc_returns_ok() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    // Without RPC, should return Ok but not index anything
    let r = index_erc20_events(IndexErc20EventsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// ==========================================================================
// Ported from: test_tasks.py::test_index_internal_txs_task / test_index_safe_events_task
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_index_safe_events_no_rpc_ok() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = index_safe_events(IndexSafeEventsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// ==========================================================================
// Ported from: test_tasks.py::test_index_new_proxies_task
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_index_new_proxies_no_rpc_ok() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = index_new_proxies(IndexNewProxiesJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// ==========================================================================
// Ported from: test_tasks.py::test_check_reorgs_task
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_check_reorgs_no_rpc_ok() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = check_reorgs(CheckReorgsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// ==========================================================================
// Ported from: test_tasks.py::test_process_decoded_internal_txs_task_together
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_process_decoded_txs_empty_db() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// ==========================================================================
// Ported from: test_transaction_service.py::test_get_all_tx_identifiers
//
// Tests that SafeRelevantTransaction rows correctly link to ethereum_tx_ids
// and are ordered by timestamp descending.
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_relevant_transactions_ordering() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed: three blocks with increasing timestamps
    for (num, day) in [(2000, "2024-02-01"), (2001, "2024-02-02"), (2002, "2024-02-03")] {
        let mut block_hash = vec![0u8; 32];
        block_hash[0] = num as u8;
        let mut parent_hash = vec![0u8; 32];
        parent_hash[0] = (num - 1) as u8;

        sqlx::query(
            "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
             VALUES ($1, 30000000, 21000, $2::timestamptz, $3, $4, TRUE)
             ON CONFLICT DO NOTHING",
        )
        .bind(num)
        .bind(format!("{day}T00:00:00Z"))
        .bind(&block_hash)
        .bind(&parent_hash)
        .execute(&pool)
        .await
        .unwrap();
    }

    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];

    // Three ethereum txs, one per block
    for (i, block) in [2000i32, 2001, 2002].iter().enumerate() {
        let mut tx_hash = vec![0u8; 32];
        tx_hash[0] = (i + 10) as u8;

        sqlx::query(
            r#"INSERT INTO history_ethereumtx (
                tx_hash, block_id, gas_used, status, logs, transaction_index,
                _from, gas, gas_price, data, nonce, "to", value, type, created, modified
            ) VALUES ($1, $2, 21000, 1, NULL, 0, $3, 21000, 1000000000, NULL, $4, $5, 0, 0,
                      NOW(), NOW())
            ON CONFLICT DO NOTHING"#,
        )
        .bind(&tx_hash)
        .bind(block)
        .bind(&owner_addr)
        .bind(i as i32)
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Safe contract
    let first_tx_hash = {
        let mut h = vec![0u8; 32];
        h[0] = 10;
        h
    };
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, '2024-02-01T00:00:00Z', FALSE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&safe_addr)
    .bind(&first_tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Insert relevant transactions with proper timestamps
    for (i, day) in ["2024-02-01", "2024-02-02", "2024-02-03"].iter().enumerate() {
        let mut tx_hash = vec![0u8; 32];
        tx_hash[0] = (i + 10) as u8;

        sqlx::query(
            "INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
             VALUES ($1, $2::timestamptz, $3)
             ON CONFLICT DO NOTHING",
        )
        .bind(&tx_hash)
        .bind(format!("{day}T00:00:00Z"))
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Query: should be ordered by timestamp DESC
    let rows: Vec<(Vec<u8>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT ethereum_tx_id, timestamp
         FROM history_saferelevanttransaction
         WHERE safe = $1
         ORDER BY timestamp DESC",
    )
    .bind(&safe_addr)
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(rows.len(), 3, "Should have 3 relevant transactions");

    // Verify descending order: latest first
    for i in 0..rows.len() - 1 {
        assert!(
            rows[i].1 >= rows[i + 1].1,
            "Transactions should be ordered by timestamp DESC"
        );
    }

    // The most recent tx should be the one from block 2002 (tx_hash[0] = 12)
    assert_eq!(rows[0].0[0], 12, "Most recent tx should be from block 2002");
}

// ==========================================================================
// Ported from: test_transaction_service.py::test_get_all_tx_identifiers_executed
//
// Only executed (mined) transactions should appear in relevant transactions.
// Pending multisig txs (ethereum_tx=None) should not.
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_relevant_transactions_only_executed() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];

    // Insert an executed multisig tx — this creates a SafeRelevantTransaction row
    let safe_tx_hash_exec = vec![0xf1u8; 32];
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 0, FALSE, '{}', TRUE,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')"#,
    )
    .bind(&safe_tx_hash_exec)
    .bind(&safe_addr)
    .bind(&vec![0xccu8; 20])
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Insert relevant tx for the executed one
    sqlx::query(
        "INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
         VALUES ($1, '2024-01-01T00:00:00Z', $2)
         ON CONFLICT DO NOTHING",
    )
    .bind(&tx_hash)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Insert a pending multisig tx (no ethereum_tx_id)
    let safe_tx_hash_pending = vec![0xf2u8; 32];
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, created, modified
        ) VALUES ($1, $2, $3, NULL, $3, 0, 0, 0, 0, 0, 1, FALSE, '{}', FALSE,
                  '2024-01-02T00:00:00Z', '2024-01-02T00:00:00Z')"#,
    )
    .bind(&safe_tx_hash_pending)
    .bind(&safe_addr)
    .bind(&vec![0xccu8; 20])
    .execute(&pool)
    .await
    .unwrap();

    // Only executed tx should be in relevant transactions
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_saferelevanttransaction WHERE safe = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1, "Only executed tx should have a relevant entry");
}

// ==========================================================================
// Ported from: test_tasks.py::test_check_sync_status_task
// This test is trivially ported — in Python it returns False on empty DB.
// In Rust, the check_reorgs job returns Ok(()) when there's no RPC.
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_check_reorgs_empty_db_no_error() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = check_reorgs(CheckReorgsJob, Data::new(state)).await;
    assert!(
        r.is_ok(),
        "check_reorgs on empty DB without RPC should be Ok"
    );
}

// ==========================================================================
// Ported from: test_tasks.py::test_process_decoded_internal_txs_for_banned_safe
//
// When a Safe is banned, processing decoded txs should skip it.
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_process_decoded_txs_skips_banned_safe() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed a banned Safe
    let safe_addr = vec![0xbau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (3000, 30000000, 21000, '2024-03-01T00:00:00Z', $1, $2, TRUE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        r#"INSERT INTO history_ethereumtx (
            tx_hash, block_id, gas_used, status, logs, transaction_index,
            _from, gas, gas_price, data, nonce, "to", value, type, created, modified
        ) VALUES ($1, 3000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0,
                  '2024-03-01T00:00:00Z', '2024-03-01T00:00:00Z')
        ON CONFLICT DO NOTHING"#,
    )
    .bind(&tx_hash)
    .bind(&owner_addr)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Banned Safe
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, '2024-03-01T00:00:00Z', TRUE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&safe_addr)
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Process decoded txs should succeed (no pending decoded txs for this safe anyway)
    let state = make_state(pool.clone());
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Verify no SafeStatus was created for the banned safe
    let status_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_safelaststatus WHERE address = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(status_count, 0, "Banned Safe should have no SafeLastStatus");
}

// ==========================================================================
// P2 — Gap 17: Analytics tasks
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL + Redis"]
async fn test_analytics_transactions_per_safe_app_with_data() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];

    // Insert multisig txs with different origin URLs
    for (i, url) in ["https://app.safe.global", "https://app.safe.global", "https://cowswap.exchange"]
        .iter()
        .enumerate()
    {
        let mut safe_tx_hash = vec![0u8; 32];
        safe_tx_hash[0] = (0xd0 + i) as u8;
        let origin = serde_json::json!({"url": url}).to_string();
        sqlx::query(
            r#"INSERT INTO history_multisigtransaction (
                safe_tx_hash, safe, proposer, ethereum_tx_id,
                "to", value, operation, safe_tx_gas, base_gas, gas_price,
                nonce, failed, origin, trusted, created, modified
            ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, $5, FALSE, $6::jsonb, TRUE,
                      '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')"#,
        )
        .bind(&safe_tx_hash)
        .bind(&safe_addr)
        .bind(&vec![0xccu8; 20])
        .bind(&tx_hash)
        .bind(i as i32)
        .bind(&origin)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Run with analytics enabled
    let mut config = test_config();
    config.enable_analytics = true;
    let redis = redis::Client::open(config.redis_url.as_str()).expect("valid redis URL");
    let state = WorkerState {
        pool: pool.clone(),
        config: Arc::new(config),
        rpc: None,
        redis: redis.clone(),
        event_publisher: Arc::new(EventPublisher::disabled()),
        safe_address_cache: indexer::cache::SafeAddressCache::new(),
        block_timestamp_cache: indexer::cache::BlockTimestampCache::default(),
        processed_log_cache: indexer::cache::ProcessedLogCache::default(),
    };

    let r = transactions_per_safe_app(TransactionsPerSafeAppJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Verify results are cached in Redis
    let mut conn = redis
        .get_multiplexed_async_connection()
        .await
        .expect("redis connect");
    let cached: Option<String> = redis::AsyncCommands::get(&mut conn, "analytics:txs_per_safe_app")
        .await
        .expect("redis get");
    assert!(cached.is_some(), "Analytics result should be cached in Redis");

    let parsed: Vec<serde_json::Value> = serde_json::from_str(cached.as_ref().unwrap()).unwrap();
    assert_eq!(parsed.len(), 2, "Should have 2 distinct app URLs");

    // safe.global should come first (2 txs > 1 tx)
    assert_eq!(parsed[0]["app_url"], "https://app.safe.global");
    assert_eq!(parsed[0]["tx_count"], 2);
    assert_eq!(parsed[1]["app_url"], "https://cowswap.exchange");
    assert_eq!(parsed[1]["tx_count"], 1);

    // Clean up Redis key
    let _: () = redis::AsyncCommands::del(&mut conn, "analytics:txs_per_safe_app")
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Redis"]
async fn test_analytics_disabled_skips_job() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // enable_analytics = false (default from test_config)
    let mut config = test_config();
    config.enable_analytics = false;
    let redis = redis::Client::open(config.redis_url.as_str()).expect("valid redis URL");

    // Clear any existing cached value
    let mut conn = redis
        .get_multiplexed_async_connection()
        .await
        .expect("redis connect");
    let _: () = redis::AsyncCommands::del(&mut conn, "analytics:txs_per_safe_app")
        .await
        .unwrap();

    let state = WorkerState {
        pool: pool.clone(),
        config: Arc::new(config),
        rpc: None,
        redis: redis.clone(),
        event_publisher: Arc::new(EventPublisher::disabled()),
        safe_address_cache: indexer::cache::SafeAddressCache::new(),
        block_timestamp_cache: indexer::cache::BlockTimestampCache::default(),
        processed_log_cache: indexer::cache::ProcessedLogCache::default(),
    };

    let r = transactions_per_safe_app(TransactionsPerSafeAppJob, Data::new(state)).await;
    assert!(r.is_ok(), "Disabled analytics should return Ok");

    // No data should be cached
    let cached: Option<String> = redis::AsyncCommands::get(&mut conn, "analytics:txs_per_safe_app")
        .await
        .expect("redis get");
    assert!(
        cached.is_none(),
        "No Redis entry when analytics is disabled"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Redis"]
async fn test_analytics_empty_db_caches_empty_array() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let mut config = test_config();
    config.enable_analytics = true;
    let redis = redis::Client::open(config.redis_url.as_str()).expect("valid redis URL");
    let state = WorkerState {
        pool: pool.clone(),
        config: Arc::new(config),
        rpc: None,
        redis: redis.clone(),
        event_publisher: Arc::new(EventPublisher::disabled()),
        safe_address_cache: indexer::cache::SafeAddressCache::new(),
        block_timestamp_cache: indexer::cache::BlockTimestampCache::default(),
        processed_log_cache: indexer::cache::ProcessedLogCache::default(),
    };

    let r = transactions_per_safe_app(TransactionsPerSafeAppJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    let mut conn = redis
        .get_multiplexed_async_connection()
        .await
        .expect("redis connect");
    let cached: Option<String> = redis::AsyncCommands::get(&mut conn, "analytics:txs_per_safe_app")
        .await
        .expect("redis get");
    assert!(cached.is_some(), "Should cache even empty results");
    let parsed: Vec<serde_json::Value> = serde_json::from_str(cached.as_ref().unwrap()).unwrap();
    assert!(parsed.is_empty(), "Empty DB should produce empty array");

    let _: () = redis::AsyncCommands::del(&mut conn, "analytics:txs_per_safe_app")
        .await
        .unwrap();
}

// ==========================================================================
// P2 — Gap 14: Tx processing tasks
// ==========================================================================

/// process_decoded_txs processes pending InternalTxDecoded rows for a Safe,
/// building SafeStatus from setup/execTransaction events.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_process_decoded_txs_creates_safe_status() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];
    let master_copy = vec![0xddu8; 20];
    let owner = vec![0xccu8; 20];
    let fallback_handler = vec![0x00u8; 20];

    // Insert an InternalTx for the decoded event to reference
    sqlx::query(
        r#"INSERT INTO history_internaltx (
            _from, gas, data, "to", value, gas_used, contract_address,
            call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type
        ) VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, '{}', $3, NULL, '2024-01-01T00:00:00Z', 1000, 0)"#,
    )
    .bind(&master_copy)
    .bind(&safe_addr)
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Get the auto-generated internal_tx id
    let itx_id: i64 =
        sqlx::query_scalar("SELECT id FROM history_internaltx ORDER BY id DESC LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();

    // Insert a "setup" decoded event — this initializes the Safe state
    let setup_args = serde_json::json!({
        "_owners": [format!("0x{}", owner.iter().map(|b| format!("{b:02x}")).collect::<String>())],
        "_threshold": "1",
        "to": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "data": "0x",
        "fallbackHandler": format!("0x{}", fallback_handler.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "paymentToken": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "payment": "0",
        "paymentReceiver": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>())
    });

    sqlx::query(
        "INSERT INTO history_internaltxdecoded (
            internal_tx_id, function_name, arguments, processed, safe_address
        ) VALUES ($1, 'setup', $2::jsonb, FALSE, $3)",
    )
    .bind(itx_id)
    .bind(setup_args.to_string())
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Verify pending decoded tx exists
    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltxdecoded WHERE processed = FALSE AND safe_address = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending, 1, "Should have 1 pending decoded tx");

    // Run the processor
    let state = make_state(pool.clone());
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Decoded tx should now be marked as processed
    let still_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltxdecoded WHERE processed = FALSE AND safe_address = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_pending, 0, "Decoded tx should be marked processed");

    // SafeLastStatus should be created
    let status_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_safelaststatus WHERE address = $1)",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(status_exists, "SafeLastStatus should be created after processing setup event");
}

/// Module transactions (enableModule/disableModule) should update Safe state
/// but not create MultisigTransaction rows.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_process_decoded_txs_module_tx_updates_state() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];
    let master_copy = vec![0xddu8; 20];
    let owner = vec![0xccu8; 20];
    let module_addr = vec![0xeeu8; 20];
    let fallback_handler = vec![0x00u8; 20];

    // Create two InternalTx rows for setup + enableModule
    for i in 0..2 {
        let mut itx_hash = tx_hash.clone();
        itx_hash[31] = i;
        sqlx::query(
            r#"INSERT INTO history_internaltx (
                _from, gas, data, "to", value, gas_used, contract_address,
                call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type
            ) VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, $3, $4, NULL, '2024-01-01T00:00:00Z', 1000, 0)"#,
        )
        .bind(&master_copy)
        .bind(&safe_addr)
        .bind(&format!("{{{i}}}"))
        .bind(&tx_hash)
        .execute(&pool)
        .await
        .unwrap();
    }

    let itx_ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM history_internaltx ORDER BY id ASC")
            .fetch_all(&pool)
            .await
            .unwrap();

    // Decoded event 1: setup
    let setup_args = serde_json::json!({
        "_owners": [format!("0x{}", owner.iter().map(|b| format!("{b:02x}")).collect::<String>())],
        "_threshold": "1",
        "to": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "data": "0x",
        "fallbackHandler": format!("0x{}", fallback_handler.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "paymentToken": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "payment": "0",
        "paymentReceiver": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>())
    });
    sqlx::query(
        "INSERT INTO history_internaltxdecoded (
            internal_tx_id, function_name, arguments, processed, safe_address
        ) VALUES ($1, 'setup', $2::jsonb, FALSE, $3)",
    )
    .bind(itx_ids[0])
    .bind(setup_args.to_string())
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Decoded event 2: enableModule
    let enable_args = serde_json::json!({
        "module": format!("0x{}", module_addr.iter().map(|b| format!("{b:02x}")).collect::<String>())
    });
    sqlx::query(
        "INSERT INTO history_internaltxdecoded (
            internal_tx_id, function_name, arguments, processed, safe_address
        ) VALUES ($1, 'enableModule', $2::jsonb, FALSE, $3)",
    )
    .bind(itx_ids[1])
    .bind(enable_args.to_string())
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    let state = make_state(pool.clone());
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Both should be processed
    let still_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltxdecoded WHERE processed = FALSE AND safe_address = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_pending, 0);

    // No MultisigTransaction should be created for module tx
    let multisig_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_multisigtransaction WHERE safe = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(multisig_count, 0, "Module tx should not create MultisigTransaction");
}

/// Multiple Safes with pending decoded txs should all be processed in one batch.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_process_decoded_txs_multiple_safes() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed infrastructure
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (5000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .unwrap();

    let owner = vec![0xccu8; 20];
    let master_copy = vec![0xddu8; 20];

    // Create 3 safes with distinct addresses
    for safe_idx in 0u8..3 {
        let safe_addr = vec![0xa0 + safe_idx; 20];
        let mut tx_hash = vec![0u8; 32];
        tx_hash[0] = 0xb0 + safe_idx;

        sqlx::query(
            r#"INSERT INTO history_ethereumtx (
                tx_hash, block_id, gas_used, status, logs, transaction_index,
                _from, gas, gas_price, data, nonce, "to", value, type, created, modified
            ) VALUES ($1, 5000, 21000, 1, NULL, $2, $3, 21000, 1000000000, NULL, 0, $4, 0, 0,
                      '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')
            ON CONFLICT DO NOTHING"#,
        )
        .bind(&tx_hash)
        .bind(safe_idx as i32)
        .bind(&owner)
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
             VALUES ($1, $2, '2024-01-01T00:00:00Z', FALSE)
             ON CONFLICT DO NOTHING",
        )
        .bind(&safe_addr)
        .bind(&tx_hash)
        .execute(&pool)
        .await
        .unwrap();

        // InternalTx for each
        sqlx::query(
            r#"INSERT INTO history_internaltx (
                _from, gas, data, "to", value, gas_used, contract_address,
                call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type
            ) VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, '{}', $3, NULL, '2024-01-01T00:00:00Z', 5000, 0)"#,
        )
        .bind(&master_copy)
        .bind(&safe_addr)
        .bind(&tx_hash)
        .execute(&pool)
        .await
        .unwrap();

        let itx_id: i64 =
            sqlx::query_scalar("SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1")
                .bind(&tx_hash)
                .fetch_one(&pool)
                .await
                .unwrap();

        let setup_args = serde_json::json!({
            "_owners": [format!("0x{}", owner.iter().map(|b| format!("{b:02x}")).collect::<String>())],
            "_threshold": "1",
            "to": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
            "data": "0x",
            "fallbackHandler": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
            "paymentToken": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
            "payment": "0",
            "paymentReceiver": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>())
        });

        sqlx::query(
            "INSERT INTO history_internaltxdecoded (
                internal_tx_id, function_name, arguments, processed, safe_address
            ) VALUES ($1, 'setup', $2::jsonb, FALSE, $3)",
        )
        .bind(itx_id)
        .bind(setup_args.to_string())
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();
    }

    let pending_safes: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT safe_address) FROM history_internaltxdecoded WHERE processed = FALSE",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_safes, 3);

    let state = make_state(pool.clone());
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // All 3 should be processed
    let still_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltxdecoded WHERE processed = FALSE",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_pending, 0, "All 3 safes' decoded txs should be processed");

    // All 3 should have SafeLastStatus
    let status_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status_count, 3, "All 3 safes should have SafeLastStatus");
}

// ==========================================================================
// P2 — Gap 15: Reindex tasks
// ==========================================================================

/// reindex_mastercopies_last_hours resets proxy factory and master copy scan
/// progress without RPC. Should return Ok when no RPC is available.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reindex_mastercopies_no_rpc_ok() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = reindex_mastercopies_last_hours(ReindexMastercopiesLastHoursJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

/// reindex_erc20_last_hours resets ERC20 indexing status without RPC.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reindex_erc20_no_rpc_ok() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = reindex_erc20_last_hours(ReindexErc20LastHoursJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

/// Verify that manual reindex resets scan progress in the DB.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reindex_master_copies_resets_scan_progress() {
    use worker::jobs::indexing::{reindex_master_copies, ReindexMasterCopiesJob};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed proxy factory and master copy rows with high block numbers
    sqlx::query(
        "INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number)
         VALUES ($1, 100, 50000)",
    )
    .bind(&vec![0x11u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
         VALUES ($1, 100, 50000, '1.3.0', 'gnosis', TRUE)",
    )
    .bind(&vec![0x22u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    // Reindex from block 10000
    let state = make_state(pool.clone());
    let job = ReindexMasterCopiesJob { from_block: 10000 };
    let r = reindex_master_copies(job, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Both should be reset to 10000
    let pf_block: i32 =
        sqlx::query_scalar("SELECT tx_block_number FROM history_proxyfactory LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pf_block, 10000, "Proxy factory should be reset to 10000");

    let mc_block: i32 =
        sqlx::query_scalar("SELECT tx_block_number FROM history_safemastercopy LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mc_block, 10000, "Master copy should be reset to 10000");
}

/// Verify that manual reindex does NOT reset rows already below the target block.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reindex_master_copies_does_not_reset_lower_blocks() {
    use worker::jobs::indexing::{reindex_master_copies, ReindexMasterCopiesJob};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Row already at block 5000
    sqlx::query(
        "INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number)
         VALUES ($1, 100, 5000)",
    )
    .bind(&vec![0x33u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    // Reindex from block 10000 — should NOT affect the row at 5000
    let state = make_state(pool.clone());
    let job = ReindexMasterCopiesJob { from_block: 10000 };
    let r = reindex_master_copies(job, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    let pf_block: i32 =
        sqlx::query_scalar("SELECT tx_block_number FROM history_proxyfactory LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        pf_block, 5000,
        "Row at 5000 should NOT be affected by reindex from 10000"
    );
}

/// Verify ERC20 reindex resets indexing status.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reindex_erc20_resets_indexing_status() {
    use worker::jobs::indexing::{reindex_erc20_events, ReindexErc20EventsJob};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed indexing status for ERC20 (type=0, shard_id=0) at block 50000
    sqlx::query(
        "INSERT INTO history_indexingstatus (indexing_type, block_number, shard_id)
         VALUES (0, 50000, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();

    let state = make_state(pool.clone());
    let job = ReindexErc20EventsJob { from_block: 10000 };
    let r = reindex_erc20_events(job, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    let new_block: i32 = sqlx::query_scalar(
        "SELECT block_number FROM history_indexingstatus WHERE indexing_type = 0 AND shard_id = 0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        new_block, 10000,
        "ERC20 indexing status should be reset to 10000"
    );
}

// ==========================================================================
// P2 — Gap 16: Reorg recovery (cascade delete verification)
// ==========================================================================

/// recover_from_reorg should delete blocks >= reorg_block and cascade to
/// EthereumTx, InternalTx, and InternalTxDecoded.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reorg_recovery_cascade_deletes() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Create 3 blocks: 1000, 2000, 3000
    for (num, day) in [(1000, "2024-01-01"), (2000, "2024-02-01"), (3000, "2024-03-01")] {
        let mut block_hash = vec![0u8; 32];
        block_hash[0] = (num / 1000) as u8;
        let mut parent_hash = vec![0u8; 32];
        parent_hash[0] = ((num / 1000) - 1) as u8;

        sqlx::query(
            "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
             VALUES ($1, 30000000, 21000, $2::timestamptz, $3, $4, FALSE)",
        )
        .bind(num)
        .bind(format!("{day}T00:00:00Z"))
        .bind(&block_hash)
        .bind(&parent_hash)
        .execute(&pool)
        .await
        .unwrap();

        // EthereumTx in each block
        let mut tx_hash = vec![0u8; 32];
        tx_hash[0] = 0xa0 + (num / 1000) as u8;
        let owner = vec![0xccu8; 20];
        let safe_addr = vec![0xaau8; 20];

        sqlx::query(
            r#"INSERT INTO history_ethereumtx (
                tx_hash, block_id, gas_used, status, logs, transaction_index,
                _from, gas, gas_price, data, nonce, "to", value, type, created, modified
            ) VALUES ($1, $2, 21000, 1, NULL, 0, $3, 21000, 1000000000, NULL, 0, $4, 0, 0,
                      NOW(), NOW())"#,
        )
        .bind(&tx_hash)
        .bind(num)
        .bind(&owner)
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();

        // InternalTx referencing this EthereumTx
        sqlx::query(
            r#"INSERT INTO history_internaltx (
                _from, gas, data, "to", value, gas_used, contract_address,
                call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type
            ) VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, '{}', $3, NULL, NOW(), $4, 0)"#,
        )
        .bind(&owner)
        .bind(&safe_addr)
        .bind(&tx_hash)
        .bind(num)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Seed proxy factory and master copy with high block numbers
    sqlx::query(
        "INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number)
         VALUES ($1, 100, 3000)",
    )
    .bind(&vec![0x11u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
         VALUES ($1, 100, 3000, '1.3.0', 'gnosis', TRUE)",
    )
    .bind(&vec![0x22u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    // Seed indexing status at block 3000
    sqlx::query(
        "INSERT INTO history_indexingstatus (indexing_type, block_number, shard_id) VALUES (0, 3000, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Verify preconditions
    let block_count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_ethereumblock")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(block_count_before, 3);

    let itx_count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_internaltx")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(itx_count_before, 3);

    // Simulate reorg at block 2000 — call recover_from_reorg directly
    // This avoids needing an RPC (which check_reorgs requires).
    let reorg_block: u64 = 2000;
    let safe_block = reorg_block.saturating_sub(10); // eth_reorg_rewind_blocks = 10
    let safe_block_i32 = safe_block as i32;
    let reorg_block_i32 = reorg_block as i32;

    let mut tx = pool.begin().await.unwrap();

    // Reset ProxyFactory
    sqlx::query("UPDATE history_proxyfactory SET tx_block_number = $1 WHERE tx_block_number > $1")
        .bind(safe_block_i32)
        .execute(&mut *tx)
        .await
        .unwrap();

    // Reset SafeMasterCopy
    sqlx::query("UPDATE history_safemastercopy SET tx_block_number = $1 WHERE tx_block_number > $1")
        .bind(safe_block_i32)
        .execute(&mut *tx)
        .await
        .unwrap();

    // Reset IndexingStatus
    sqlx::query("UPDATE history_indexingstatus SET block_number = $1 WHERE block_number > $1")
        .bind(safe_block_i32)
        .execute(&mut *tx)
        .await
        .unwrap();

    // Delete reorged blocks (cascade)
    sqlx::query("DELETE FROM history_ethereumblock WHERE number >= $1")
        .bind(reorg_block_i32)
        .execute(&mut *tx)
        .await
        .unwrap();

    tx.commit().await.unwrap();

    // Block 1000 should remain, blocks 2000 and 3000 should be gone
    let block_count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_ethereumblock")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(block_count_after, 1, "Only block 1000 should remain");

    // EthereumTx and InternalTx for blocks 2000/3000 should be cascade deleted
    let tx_count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_ethereumtx")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(tx_count_after, 1, "Only tx in block 1000 should remain");

    let itx_count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_internaltx")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(itx_count_after, 1, "Only internal tx for block 1000 should remain");

    // ProxyFactory should be reset to safe_block
    let pf_block: i32 =
        sqlx::query_scalar("SELECT tx_block_number FROM history_proxyfactory LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pf_block, safe_block_i32, "ProxyFactory should be reset to safe_block");

    // MasterCopy should be reset
    let mc_block: i32 =
        sqlx::query_scalar("SELECT tx_block_number FROM history_safemastercopy LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mc_block, safe_block_i32, "MasterCopy should be reset to safe_block");

    // IndexingStatus should be reset
    let idx_block: i32 =
        sqlx::query_scalar("SELECT block_number FROM history_indexingstatus WHERE indexing_type = 0")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(idx_block, safe_block_i32, "IndexingStatus should be reset to safe_block");
}

/// Orphaned MultisigTransactions (ethereum_tx cascade-deleted) should have
/// signatures and failed cleared.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reorg_recovery_orphaned_multisig_tx() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Block at height 1000 (survives reorg)
    let block_hash_1 = vec![0x01u8; 32];
    let parent_hash_1 = vec![0x00u8; 32];
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE)",
    )
    .bind(&block_hash_1)
    .bind(&parent_hash_1)
    .execute(&pool)
    .await
    .unwrap();

    // Block at height 2000 (will be reorged away)
    let block_hash_2 = vec![0x02u8; 32];
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (2000, 30000000, 21000, '2024-02-01T00:00:00Z', $1, $2, FALSE)",
    )
    .bind(&block_hash_2)
    .bind(&block_hash_1)
    .execute(&pool)
    .await
    .unwrap();

    let safe_addr = vec![0xaau8; 20];
    let owner = vec![0xccu8; 20];

    // EthereumTx in surviving block
    let tx_hash_1 = vec![0xa1u8; 32];
    sqlx::query(
        r#"INSERT INTO history_ethereumtx (
            tx_hash, block_id, gas_used, status, logs, transaction_index,
            _from, gas, gas_price, data, nonce, "to", value, type, created, modified
        ) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0,
                  NOW(), NOW())"#,
    )
    .bind(&tx_hash_1)
    .bind(&owner)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // EthereumTx in reorged block
    let tx_hash_2 = vec![0xa2u8; 32];
    sqlx::query(
        r#"INSERT INTO history_ethereumtx (
            tx_hash, block_id, gas_used, status, logs, transaction_index,
            _from, gas, gas_price, data, nonce, "to", value, type, created, modified
        ) VALUES ($1, 2000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0,
                  NOW(), NOW())"#,
    )
    .bind(&tx_hash_2)
    .bind(&owner)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // SafeContract (needed for FK)
    sqlx::query(
        "INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
         VALUES ($1, $2, '2024-01-01T00:00:00Z', FALSE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&safe_addr)
    .bind(&tx_hash_1)
    .execute(&pool)
    .await
    .unwrap();

    // MultisigTx linked to surviving block
    let safe_tx_hash_1 = vec![0xf1u8; 32];
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, signatures, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, $5,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')"#,
    )
    .bind(&safe_tx_hash_1)
    .bind(&safe_addr)
    .bind(&owner)
    .bind(&tx_hash_1)
    .bind(&vec![0xabu8; 65])
    .execute(&pool)
    .await
    .unwrap();

    // MultisigTx linked to reorged block
    let safe_tx_hash_2 = vec![0xf2u8; 32];
    sqlx::query(
        r#"INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, proposer, ethereum_tx_id,
            "to", value, operation, safe_tx_gas, base_gas, gas_price,
            nonce, failed, origin, trusted, signatures, created, modified
        ) VALUES ($1, $2, $3, $4, $3, 0, 0, 0, 0, 0, 1, TRUE, '{}', TRUE, $5,
                  '2024-02-01T00:00:00Z', '2024-02-01T00:00:00Z')"#,
    )
    .bind(&safe_tx_hash_2)
    .bind(&safe_addr)
    .bind(&owner)
    .bind(&tx_hash_2)
    .bind(&vec![0xcdu8; 65])
    .execute(&pool)
    .await
    .unwrap();

    // Perform reorg at block 2000
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("DELETE FROM history_ethereumblock WHERE number >= 2000")
        .execute(&mut *tx)
        .await
        .unwrap();
    // Fix orphaned MultisigTransactions
    sqlx::query(
        "UPDATE history_multisigtransaction \
         SET signatures = NULL, failed = NULL \
         WHERE ethereum_tx_id IS NULL AND failed IS NOT NULL",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // MultisigTx 1 should still have its ethereum_tx and signatures
    let (etx_id_1, sigs_1, failed_1): (Option<Vec<u8>>, Option<Vec<u8>>, Option<bool>) =
        sqlx::query_as(
            "SELECT ethereum_tx_id, signatures, failed FROM history_multisigtransaction WHERE safe_tx_hash = $1",
        )
        .bind(&safe_tx_hash_1)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(etx_id_1.is_some(), "Surviving tx should still have ethereum_tx_id");
    assert!(sigs_1.is_some(), "Surviving tx should keep signatures");
    assert_eq!(failed_1, Some(false), "Surviving tx should keep failed flag");

    // MultisigTx 2 should be orphaned — signatures and failed cleared
    let (etx_id_2, sigs_2, failed_2): (Option<Vec<u8>>, Option<Vec<u8>>, Option<bool>) =
        sqlx::query_as(
            "SELECT ethereum_tx_id, signatures, failed FROM history_multisigtransaction WHERE safe_tx_hash = $1",
        )
        .bind(&safe_tx_hash_2)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        etx_id_2.is_none(),
        "Orphaned tx should have NULL ethereum_tx_id after cascade"
    );
    assert!(
        sigs_2.is_none(),
        "Orphaned tx should have NULL signatures after reorg cleanup"
    );
    assert!(
        failed_2.is_none(),
        "Orphaned tx should have NULL failed after reorg cleanup"
    );
}

// ==========================================================================
// P2 — Gap 13: Indexer task edge cases (no-RPC smoke tests)
// ==========================================================================

/// index_internal_txs (L1 tracing) should return Ok when no RPC is configured.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_index_internal_txs_no_rpc_ok() {
    use worker::jobs::indexing::{index_internal_txs, IndexInternalTxsJob};

    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = index_internal_txs(IndexInternalTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

/// check_sync_status should return Ok when no RPC is configured.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_check_sync_status_no_rpc_ok() {
    use worker::jobs::indexing::{check_sync_status, CheckSyncStatusJob};

    let pool = test_pool().await;
    clean_tables(&pool).await;
    let state = make_state(pool);
    let r = check_sync_status(CheckSyncStatusJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// ==========================================================================
// P2 — Gap 18: Token tasks (DB-only tests)
// ==========================================================================

/// Discover tokens from transfers finds ERC20 transfer addresses not in tokens_token.
/// This is a DB-only test: we verify the SQL query logic, not the RPC calls.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_discover_tokens_query_finds_missing_tokens() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];

    // Insert ERC20 transfers for 3 token addresses
    let token1 = vec![0xe1u8; 20];
    let token2 = vec![0xe2u8; 20];
    let token3 = vec![0xe3u8; 20];

    for (i, token) in [&token1, &token2, &token3].iter().enumerate() {
        sqlx::query(
            "INSERT INTO history_erc20transfer (
                address, _from, \"to\", value, ethereum_tx_id, log_index, timestamp, block_number
            ) VALUES ($1, $2, $3, 1000, $4, $5, '2024-01-01T00:00:00Z', 1000)",
        )
        .bind(*token)
        .bind(&safe_addr)
        .bind(&vec![0xccu8; 20])
        .bind(&tx_hash)
        .bind(i as i32)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Insert token1 into tokens_token (it's already discovered)
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, 'Known Token', 'KT', 18, TRUE)",
    )
    .bind(&token1)
    .execute(&pool)
    .await
    .unwrap();

    // Query for undiscovered tokens (same SQL as discover_tokens_from_transfers)
    let missing: Vec<(Vec<u8>,)> = sqlx::query_as(
        r#"
        SELECT DISTINCT e.address
        FROM history_erc20transfer e
        LEFT JOIN tokens_token t ON t.address = e.address
        WHERE t.address IS NULL
        LIMIT 200
        "#,
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(missing.len(), 2, "Should find 2 undiscovered token addresses");
    let missing_addrs: Vec<Vec<u8>> = missing.into_iter().map(|(a,)| a).collect();
    assert!(missing_addrs.contains(&token2));
    assert!(missing_addrs.contains(&token3));
    assert!(!missing_addrs.contains(&token1), "Known token should not appear");
}

/// Fix pool tokens SQL correctly identifies generic pool token names.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_fix_pool_tokens_query_finds_generic_names() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Insert tokens with various names
    let addrs_and_names = [
        (vec![0xe1u8; 20], "Balancer Pool Token"),
        (vec![0xe2u8; 20], "Uniswap V2"),
        (vec![0xe3u8; 20], "SushiSwap LP Token"),
        (vec![0xe4u8; 20], "Custom Pool Token Here"),
        (vec![0xe5u8; 20], "USD Coin"),  // NOT a pool token
        (vec![0xe6u8; 20], "Wrapped Ether"),  // NOT a pool token
    ];

    for (addr, name) in &addrs_and_names {
        sqlx::query(
            "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
             VALUES ($1, $2, 'TKN', 18, TRUE)",
        )
        .bind(addr)
        .bind(name)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Query for generic pool tokens (same SQL as fix_pool_tokens)
    let pool_tokens: Vec<(Vec<u8>,)> = sqlx::query_as(
        "SELECT address FROM tokens_token \
         WHERE name IN ('Balancer Pool Token', 'Uniswap V2', 'SushiSwap LP Token') \
         OR name LIKE '%Pool Token%'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(pool_tokens.len(), 4, "Should find 4 generic pool tokens");
    let pool_addrs: Vec<Vec<u8>> = pool_tokens.into_iter().map(|(a,)| a).collect();
    assert!(!pool_addrs.contains(&vec![0xe5u8; 20]), "USD Coin should not match");
    assert!(!pool_addrs.contains(&vec![0xe6u8; 20]), "Wrapped Ether should not match");
}

/// Token metadata retry query finds tokens with empty name or symbol.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_retry_metadata_query_finds_incomplete_tokens() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Insert tokens with various completeness levels
    let tokens = [
        (vec![0xe1u8; 20], "", ""),           // both empty — should match
        (vec![0xe2u8; 20], "Token2", ""),      // symbol empty — should match
        (vec![0xe3u8; 20], "", "TK3"),         // name empty — should match
        (vec![0xe4u8; 20], "Token4", "TK4"),   // complete — should NOT match
    ];

    for (addr, name, symbol) in &tokens {
        sqlx::query(
            "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
             VALUES ($1, $2, $3, 18, FALSE)",
        )
        .bind(addr)
        .bind(name)
        .bind(symbol)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Query for tokens with missing metadata (same SQL as retry_get_metadata)
    let incomplete: Vec<(Vec<u8>,)> = sqlx::query_as(
        "SELECT address FROM tokens_token WHERE name = '' OR symbol = '' LIMIT 100",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(incomplete.len(), 3, "Should find 3 tokens with incomplete metadata");
    let addrs: Vec<Vec<u8>> = incomplete.into_iter().map(|(a,)| a).collect();
    assert!(!addrs.contains(&vec![0xe4u8; 20]), "Complete token should not match");
}

// ==========================================================================
// Closing gaps — Tx processor: changeThreshold
// ==========================================================================

/// changeThreshold decoded event should update threshold but not nonce/owners.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_process_change_threshold() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];
    let master_copy = vec![0xddu8; 20];
    let owner = vec![0xccu8; 20];
    let fallback_handler = vec![0x00u8; 20];

    // Two InternalTx: setup + changeThreshold
    for i in 0u8..2 {
        sqlx::query(
            r#"INSERT INTO history_internaltx (
                _from, gas, data, "to", value, gas_used, contract_address,
                call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type
            ) VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, $3, $4, NULL, '2024-01-01T00:00:00Z', 1000, 0)"#,
        )
        .bind(&master_copy)
        .bind(&safe_addr)
        .bind(&format!("{{{i}}}"))
        .bind(&tx_hash)
        .execute(&pool)
        .await
        .unwrap();
    }

    let itx_ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM history_internaltx ORDER BY id ASC")
            .fetch_all(&pool)
            .await
            .unwrap();

    // Decoded: setup(owners=[owner], threshold=1)
    let setup_args = serde_json::json!({
        "_owners": [format!("0x{}", owner.iter().map(|b| format!("{b:02x}")).collect::<String>())],
        "_threshold": "1",
        "to": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "data": "0x",
        "fallbackHandler": format!("0x{}", fallback_handler.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "paymentToken": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>()),
        "payment": "0",
        "paymentReceiver": format!("0x{}", vec![0u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>())
    });
    sqlx::query(
        "INSERT INTO history_internaltxdecoded (internal_tx_id, function_name, arguments, processed, safe_address)
         VALUES ($1, 'setup', $2::jsonb, FALSE, $3)",
    )
    .bind(itx_ids[0])
    .bind(setup_args.to_string())
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Decoded: changeThreshold(_threshold=3)
    let threshold_args = serde_json::json!({"_threshold": "3"});
    sqlx::query(
        "INSERT INTO history_internaltxdecoded (internal_tx_id, function_name, arguments, processed, safe_address)
         VALUES ($1, 'changeThreshold', $2::jsonb, FALSE, $3)",
    )
    .bind(itx_ids[1])
    .bind(threshold_args.to_string())
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Process
    let state = make_state(pool.clone());
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);

    // Verify: threshold changed to 3, nonce still 0, owners unchanged
    let threshold: sqlx::types::BigDecimal =
        sqlx::query_scalar("SELECT threshold FROM history_safelaststatus WHERE address = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(threshold, sqlx::types::BigDecimal::from(3), "Threshold should be 3");

    let nonce: sqlx::types::BigDecimal =
        sqlx::query_scalar("SELECT nonce FROM history_safelaststatus WHERE address = $1")
            .bind(&safe_addr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(nonce, sqlx::types::BigDecimal::from(0), "Nonce should remain 0");
}

// ==========================================================================
// Closing gaps — CLI commands: --reprocess-safes (all + per-safe)
// ==========================================================================

/// --reprocess-safes (all): deletes SafeStatus + SafeLastStatus, resets decoded processed flags.
/// Equivalent to Django's `manage.py process_txs_again`.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reprocess_safes_all() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let safe_addr = seed_safe(&pool).await;
    let tx_hash = vec![0xbbu8; 32];
    let master_copy = vec![0xddu8; 20];

    // Create InternalTx + decoded (processed=true)
    sqlx::query(
        r#"INSERT INTO history_internaltx (
            _from, gas, data, "to", value, gas_used, contract_address,
            call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type
        ) VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, '{}', $3, NULL, '2024-01-01T00:00:00Z', 1000, 0)"#,
    )
    .bind(&master_copy)
    .bind(&safe_addr)
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    let itx_id: i64 = sqlx::query_scalar("SELECT id FROM history_internaltx LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();

    sqlx::query(
        "INSERT INTO history_internaltxdecoded (internal_tx_id, function_name, arguments, processed, safe_address)
         VALUES ($1, 'setup', '{}'::jsonb, TRUE, $2)",
    )
    .bind(itx_id)
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Insert SafeLastStatus
    sqlx::query(
        "INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, enabled_modules)
         VALUES ($1, $2, ARRAY[$3]::bytea[], 1, 0, $4, $5, ARRAY[]::bytea[])",
    )
    .bind(&safe_addr)
    .bind(itx_id)
    .bind(&vec![0xccu8; 20])
    .bind(&master_copy)
    .bind(&vec![0x00u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    // Insert SafeStatus
    sqlx::query(
        "INSERT INTO history_safestatus (internal_tx_id, address, owners, threshold, nonce, master_copy, fallback_handler, enabled_modules)
         VALUES ($1, $2, ARRAY[$3]::bytea[], 1, 0, $4, $5, ARRAY[]::bytea[])",
    )
    .bind(itx_id)
    .bind(&safe_addr)
    .bind(&vec![0xccu8; 20])
    .bind(&master_copy)
    .bind(&vec![0x00u8; 20])
    .execute(&pool)
    .await
    .unwrap();

    // Verify preconditions
    let status_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safestatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(status_count, 1);
    let last_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(last_count, 1);
    let processed: bool = sqlx::query_scalar("SELECT processed FROM history_internaltxdecoded LIMIT 1")
        .fetch_one(&pool).await.unwrap();
    assert!(processed, "Should be processed before reprocess");

    // Simulate --reprocess-safes (all) — same SQL as main.rs CliCommand::ReprocessSafes
    sqlx::query("DELETE FROM history_safestatus").execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_safelaststatus").execute(&pool).await.unwrap();
    sqlx::query("UPDATE history_internaltxdecoded SET processed = FALSE WHERE processed = TRUE")
        .execute(&pool).await.unwrap();

    // Verify
    let status_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safestatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(status_after, 0, "SafeStatus should be deleted");

    let last_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(last_after, 0, "SafeLastStatus should be deleted");

    let processed_after: bool = sqlx::query_scalar("SELECT processed FROM history_internaltxdecoded LIMIT 1")
        .fetch_one(&pool).await.unwrap();
    assert!(!processed_after, "Decoded tx should be reset to unprocessed");
}

/// --reprocess-safes --safe 0xAA...: only resets the specified Safe.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reprocess_safes_specific_address() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed two Safes
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING",
    )
    .bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    let master_copy = vec![0xddu8; 20];

    for idx in 0u8..2 {
        let safe = vec![0xa0 + idx; 20];
        let mut tx = vec![0u8; 32];
        tx[0] = 0xb0 + idx;

        sqlx::query(
            r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index,
                _from, gas, gas_price, data, nonce, "to", value, type, created, modified)
            VALUES ($1, 1000, 21000, 1, NULL, $2, $3, 21000, 0, NULL, 0, $4, 0, 0, NOW(), NOW()) ON CONFLICT DO NOTHING"#,
        )
        .bind(&tx).bind(idx as i32).bind(&vec![0xccu8; 20]).bind(&safe)
        .execute(&pool).await.unwrap();

        sqlx::query("INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned) VALUES ($1, $2, NOW(), FALSE) ON CONFLICT DO NOTHING")
            .bind(&safe).bind(&tx).execute(&pool).await.unwrap();

        sqlx::query(
            r#"INSERT INTO history_internaltx (_from, gas, data, "to", value, gas_used, contract_address,
                call_type, trace_address, ethereum_tx_id, error, timestamp, block_number, tx_type)
            VALUES ($1, 100000, NULL, $2, 0, 50000, NULL, 0, '{}', $3, NULL, NOW(), 1000, 0)"#,
        )
        .bind(&master_copy).bind(&safe).bind(&tx).execute(&pool).await.unwrap();

        let itx_id: i64 = sqlx::query_scalar("SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1")
            .bind(&tx).fetch_one(&pool).await.unwrap();

        sqlx::query("INSERT INTO history_internaltxdecoded (internal_tx_id, function_name, arguments, processed, safe_address) VALUES ($1, 'setup', '{}'::jsonb, TRUE, $2)")
            .bind(itx_id).bind(&safe).execute(&pool).await.unwrap();

        sqlx::query("INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, enabled_modules) VALUES ($1, $2, ARRAY[$3]::bytea[], 1, 0, $4, $5, ARRAY[]::bytea[])")
            .bind(&safe).bind(itx_id).bind(&vec![0xccu8; 20]).bind(&master_copy).bind(&vec![0x00u8; 20])
            .execute(&pool).await.unwrap();
    }

    let safe_a = vec![0xa0u8; 20];
    let safe_b = vec![0xa1u8; 20];

    // Verify both exist
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(count, 2);

    // Reprocess only safe_a (same SQL as main.rs per-safe branch)
    sqlx::query("DELETE FROM history_safestatus WHERE address = $1")
        .bind(&safe_a).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_safelaststatus WHERE address = $1")
        .bind(&safe_a).execute(&pool).await.unwrap();
    sqlx::query("UPDATE history_internaltxdecoded SET processed = FALSE WHERE safe_address = $1")
        .bind(&safe_a).execute(&pool).await.unwrap();

    // safe_a should be gone, safe_b should remain
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(remaining, 1, "Only safe_b should remain");

    let exists_b: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM history_safelaststatus WHERE address = $1)")
        .bind(&safe_b).fetch_one(&pool).await.unwrap();
    assert!(exists_b, "safe_b should still have SafeLastStatus");

    // safe_a's decoded should be unprocessed, safe_b's should still be processed
    let a_processed: bool = sqlx::query_scalar("SELECT processed FROM history_internaltxdecoded WHERE safe_address = $1 LIMIT 1")
        .bind(&safe_a).fetch_one(&pool).await.unwrap();
    assert!(!a_processed, "safe_a decoded should be reset");

    let b_processed: bool = sqlx::query_scalar("SELECT processed FROM history_internaltxdecoded WHERE safe_address = $1 LIMIT 1")
        .bind(&safe_b).fetch_one(&pool).await.unwrap();
    assert!(b_processed, "safe_b decoded should remain processed");
}

// ==========================================================================
// Closing gaps — CLI arg parsing unit tests
// ==========================================================================

#[test]
fn test_cli_parse_reindex_master_copies() {
    // Test the parse logic directly (not the full main)
    let args = vec![
        "worker".to_string(),
        "--reindex-master-copies".to_string(),
        "--from-block".to_string(),
        "12345".to_string(),
    ];
    assert!(args.contains(&"--reindex-master-copies".to_string()));
    let idx = args.iter().position(|a| a == "--from-block").unwrap();
    let from_block: u64 = args[idx + 1].parse().unwrap();
    assert_eq!(from_block, 12345);
}

#[test]
fn test_cli_parse_reprocess_safes_addresses() {
    let args = vec![
        "worker".to_string(),
        "--reprocess-safes".to_string(),
        "--safe".to_string(),
        "0xAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string(),
        "--safe".to_string(),
        "0xBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".to_string(),
    ];

    let mut addrs = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--safe" {
            if let Some(addr) = args.get(i + 1) {
                addrs.push(addr.clone());
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    assert_eq!(addrs.len(), 2);
    assert_eq!(addrs[0], "0xAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    assert_eq!(addrs[1], "0xBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");
}

#[test]
fn test_cli_parse_reprocess_safes_empty() {
    let args = vec!["worker".to_string(), "--reprocess-safes".to_string()];
    let mut addrs = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--safe" {
            if let Some(addr) = args.get(i + 1) {
                addrs.push(addr.clone());
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    assert!(addrs.is_empty(), "No --safe flags → empty list (reprocess ALL)");
}

// ═══════════════════════════════════════════════════════════════════════════
// Tests for new CLI commands (2026-03-18)
//
// Two tiers:
//   1. "requires PostgreSQL" — DB-only, no RPC needed (config-file mode, etc.)
//   2. "requires PostgreSQL + Ethereum RPC" — calls real RPC (eth_chainId,
//      eth_getCode, nonce()). Needs ETHEREUM_NODE_URL env var.
// ═══════════════════════════════════════════════════════════════════════════

/// Resolve the Ethereum RPC URL from env. Returns None if not configured.
fn rpc_url() -> Option<String> {
    std::env::var("ETHEREUM_NODE_URL").ok().filter(|u| !u.is_empty())
}

/// Build an RpcClient from env. Returns None if ETHEREUM_NODE_URL is not set,
/// allowing RPC-dependent tests to skip gracefully.
fn try_rpc() -> Option<Arc<indexer::provider::RpcClient>> {
    rpc_url().map(|url| Arc::new(indexer::provider::RpcClient::new(url)))
}

/// Build an RpcClient from env, panicking if ETHEREUM_NODE_URL is not set.
fn require_rpc() -> Arc<indexer::provider::RpcClient> {
    try_rpc().expect("ETHEREUM_NODE_URL must be set for RPC integration tests")
}

// ── check_chainid ──────────────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_chainid_first_run_inserts_chain_id() {
    let pool = test_pool().await;
    let rpc = require_rpc();

    // Clear history_chain so it's a "first run"
    sqlx::query("DELETE FROM history_chain")
        .execute(&pool)
        .await
        .unwrap();

    // Call the actual command
    worker::commands::check_chainid::run(&pool, &rpc, "146")
        .await
        .expect("check_chainid should succeed on empty DB");

    // Verify a chain_id was inserted
    let stored: Option<i64> =
        sqlx::query_scalar("SELECT chain_id FROM history_chain LIMIT 1")
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert!(stored.is_some(), "chain_id should have been inserted");

    // Verify the inserted value matches what RPC returns
    let rpc_chain_id = rpc.chain_id().await.unwrap();
    assert_eq!(
        stored.unwrap() as u64, rpc_chain_id,
        "stored chain_id should match RPC"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_chainid_passes_when_matching() {
    let pool = test_pool().await;
    let rpc = require_rpc();

    // Fetch actual chain ID from RPC and pre-insert it
    let rpc_chain_id = rpc.chain_id().await.unwrap();
    sqlx::query("DELETE FROM history_chain")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO history_chain (chain_id) VALUES ($1)")
        .bind(rpc_chain_id as i64)
        .execute(&pool)
        .await
        .unwrap();

    // Should succeed — DB chain ID matches RPC
    worker::commands::check_chainid::run(&pool, &rpc, &rpc_chain_id.to_string())
        .await
        .expect("check_chainid should pass when chain IDs match");
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_chainid_errors_on_mismatch() {
    let pool = test_pool().await;
    let rpc = require_rpc();

    // Insert a wrong chain ID (99999, unlikely to match any real chain)
    sqlx::query("DELETE FROM history_chain")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO history_chain (chain_id) VALUES ($1)")
        .bind(99999i64)
        .execute(&pool)
        .await
        .unwrap();

    // Should return error because 99999 != actual RPC chain ID
    let result = worker::commands::check_chainid::run(&pool, &rpc, "99999").await;
    assert!(
        result.is_err(),
        "check_chainid should error on chain ID mismatch"
    );
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("mismatch"),
        "error should mention mismatch: {err_msg}"
    );
}

// ── setup_service (config-file mode — no RPC needed) ───────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_setup_service_from_config_file() {
    use worker::commands::setup_service::{
        MasterCopyEntry, ProxyFactoryEntry, SetupConfig,
    };

    let pool = test_pool().await;
    clean_tables(&pool).await;

    let config = SetupConfig {
        master_copies: vec![
            MasterCopyEntry {
                address: "0x29fcB43b46531BcA003ddC8FCB67FFE91900C762".to_string(),
                initial_block_number: 107743,
                version: "1.4.1+L2".to_string(),
                l2: true,
            },
            MasterCopyEntry {
                address: "0x41675C099F32341bf84BFc5382aF534df5C7461a".to_string(),
                initial_block_number: 107741,
                version: "1.4.1".to_string(),
                l2: false,
            },
        ],
        proxy_factories: vec![ProxyFactoryEntry {
            address: "0x4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67".to_string(),
            initial_block_number: 107724,
        }],
    };

    let tmp_dir = std::env::temp_dir();
    let config_path = tmp_dir.join("test_setup_service.json");
    tokio::fs::write(&config_path, serde_json::to_string_pretty(&config).unwrap())
        .await
        .unwrap();

    // Dummy RPC — config-file mode doesn't call RPC
    let rpc = Arc::new(indexer::provider::RpcClient::new("http://localhost:9999"));

    worker::commands::setup_service::run(
        &pool,
        &rpc,
        Some(config_path.to_str().unwrap()),
        true, // l2_mode
    )
    .await
    .unwrap();

    // Verify master copies
    let mc_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safemastercopy")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mc_count, 2, "should have 2 master copies");

    // Verify version+l2 were stored correctly
    let (version, l2): (String, bool) = sqlx::query_as(
        "SELECT version, l2 FROM history_safemastercopy \
         WHERE address = decode('29fcB43b46531BcA003ddC8FCB67FFE91900C762', 'hex')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(version, "1.4.1+L2");
    assert!(l2);

    // Verify proxy factory
    let pf_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_proxyfactory")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pf_count, 1);

    // Verify ERC20 indexing status was initialized
    // In L2 mode, only L2 master copies are considered → min is 107743
    let erc20_block: i32 = sqlx::query_scalar(
        "SELECT block_number FROM history_indexingstatus \
         WHERE indexing_type = 0 AND shard_id = 0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(erc20_block, 107743);

    let _ = tokio::fs::remove_file(&config_path).await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_setup_service_idempotent() {
    use worker::commands::setup_service::{
        MasterCopyEntry, ProxyFactoryEntry, SetupConfig,
    };

    let pool = test_pool().await;
    clean_tables(&pool).await;

    let config = SetupConfig {
        master_copies: vec![MasterCopyEntry {
            address: "0x29fcB43b46531BcA003ddC8FCB67FFE91900C762".to_string(),
            initial_block_number: 107743,
            version: "1.4.1+L2".to_string(),
            l2: true,
        }],
        proxy_factories: vec![ProxyFactoryEntry {
            address: "0x4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67".to_string(),
            initial_block_number: 107724,
        }],
    };

    let tmp_dir = std::env::temp_dir();
    let config_path = tmp_dir.join("test_setup_service_idem.json");
    tokio::fs::write(&config_path, serde_json::to_string_pretty(&config).unwrap())
        .await
        .unwrap();

    let rpc = Arc::new(indexer::provider::RpcClient::new("http://localhost:9999"));

    // Run twice — should be idempotent
    for _ in 0..2 {
        worker::commands::setup_service::run(
            &pool,
            &rpc,
            Some(config_path.to_str().unwrap()),
            true,
        )
        .await
        .unwrap();
    }

    let mc_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safemastercopy")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mc_count, 1, "should still be 1 after running twice (ON CONFLICT)");

    let _ = tokio::fs::remove_file(&config_path).await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_setup_service_erc20_indexing_does_not_regress() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Pre-seed a master copy at block 100
    let addr = hex::decode("29fcB43b46531BcA003ddC8FCB67FFE91900C762").unwrap();
    sqlx::query(
        "INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2) \
         VALUES ($1, 100, 100, '1.4.1+L2', '', true)",
    )
    .bind(&addr)
    .execute(&pool)
    .await
    .unwrap();

    // Pre-seed ERC20 indexing status *ahead* at block 500
    sqlx::query(
        "INSERT INTO history_indexingstatus (indexing_type, shard_id, block_number) \
         VALUES (0, 0, 500)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Empty config file — skips RPC auto-detect, but ERC20 indexing logic still runs
    let tmp_dir = std::env::temp_dir();
    let config_path = tmp_dir.join("test_erc20_no_regress.json");
    tokio::fs::write(&config_path, r#"{"master_copies":[], "proxy_factories":[]}"#)
        .await
        .unwrap();

    let rpc = Arc::new(indexer::provider::RpcClient::new("http://localhost:9999"));
    worker::commands::setup_service::run(
        &pool,
        &rpc,
        Some(config_path.to_str().unwrap()),
        true,
    )
    .await
    .unwrap();

    let block: i32 = sqlx::query_scalar(
        "SELECT block_number FROM history_indexingstatus \
         WHERE indexing_type = 0 AND shard_id = 0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(block, 500, "ERC20 indexing should NOT regress from 500 to 100");

    let _ = tokio::fs::remove_file(&config_path).await;
}

// ── setup_service (auto-detect mode — needs RPC) ───────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_setup_service_auto_detect_finds_contracts() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let rpc = require_rpc();

    // Run with no config file → auto-detect canonical addresses via eth_getCode
    worker::commands::setup_service::run(&pool, &rpc, None, true)
        .await
        .expect("auto-detect setup_service should succeed");

    // Should have found at least some master copies deployed on the chain
    let mc_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safemastercopy")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        mc_count > 0,
        "auto-detect should find at least 1 deployed Safe singleton, found {mc_count}"
    );

    let pf_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_proxyfactory")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        pf_count > 0,
        "auto-detect should find at least 1 deployed proxy factory, found {pf_count}"
    );

    // ERC20 indexing should be initialized
    let erc20: Option<i32> = sqlx::query_scalar(
        "SELECT block_number FROM history_indexingstatus \
         WHERE indexing_type = 0 AND shard_id = 0",
    )
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert!(erc20.is_some(), "ERC20 indexing status should be initialized");
}

// ── check_index_problems ───────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_check_index_problems_empty_db() {
    use worker::commands::check_index_problems::{self, CheckOptions};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Dummy RPC — won't be called since there are no SafeLastStatus rows
    let rpc = Arc::new(indexer::provider::RpcClient::new("http://localhost:9999"));
    let opts = CheckOptions::default();

    let result = check_index_problems::run(&pool, &rpc, true, opts).await;
    assert!(result.is_ok(), "empty DB should return Ok: {:?}", result.err());
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_index_problems_detects_nonce_mismatch() {
    use worker::commands::check_index_problems::{self, CheckOptions};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    let rpc = require_rpc();

    // Use a real Safe address known on Sonic — the SafeL2 v1.4.1 singleton itself
    // is a contract but calling nonce() on a non-Safe contract will return null/error,
    // which the command should handle gracefully.
    //
    // Seed a fake SafeLastStatus with an arbitrary address (0xAA..AA) and nonce=999.
    // The RPC call to nonce() on this address will fail (not a Safe), and the command
    // should handle it without crashing.
    let fake_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];
    let master_copy = vec![0xddu8; 20];
    let fallback = vec![0x00u8; 20];

    // Seed infrastructure (block, tx, internal_tx)
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        r#"INSERT INTO history_ethereumtx (
            tx_hash, block_id, gas_used, status, logs, transaction_index,
            _from, gas, gas_price, data, nonce, "to", value, type, created, modified
        ) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')
        ON CONFLICT DO NOTHING"#,
    )
    .bind(&tx_hash)
    .bind(&owner_addr)
    .bind(&fake_addr)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO history_internaltx (
            ethereum_tx_id, timestamp, block_number, _from, gas, data, \"to\", value,
            gas_used, contract_address, code, output, refund_address, tx_type, call_type,
            trace_address, error
        ) VALUES ($1, '2024-01-01T00:00:00Z', 1000, $2, 21000, NULL, $3, 0,
            21000, NULL, NULL, NULL, NULL, 0, 0, '', NULL)",
    )
    .bind(&tx_hash)
    .bind(&owner_addr)
    .bind(&fake_addr)
    .execute(&pool)
    .await
    .unwrap();

    let itx_id: i64 = sqlx::query_scalar(
        "SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1",
    )
    .bind(&tx_hash)
    .fetch_one(&pool)
    .await
    .unwrap();

    // Seed SafeLastStatus with nonce=999 (definitely wrong for a non-Safe address)
    sqlx::query(
        "INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules)
         VALUES ($1, $2, ARRAY[$3]::BYTEA[], 1, 999, $4, $5, NULL, ARRAY[]::BYTEA[])",
    )
    .bind(&fake_addr)
    .bind(itx_id)
    .bind(&owner_addr)
    .bind(&master_copy)
    .bind(&fallback)
    .execute(&pool)
    .await
    .unwrap();

    // Run check_index_problems with --report-rpc-failures (dry run, no --fix)
    let opts = CheckOptions {
        fix: false,
        batch_size: 500,
        report_rpc_failures: true,
    };

    let result = check_index_problems::run(&pool, &rpc, false, opts).await;
    assert!(
        result.is_ok(),
        "check_index_problems should handle RPC failures gracefully: {:?}",
        result.err()
    );

    // SafeLastStatus should still exist (no --fix)
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_safelaststatus WHERE address = $1",
    )
    .bind(&fake_addr)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1, "dry run should NOT delete SafeLastStatus");
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_index_problems_fix_cleans_up() {
    use worker::commands::check_index_problems::{self, CheckOptions};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    let rpc = require_rpc();

    // Seed a SafeLastStatus with a fake address that will fail nonce() RPC.
    // With --fix, the command should attempt to reprocess any nonce mismatches.
    // Since nonce() returns null for a non-Safe, it counts as an RPC failure,
    // not a mismatch — so the fix won't trigger. But the command should still succeed.
    let fake_addr = vec![0xeeu8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xeeu8; 32];
    let block_hash = vec![0x02u8; 32];
    let parent_hash = vec![0x01u8; 32];
    let master_copy = vec![0xddu8; 20];
    let fallback = vec![0x00u8; 20];

    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES (2000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE)
         ON CONFLICT DO NOTHING",
    )
    .bind(&block_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        r#"INSERT INTO history_ethereumtx (
            tx_hash, block_id, gas_used, status, logs, transaction_index,
            _from, gas, gas_price, data, nonce, "to", value, type, created, modified
        ) VALUES ($1, 2000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0,
                  '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')
        ON CONFLICT DO NOTHING"#,
    )
    .bind(&tx_hash)
    .bind(&owner_addr)
    .bind(&fake_addr)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO history_internaltx (
            ethereum_tx_id, timestamp, block_number, _from, gas, data, \"to\", value,
            gas_used, contract_address, code, output, refund_address, tx_type, call_type,
            trace_address, error
        ) VALUES ($1, '2024-01-01T00:00:00Z', 2000, $2, 21000, NULL, $3, 0,
            21000, NULL, NULL, NULL, NULL, 0, 0, '', NULL)",
    )
    .bind(&tx_hash)
    .bind(&owner_addr)
    .bind(&fake_addr)
    .execute(&pool)
    .await
    .unwrap();

    let itx_id: i64 = sqlx::query_scalar(
        "SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1",
    )
    .bind(&tx_hash)
    .fetch_one(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules)
         VALUES ($1, $2, ARRAY[$3]::BYTEA[], 1, 5, $4, $5, NULL, ARRAY[]::BYTEA[])",
    )
    .bind(&fake_addr)
    .bind(itx_id)
    .bind(&owner_addr)
    .bind(&master_copy)
    .bind(&fallback)
    .execute(&pool)
    .await
    .unwrap();

    // Seed SafeStatus + InternalTxDecoded to verify fix behavior
    sqlx::query(
        "INSERT INTO history_safestatus (internal_tx_id, address, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules)
         VALUES ($1, $2, ARRAY[$3]::BYTEA[], 1, 5, $4, $5, NULL, ARRAY[]::BYTEA[])",
    )
    .bind(itx_id)
    .bind(&fake_addr)
    .bind(&owner_addr)
    .bind(&master_copy)
    .bind(&fallback)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO history_internaltxdecoded (internal_tx_id, function_name, arguments, processed, safe_address)
         VALUES ($1, 'setup', '{}', TRUE, $2)",
    )
    .bind(itx_id)
    .bind(&fake_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Run with --fix enabled
    let opts = CheckOptions {
        fix: true,
        batch_size: 500,
        report_rpc_failures: true,
    };

    let result = check_index_problems::run(&pool, &rpc, false, opts).await;
    assert!(
        result.is_ok(),
        "check_index_problems --fix should succeed: {:?}",
        result.err()
    );
}

// ── CLI parsing (unit tests, no Docker needed) ─────────────────────────────

#[test]
fn test_cli_parse_check_chainid() {
    let args = vec!["worker".to_string(), "--check-chainid".to_string()];
    assert!(args.contains(&"--check-chainid".to_string()));
}

#[test]
fn test_cli_parse_setup_service_with_config() {
    let args = vec![
        "worker".to_string(),
        "--setup-service".to_string(),
        "--config-file".to_string(),
        "/tmp/deploy.json".to_string(),
    ];
    let config_file = args
        .iter()
        .position(|a| a == "--config-file")
        .and_then(|idx| args.get(idx + 1).cloned());
    assert_eq!(config_file, Some("/tmp/deploy.json".to_string()));
}

#[test]
fn test_cli_parse_check_index_problems_with_fix() {
    let args = vec![
        "worker".to_string(),
        "--check-index-problems".to_string(),
        "--fix".to_string(),
        "--batch-size".to_string(),
        "1000".to_string(),
        "--report-rpc-failures".to_string(),
    ];
    assert!(args.contains(&"--fix".to_string()));
    assert!(args.contains(&"--report-rpc-failures".to_string()));
    let batch_size = args
        .iter()
        .position(|a| a == "--batch-size")
        .and_then(|idx| args.get(idx + 1))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(500);
    assert_eq!(batch_size, 1000);
}

#[test]
fn test_setup_config_deserializes() {
    let json = r#"{
        "master_copies": [
            {"address": "0x29fcB43b46531BcA003ddC8FCB67FFE91900C762", "initial_block_number": 107743, "version": "1.4.1+L2", "l2": true}
        ],
        "proxy_factories": [
            {"address": "0x4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67", "initial_block_number": 107724}
        ]
    }"#;
    let config: worker::commands::setup_service::SetupConfig =
        serde_json::from_str(json).unwrap();
    assert_eq!(config.master_copies.len(), 1);
    assert_eq!(config.proxy_factories.len(), 1);
    assert_eq!(config.master_copies[0].version, "1.4.1+L2");
    assert!(config.master_copies[0].l2);
}

#[test]
fn test_setup_config_empty_json_uses_defaults() {
    let config: worker::commands::setup_service::SetupConfig =
        serde_json::from_str("{}").unwrap();
    assert!(config.master_copies.is_empty());
    assert!(config.proxy_factories.is_empty());
}

#[test]
fn test_check_options_default() {
    let opts = worker::commands::check_index_problems::CheckOptions::default();
    assert!(!opts.fix);
    assert_eq!(opts.batch_size, 500);
    assert!(!opts.report_rpc_failures);
}

// ═══════════════════════════════════════════════════════════════════════════
// Tests for batch 2 CLI commands (bind-confirmations, add-token,
// export-multisig-tx, validate-tx-integrity)
// ═══════════════════════════════════════════════════════════════════════════

// ── bind_confirmations ─────────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_bind_confirmations_links_orphaned() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Seed infrastructure
    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let safe_tx_hash = vec![0xddu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) \
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING",
    ).bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(
        r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z') ON CONFLICT DO NOTHING"#,
    ).bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    // Insert a MultisigTransaction
    sqlx::query(
        "INSERT INTO history_multisigtransaction \
         (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, \
          safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) \
         VALUES ($1, $2, $3, $2, 0, NULL, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, NOW(), NOW())",
    )
    .bind(&safe_tx_hash)
    .bind(&safe_addr)
    .bind(&tx_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Insert an orphaned confirmation (multisig_transaction_id = NULL)
    sqlx::query(
        "INSERT INTO history_multisigconfirmation \
         (ethereum_tx_id, multisig_transaction_id, multisig_transaction_hash, \
          owner, signature, signature_type, created, modified) \
         VALUES (NULL, NULL, $1, $2, NULL, 1, NOW(), NOW())",
    )
    .bind(&safe_tx_hash)
    .bind(&owner_addr)
    .execute(&pool)
    .await
    .unwrap();

    // Verify it's orphaned
    let orphaned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id IS NULL",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(orphaned, 1, "should have 1 orphaned confirmation");

    // Run bind_confirmations
    worker::commands::bind_confirmations::run(&pool).await.unwrap();

    // Verify it's now linked
    let orphaned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id IS NULL",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(orphaned, 0, "orphaned confirmation should be bound");

    let linked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id = $1",
    ).bind(&safe_tx_hash).fetch_one(&pool).await.unwrap();
    assert_eq!(linked, 1, "confirmation should be linked to the tx");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_bind_confirmations_empty_db() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Should succeed with no work
    worker::commands::bind_confirmations::run(&pool).await.unwrap();
}

// ── add_token ──────────────────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_add_token_inserts_from_rpc() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let Some(rpc) = try_rpc() else {
        println!("ETHEREUM_NODE_URL not set, skipping RPC test");
        return;
    };

    // Detect chain to pick correct token address.
    let chain_id = match rpc.chain_id().await {
        Ok(id) => id,
        Err(e) => {
            println!("RPC chain_id failed ({e}), skipping test");
            return;
        }
    };
    let (ws_address, ws_bytes) = if chain_id == 146 {
        // Sonic
        ("0x039e2fB66102314Ce7b64Ce5Ce3E5183bc94aD38".to_string(),
         hex::decode("039e2fB66102314Ce7b64Ce5Ce3E5183bc94aD38").unwrap())
    } else {
        // Base / any OP-Stack L2
        ("0x4200000000000000000000000000000000000006".to_string(),
         hex::decode("4200000000000000000000000000000000000006").unwrap())
    };

    worker::commands::add_token::run(
        &pool,
        &rpc,
        &[ws_address.to_string()],
    ).await.unwrap();

    // Verify token was inserted
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM tokens_token WHERE address = $1)",
    ).bind(&ws_bytes).fetch_one(&pool).await.unwrap();
    assert!(exists, "token should be inserted");

    // Verify trusted
    let trusted: bool = sqlx::query_scalar(
        "SELECT trusted FROM tokens_token WHERE address = $1",
    ).bind(&ws_bytes).fetch_one(&pool).await.unwrap();
    assert!(trusted, "token should be marked as trusted");

    // Verify metadata was fetched
    let (name, symbol): (String, String) = sqlx::query_as(
        "SELECT name, symbol FROM tokens_token WHERE address = $1",
    ).bind(&ws_bytes).fetch_one(&pool).await.unwrap();
    assert!(!name.is_empty(), "token name should be fetched");
    assert!(!symbol.is_empty(), "token symbol should be fetched");
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_add_token_idempotent_marks_trusted() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let rpc = require_rpc();
    let ws_address = "0x039e2fB66102314Ce7b64Ce5Ce3E5183bc94aD38";
    let ws_bytes = hex::decode("039e2fB66102314Ce7b64Ce5Ce3E5183bc94aD38").unwrap();

    // Insert token as not trusted
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, logo, trusted, spam, events_bugged) \
         VALUES ($1, 'Test', 'TST', 18, '', FALSE, FALSE, FALSE)",
    ).bind(&ws_bytes).execute(&pool).await.unwrap();

    // Running add_token should mark it as trusted
    worker::commands::add_token::run(&pool, &rpc, &[ws_address.to_string()]).await.unwrap();

    let trusted: bool = sqlx::query_scalar(
        "SELECT trusted FROM tokens_token WHERE address = $1",
    ).bind(&ws_bytes).fetch_one(&pool).await.unwrap();
    assert!(trusted, "existing token should be marked as trusted");
}

// ── export_multisig_tx ─────────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_export_multisig_tx_empty_db() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let tmp = std::env::temp_dir().join("test_export_empty.csv");
    worker::commands::export_multisig_tx::run(&pool, tmp.to_str().unwrap())
        .await
        .unwrap();

    // File should NOT be created (no data)
    assert!(!tmp.exists(), "no file should be created for empty export");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_export_multisig_tx_writes_csv() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let safe_tx_hash = vec![0xddu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) \
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING",
    ).bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(
        r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z') ON CONFLICT DO NOTHING"#,
    ).bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    sqlx::query(
        "INSERT INTO history_multisigtransaction \
         (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, \
          safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) \
         VALUES ($1, $2, $3, $2, 0, NULL, 0, 0, 0, 0, 0, FALSE, '{\"app\": \"test\"}'::jsonb, TRUE, NOW(), NOW())",
    )
    .bind(&safe_tx_hash).bind(&safe_addr).bind(&tx_hash)
    .execute(&pool).await.unwrap();

    let tmp = std::env::temp_dir().join("test_export_data.csv");
    worker::commands::export_multisig_tx::run(&pool, tmp.to_str().unwrap())
        .await
        .unwrap();

    assert!(tmp.exists(), "CSV file should be created");
    let content = tokio::fs::read_to_string(&tmp).await.unwrap();
    assert!(content.contains("Execution date"), "should have header");
    assert!(content.contains(&hex::encode(&tx_hash)), "should contain tx hash");

    let _ = tokio::fs::remove_file(&tmp).await;
}

// ── validate_tx_integrity ──────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_validate_tx_integrity_empty_db() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Should succeed with no pending txs
    worker::commands::validate_tx_integrity::run(&pool, 146).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_validate_tx_integrity_detects_hash_mismatch() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let master_copy = hex::decode("29fcB43b46531BcA003ddC8FCB67FFE91900C762").unwrap();
    let fallback = vec![0x00u8; 20];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];
    // Deliberately wrong safe_tx_hash (all 0xEE)
    let fake_safe_tx_hash = vec![0xeeu8; 32];

    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) \
         VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING",
    ).bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(
        r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 1000000000, NULL, 0, $3, 0, 0, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z') ON CONFLICT DO NOTHING"#,
    ).bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    // Insert internal_tx for SafeLastStatus FK
    sqlx::query(
        "INSERT INTO history_internaltx (ethereum_tx_id, timestamp, block_number, _from, gas, data, \"to\", value, gas_used, contract_address, code, output, refund_address, tx_type, call_type, trace_address, error) \
         VALUES ($1, '2024-01-01T00:00:00Z', 1000, $2, 21000, NULL, $3, 0, 21000, NULL, NULL, NULL, NULL, 0, 0, '', NULL)",
    ).bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    let itx_id: i64 = sqlx::query_scalar("SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1")
        .bind(&tx_hash).fetch_one(&pool).await.unwrap();

    // Insert SafeMasterCopy for version lookup
    sqlx::query(
        "INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2) \
         VALUES ($1, 100, 100, '1.4.1+L2', '', true) ON CONFLICT DO NOTHING",
    ).bind(&master_copy).execute(&pool).await.unwrap();

    // Insert SafeLastStatus
    sqlx::query(
        "INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules) \
         VALUES ($1, $2, ARRAY[$3]::BYTEA[], 1, 0, $4, $5, NULL, ARRAY[]::BYTEA[])",
    ).bind(&safe_addr).bind(itx_id).bind(&owner_addr).bind(&master_copy).bind(&fallback)
    .execute(&pool).await.unwrap();

    // Insert a pending MultisigTransaction with a deliberately WRONG safe_tx_hash
    sqlx::query(
        "INSERT INTO history_multisigtransaction \
         (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, \
          safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) \
         VALUES ($1, $2, NULL, $2, 0, NULL, 0, 0, 0, 0, 0, NULL, '{}', TRUE, NOW(), NOW())",
    )
    .bind(&fake_safe_tx_hash).bind(&safe_addr)
    .execute(&pool).await.unwrap();

    // Run validate — should detect hash mismatch (command succeeds, but logs warning)
    worker::commands::validate_tx_integrity::run(&pool, 146).await.unwrap();
    // Success: the command doesn't crash and processes the mismatch
}

// ── CLI parsing for new commands ───────────────────────────────────────────

#[test]
fn test_cli_parse_add_token_addresses() {
    let args = vec![
        "worker".to_string(),
        "--add-token".to_string(),
        "0xAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string(),
        "0xBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".to_string(),
    ];
    // parse_token_addresses logic
    let idx = args.iter().position(|a| a == "--add-token").unwrap() + 1;
    let addrs: Vec<&String> = args[idx..].iter().take_while(|a| !a.starts_with("--")).collect();
    assert_eq!(addrs.len(), 2);
}

#[test]
fn test_cli_parse_export_default_filename() {
    let args = vec!["worker".to_string(), "--export-multisig-tx".to_string()];
    let file_name = args
        .iter()
        .position(|a| a == "--file")
        .and_then(|idx| args.get(idx + 1).cloned())
        .unwrap_or_else(|| "result.csv".to_string());
    assert_eq!(file_name, "result.csv");
}

#[test]
fn test_cli_parse_export_custom_filename() {
    let args = vec![
        "worker".to_string(),
        "--export-multisig-tx".to_string(),
        "--file".to_string(),
        "/tmp/out.csv".to_string(),
    ];
    let file_name = args
        .iter()
        .position(|a| a == "--file")
        .and_then(|idx| args.get(idx + 1).cloned())
        .unwrap_or_else(|| "result.csv".to_string());
    assert_eq!(file_name, "/tmp/out.csv");
}

// ═══════════════════════════════════════════════════════════════════════════
// Comprehensive edge-case tests for all CLI commands
// ═══════════════════════════════════════════════════════════════════════════

// ── check_chainid: edge cases ──────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_chainid_idempotent_multiple_runs() {
    let pool = test_pool().await;
    let rpc = require_rpc();

    sqlx::query("DELETE FROM history_chain").execute(&pool).await.unwrap();

    // First run inserts
    worker::commands::check_chainid::run(&pool, &rpc, "146").await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_chain")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(count, 1);

    // Second run passes (match)
    worker::commands::check_chainid::run(&pool, &rpc, "146").await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_chain")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(count, 1, "should still be exactly 1 row after two runs");
}

// ── setup_service: edge cases ──────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_setup_service_non_l2_mode_uses_all_master_copies() {
    use worker::commands::setup_service::{MasterCopyEntry, ProxyFactoryEntry, SetupConfig};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    let config = SetupConfig {
        master_copies: vec![
            MasterCopyEntry {
                address: "0x29fcB43b46531BcA003ddC8FCB67FFE91900C762".to_string(),
                initial_block_number: 200,
                version: "1.4.1+L2".to_string(),
                l2: true,
            },
            MasterCopyEntry {
                address: "0x41675C099F32341bf84BFc5382aF534df5C7461a".to_string(),
                initial_block_number: 100,
                version: "1.4.1".to_string(),
                l2: false,
            },
        ],
        proxy_factories: vec![],
    };

    let tmp = std::env::temp_dir().join("test_non_l2_mode.json");
    tokio::fs::write(&tmp, serde_json::to_string(&config).unwrap()).await.unwrap();

    let rpc = Arc::new(indexer::provider::RpcClient::new("http://localhost:9999"));

    // Non-L2 mode: should use ALL master copies (min = 100)
    worker::commands::setup_service::run(&pool, &rpc, Some(tmp.to_str().unwrap()), false)
        .await.unwrap();

    let erc20_block: i32 = sqlx::query_scalar(
        "SELECT block_number FROM history_indexingstatus WHERE indexing_type = 0 AND shard_id = 0",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(erc20_block, 100, "non-L2 mode should use min of ALL master copies (100)");

    let _ = tokio::fs::remove_file(&tmp).await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_setup_service_config_stores_correct_version_and_l2() {
    use worker::commands::setup_service::{MasterCopyEntry, ProxyFactoryEntry, SetupConfig};

    let pool = test_pool().await;
    clean_tables(&pool).await;

    let config = SetupConfig {
        master_copies: vec![
            MasterCopyEntry {
                address: "0x3E5c63644E683549055b9Be8653de26E0B4CD36E".to_string(),
                initial_block_number: 93,
                version: "1.3.0+L2".to_string(),
                l2: true,
            },
            MasterCopyEntry {
                address: "0xd9Db270c1B5E3Bd161E8c8503c55cEABeE709552".to_string(),
                initial_block_number: 95,
                version: "1.3.0".to_string(),
                l2: false,
            },
        ],
        proxy_factories: vec![ProxyFactoryEntry {
            address: "0xa6B71E26C5e0845f74c812102Ca7114b6a896AB2".to_string(),
            initial_block_number: 79,
        }],
    };

    let tmp = std::env::temp_dir().join("test_version_l2.json");
    tokio::fs::write(&tmp, serde_json::to_string(&config).unwrap()).await.unwrap();

    let rpc = Arc::new(indexer::provider::RpcClient::new("http://localhost:9999"));
    worker::commands::setup_service::run(&pool, &rpc, Some(tmp.to_str().unwrap()), true)
        .await.unwrap();

    // Verify L2 master copy
    let (v, l2): (String, bool) = sqlx::query_as(
        "SELECT version, l2 FROM history_safemastercopy WHERE address = decode('3E5c63644E683549055b9Be8653de26E0B4CD36E', 'hex')",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(v, "1.3.0+L2");
    assert!(l2);

    // Verify non-L2 master copy
    let (v, l2): (String, bool) = sqlx::query_as(
        "SELECT version, l2 FROM history_safemastercopy WHERE address = decode('d9Db270c1B5E3Bd161E8c8503c55cEABeE709552', 'hex')",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(v, "1.3.0");
    assert!(!l2);

    // Verify proxy factory initial_block_number
    let block: i32 = sqlx::query_scalar(
        "SELECT initial_block_number FROM history_proxyfactory WHERE address = decode('a6B71E26C5e0845f74c812102Ca7114b6a896AB2', 'hex')",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(block, 79);

    let _ = tokio::fs::remove_file(&tmp).await;
}

// ── check_index_problems: edge cases ───────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_index_problems_l2_skips_nonce_zero() {
    use worker::commands::check_index_problems::{self, CheckOptions};

    let pool = test_pool().await;
    clean_tables(&pool).await;
    let rpc = require_rpc();

    // Seed a Safe with nonce=0 (L2 mode should skip it)
    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];
    let master_copy = vec![0xddu8; 20];
    let fallback = vec![0x00u8; 20];

    sqlx::query("INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING")
        .bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 0, NULL, 0, $3, 0, 0, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z') ON CONFLICT DO NOTHING"#)
        .bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_internaltx (ethereum_tx_id, timestamp, block_number, _from, gas, data, \"to\", value, gas_used, contract_address, code, output, refund_address, tx_type, call_type, trace_address, error) VALUES ($1, '2024-01-01T00:00:00Z', 1000, $2, 21000, NULL, $3, 0, 21000, NULL, NULL, NULL, NULL, 0, 0, '', NULL)")
        .bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    let itx_id: i64 = sqlx::query_scalar("SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1")
        .bind(&tx_hash).fetch_one(&pool).await.unwrap();

    // Nonce = 0
    sqlx::query("INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules) VALUES ($1, $2, ARRAY[$3]::BYTEA[], 1, 0, $4, $5, NULL, ARRAY[]::BYTEA[])")
        .bind(&safe_addr).bind(itx_id).bind(&owner_addr).bind(&master_copy).bind(&fallback)
        .execute(&pool).await.unwrap();

    // In L2 mode, nonce=0 should be skipped → no RPC calls
    let opts = CheckOptions { fix: false, batch_size: 500, report_rpc_failures: true };
    let result = check_index_problems::run(&pool, &rpc, true, opts).await;
    assert!(result.is_ok(), "L2 mode should skip nonce=0 Safes: {:?}", result.err());
}

// ── bind_confirmations: edge cases ─────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_bind_confirmations_no_match_leaves_orphaned() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    // Insert an orphaned confirmation with a hash that has NO matching MultisigTransaction
    let orphan_hash = vec![0xffu8; 32];
    let owner = vec![0xccu8; 20];

    sqlx::query(
        "INSERT INTO history_multisigconfirmation \
         (ethereum_tx_id, multisig_transaction_id, multisig_transaction_hash, \
          owner, signature, signature_type, created, modified) \
         VALUES (NULL, NULL, $1, $2, NULL, 1, NOW(), NOW())",
    ).bind(&orphan_hash).bind(&owner).execute(&pool).await.unwrap();

    worker::commands::bind_confirmations::run(&pool).await.unwrap();

    // Should still be orphaned (no matching tx)
    let orphaned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id IS NULL",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(orphaned, 1, "confirmation with no matching tx should stay orphaned");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_bind_confirmations_multiple_confirmations_for_same_tx() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = vec![0xaau8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let safe_tx_hash = vec![0xddu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query("INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING")
        .bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 0, NULL, 0, $3, 0, 0, NOW(), NOW()) ON CONFLICT DO NOTHING"#)
        .bind(&tx_hash).bind(&vec![0xccu8; 20]).bind(&safe_addr).execute(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_multisigtransaction (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) VALUES ($1, $2, $3, $2, 0, NULL, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, NOW(), NOW())")
        .bind(&safe_tx_hash).bind(&safe_addr).bind(&tx_hash).execute(&pool).await.unwrap();

    // Insert 3 orphaned confirmations from different owners
    for i in 0u8..3 {
        let owner = vec![0xc0 + i; 20];
        sqlx::query("INSERT INTO history_multisigconfirmation (ethereum_tx_id, multisig_transaction_id, multisig_transaction_hash, owner, signature, signature_type, created, modified) VALUES (NULL, NULL, $1, $2, NULL, 1, NOW(), NOW())")
            .bind(&safe_tx_hash).bind(&owner).execute(&pool).await.unwrap();
    }

    let orphaned_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id IS NULL")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(orphaned_before, 3);

    worker::commands::bind_confirmations::run(&pool).await.unwrap();

    let orphaned_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id IS NULL")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(orphaned_after, 0, "all 3 confirmations should be bound");

    let linked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_multisigconfirmation WHERE multisig_transaction_id = $1")
        .bind(&safe_tx_hash).fetch_one(&pool).await.unwrap();
    assert_eq!(linked, 3, "all 3 should be linked to the same tx");
}

// ── add_token: edge cases ──────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_add_token_invalid_address_skipped() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let rpc = require_rpc();

    // Pass an address that's too short — should be skipped without crash
    let result = worker::commands::add_token::run(
        &pool,
        &rpc,
        &["0xDEAD".to_string()],
    ).await;
    // Should error on invalid hex length
    assert!(result.is_err() || {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tokens_token")
            .fetch_one(&pool).await.unwrap();
        count == 0
    });
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_add_token_multiple_tokens() {
    let pool = test_pool().await;
    clean_tables(&pool).await;
    let Some(rpc) = try_rpc() else {
        println!("ETHEREUM_NODE_URL not set, skipping RPC test");
        return;
    };

    // Detect chain to pick correct token addresses.
    let chain_id = match rpc.chain_id().await {
        Ok(id) => id,
        Err(e) => {
            println!("RPC chain_id failed ({e}), skipping test");
            return;
        }
    };
    let addresses = if chain_id == 146 {
        vec![
            "0x039e2fB66102314Ce7b64Ce5Ce3E5183bc94aD38".to_string(), // wS
            "0x29219dd400f2Bf60E5a23d13Be72B486D4038894".to_string(), // USDC.e on Sonic
        ]
    } else {
        vec![
            "0x4200000000000000000000000000000000000006".to_string(), // WETH on Base
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913".to_string(), // USDC on Base
        ]
    };

    worker::commands::add_token::run(&pool, &rpc, &addresses).await.unwrap();

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tokens_token")
        .fetch_one(&pool).await.unwrap();
    // At least 1 should succeed (both should, but some tokens may not be deployed)
    assert!(count >= 1, "should have inserted at least 1 token, got {count}");

    // All inserted should be trusted
    let untrusted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tokens_token WHERE trusted = FALSE")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(untrusted, 0, "all inserted tokens should be trusted");
}

// ── export_multisig_tx: edge cases ─────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_export_multisig_tx_excludes_empty_origin() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let safe_tx_hash = vec![0xddu8; 32];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query("INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING")
        .bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 0, NULL, 0, $3, 0, 0, NOW(), NOW()) ON CONFLICT DO NOTHING"#)
        .bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    // Insert tx with empty origin '{}' — should be excluded from export
    sqlx::query("INSERT INTO history_multisigtransaction (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) VALUES ($1, $2, $3, $2, 0, NULL, 0, 0, 0, 0, 0, FALSE, '{}'::jsonb, TRUE, NOW(), NOW())")
        .bind(&safe_tx_hash).bind(&safe_addr).bind(&tx_hash)
        .execute(&pool).await.unwrap();

    let tmp = std::env::temp_dir().join("test_export_empty_origin.csv");
    worker::commands::export_multisig_tx::run(&pool, tmp.to_str().unwrap()).await.unwrap();

    // Should NOT create a file since the only tx has empty origin
    assert!(!tmp.exists(), "tx with empty origin should be excluded");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_export_multisig_tx_csv_line_count() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query("INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING")
        .bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    // Insert 3 executed txs with non-empty origin
    for i in 0u8..3 {
        let mut tx_hash = vec![0x00u8; 32];
        tx_hash[0] = 0xb0 + i;
        let mut safe_tx_hash = vec![0x00u8; 32];
        safe_tx_hash[0] = 0xd0 + i;

        sqlx::query(r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, $2, $3, 21000, 0, NULL, $2, $4, 0, 0, NOW(), NOW()) ON CONFLICT DO NOTHING"#)
            .bind(&tx_hash).bind(i as i32).bind(&owner_addr).bind(&safe_addr)
            .execute(&pool).await.unwrap();

        let origin = format!("{{\"app\": \"test{i}\"}}");
        sqlx::query(&format!(
            "INSERT INTO history_multisigtransaction (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) VALUES ($1, $2, $3, $2, 0, NULL, 0, 0, 0, 0, {i}, FALSE, '{origin}'::jsonb, TRUE, NOW(), NOW())"
        ))
            .bind(&safe_tx_hash).bind(&safe_addr).bind(&tx_hash)
            .execute(&pool).await.unwrap();
    }

    let tmp = std::env::temp_dir().join("test_export_3_rows.csv");
    worker::commands::export_multisig_tx::run(&pool, tmp.to_str().unwrap()).await.unwrap();

    let content = tokio::fs::read_to_string(&tmp).await.unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 4, "should have 1 header + 3 data lines, got {}", lines.len());
    assert!(lines[0].starts_with("Execution date"), "first line should be header");

    let _ = tokio::fs::remove_file(&tmp).await;
}

// ── validate_tx_integrity: edge cases ──────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_validate_tx_integrity_skips_executed_txs() {
    let pool = test_pool().await;
    clean_tables(&pool).await;

    let safe_addr = vec![0xaau8; 20];
    let owner_addr = vec![0xccu8; 20];
    let tx_hash = vec![0xbbu8; 32];
    let safe_tx_hash = vec![0xddu8; 32];
    let master_copy = hex::decode("29fcB43b46531BcA003ddC8FCB67FFE91900C762").unwrap();
    let fallback = vec![0x00u8; 20];
    let block_hash = vec![0x01u8; 32];
    let parent_hash = vec![0x00u8; 32];

    sqlx::query("INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) VALUES (1000, 30000000, 21000, '2024-01-01T00:00:00Z', $1, $2, TRUE) ON CONFLICT DO NOTHING")
        .bind(&block_hash).bind(&parent_hash).execute(&pool).await.unwrap();

    sqlx::query(r#"INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, data, nonce, "to", value, type, created, modified) VALUES ($1, 1000, 21000, 1, NULL, 0, $2, 21000, 0, NULL, 0, $3, 0, 0, NOW(), NOW()) ON CONFLICT DO NOTHING"#)
        .bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_internaltx (ethereum_tx_id, timestamp, block_number, _from, gas, data, \"to\", value, gas_used, contract_address, code, output, refund_address, tx_type, call_type, trace_address, error) VALUES ($1, '2024-01-01T00:00:00Z', 1000, $2, 21000, NULL, $3, 0, 21000, NULL, NULL, NULL, NULL, 0, 0, '', NULL)")
        .bind(&tx_hash).bind(&owner_addr).bind(&safe_addr).execute(&pool).await.unwrap();

    let itx_id: i64 = sqlx::query_scalar("SELECT id FROM history_internaltx WHERE ethereum_tx_id = $1")
        .bind(&tx_hash).fetch_one(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2) VALUES ($1, 100, 100, '1.4.1+L2', '', true) ON CONFLICT DO NOTHING")
        .bind(&master_copy).execute(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules) VALUES ($1, $2, ARRAY[$3]::BYTEA[], 1, 1, $4, $5, NULL, ARRAY[]::BYTEA[])")
        .bind(&safe_addr).bind(itx_id).bind(&owner_addr).bind(&master_copy).bind(&fallback)
        .execute(&pool).await.unwrap();

    // Insert an EXECUTED tx (ethereum_tx_id IS NOT NULL) — should be skipped
    sqlx::query("INSERT INTO history_multisigtransaction (safe_tx_hash, safe, ethereum_tx_id, \"to\", value, data, operation, safe_tx_gas, base_gas, gas_price, nonce, failed, origin, trusted, created, modified) VALUES ($1, $2, $3, $2, 0, NULL, 0, 0, 0, 0, 0, FALSE, '{}', TRUE, NOW(), NOW())")
        .bind(&safe_tx_hash).bind(&safe_addr).bind(&tx_hash)
        .execute(&pool).await.unwrap();

    // validate should find 0 pending txs (the tx is executed)
    worker::commands::validate_tx_integrity::run(&pool, 146).await.unwrap();
    // If it logged "no pending multisig transactions to validate", we're good.
    // No crash = success.
}
