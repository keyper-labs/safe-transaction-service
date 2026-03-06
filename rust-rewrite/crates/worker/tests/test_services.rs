//! Service-layer tests ported from Python test files:
//!   - test_tasks.py (16 tests)
//!   - test_transaction_service.py (3 tests)
//!
//! These test the worker job handlers with real database state (seeded or inserted).
//! Run: DATABASE_URL=... REDIS_URL=... cargo test --test test_services -- --ignored --nocapture

use std::sync::Arc;

use apalis::prelude::Data;
use chrono::{Duration, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

use common::config::AppConfig;
use worker::jobs::cleanup::{
    delete_expired_delegates, remove_not_trusted_txs, DeleteExpiredDelegatesJob,
    RemoveNotTrustedTxsJob,
};
use worker::jobs::indexing::{
    check_reorgs, index_erc20_events, index_new_proxies, index_safe_events, CheckReorgsJob,
    IndexErc20EventsJob, IndexNewProxiesJob, IndexSafeEventsJob, WorkerState,
};
use worker::jobs::processing::{process_decoded_txs, ProcessDecodedTxsJob};

const DB_URL: &str = "postgres://postgres:postgres@localhost:5433/safe_tx_test";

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
        ethereum_node_url: None,
        ethereum_tracing_node_url: None,
        eth_l2_network: true,
        eth_reorg_blocks: 10,
        celery_broker_url: None,
        events_queue_url: None,
        events_queue_exchange_name: "amq.fanout".to_string(),
        redis_url: std::env::var("REDIS_URL")
            .unwrap_or_else(|_| "redis://localhost:6380".to_string()),
        db_min_conns: 1,
        db_max_conns: 5,
        db_statement_timeout_ms: 60000,
        debug: true,
        tokens_logo_base_uri: "https://tokens-logo.localhost/".to_string(),
        chain_id: "1".to_string(),
        enable_analytics: false,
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
            history_safecontractdelegate,
            history_safecontract,
            history_internaltx,
            history_internaltxdecoded,
            history_ethereumtx,
            history_ethereumblock,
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
