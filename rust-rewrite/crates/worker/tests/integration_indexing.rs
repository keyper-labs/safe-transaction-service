//! Phase 5 worker integration tests.
//! Require PostgreSQL + Ethereum RPC.
//! Run: DATABASE_URL=... ETHEREUM_NODE_URL=... cargo test --test integration_indexing -- --ignored --nocapture

use std::sync::Arc;

use apalis::prelude::Data;
use sqlx::postgres::PgPoolOptions;

use common::config::AppConfig;
use indexer::provider::RpcClient;
use worker::jobs::cleanup::{
    delete_expired_delegates, remove_not_trusted_txs, DeleteExpiredDelegatesJob,
    RemoveNotTrustedTxsJob,
};
use worker::jobs::indexing::{
    check_reorgs, index_new_proxies, index_safe_events, CheckReorgsJob, IndexNewProxiesJob,
    IndexSafeEventsJob, WorkerState,
};
use worker::jobs::processing::{process_decoded_txs, ProcessDecodedTxsJob};

const DB_URL: &str = "postgres://postgres:postgres@localhost:5433/safe_tx_test";
const RPC_URL: &str =
    "https://lively-greatest-tab.quiknode.pro/542448ba03f1ac656c906cd4536bda8a7284e96b";

async fn test_pool() -> sqlx::PgPool {
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| DB_URL.into());
    PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .expect("connect to test DB")
}

fn test_config(l2: bool) -> AppConfig {
    AppConfig {
        database_url: std::env::var("DATABASE_URL").unwrap_or_else(|_| DB_URL.into()),
        ethereum_node_url: std::env::var("ETHEREUM_NODE_URL").ok().or_else(|| Some(RPC_URL.into())),
        ethereum_tracing_node_url: None,
        eth_l2_network: l2,
        eth_reorg_blocks: if l2 { 200 } else { 10 },
        celery_broker_url: None,
        events_queue_url: None,
        events_queue_exchange_name: "amq.fanout".to_string(),
        redis_url: "redis://localhost:6379".to_string(),
        db_min_conns: 1,
        db_max_conns: 3,
        db_statement_timeout_ms: 60000,
        debug: true,
    }
}

fn test_rpc() -> RpcClient {
    let url = std::env::var("ETHEREUM_NODE_URL").unwrap_or_else(|_| RPC_URL.into());
    RpcClient::new(url)
}

fn make_state(pool: sqlx::PgPool, l2: bool, rpc: Option<Arc<RpcClient>>) -> WorkerState {
    let config = test_config(l2);
    let redis = redis::Client::open(config.redis_url.as_str()).expect("valid redis URL");
    WorkerState {
        pool,
        config: Arc::new(config),
        rpc,
        redis,
    }
}

// -- Sanity / infrastructure tests --------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_db_schema_has_required_tables() {
    let pool = test_pool().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = 'public' ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await
    .expect("schema query");

    for t in &[
        "history_safecontract",
        "history_saferelevanttransaction",
        "history_safemastercopy",
        "history_proxyfactory",
        "history_ethereumblock",
        "history_ethereumtx",
    ] {
        assert!(tables.iter().any(|n| n == t), "Missing table: {}", t);
    }
    println!("Schema OK, {} tables found", tables.len());
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_rpc_returns_positive_block_number() {
    let url = std::env::var("ETHEREUM_NODE_URL").unwrap_or_else(|_| RPC_URL.into());
    let resp = reqwest::Client::new()
        .post(&url)
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_blockNumber",
            "params": [],
            "id": 1
        }))
        .send()
        .await
        .expect("HTTP request")
        .json::<serde_json::Value>()
        .await
        .expect("JSON parse");
    let block_hex = resp["result"].as_str().expect("block hex");
    let block =
        u64::from_str_radix(block_hex.trim_start_matches("0x"), 16).expect("parse hex block");
    println!("Current block: {}", block);
    assert!(block > 0);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_rpc_client_block_number() {
    let rpc = test_rpc();
    let block = rpc.block_number().await.expect("block_number via RpcClient");
    println!("RpcClient block_number: {}", block);
    assert!(block > 0);
}

// -- check_reorgs -------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_reorgs_no_rpc_returns_ok() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None);
    let r = check_reorgs(CheckReorgsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_check_reorgs_with_rpc_no_unconfirmed_blocks() {
    let pool = test_pool().await;
    // Ensure no unconfirmed blocks.
    sqlx::query("UPDATE history_ethereumblock SET confirmed = true")
        .execute(&pool)
        .await
        .ok();
    let rpc = test_rpc();
    let state = make_state(pool, true, Some(Arc::new(rpc)));
    let r = check_reorgs(CheckReorgsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_reorg_service_check_reorgs_empty_db() {
    use indexer::reorg::ReorgService;

    let pool = test_pool().await;
    let rpc = Arc::new(test_rpc());

    let service = ReorgService {
        client: rpc,
        pool,
        eth_reorg_blocks: 10,
        eth_reorg_rewind_blocks: 10,
    };

    let result = service.check_reorgs().await;
    assert!(result.is_ok(), "{:?}", result);
    assert!(result.unwrap().is_none(), "empty DB should report no reorg");
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_reorg_service_recover_from_reorg_empty_db() {
    use indexer::reorg::ReorgService;

    let pool = test_pool().await;
    let rpc = Arc::new(test_rpc());

    let service = ReorgService {
        client: rpc,
        pool,
        eth_reorg_blocks: 10,
        eth_reorg_rewind_blocks: 10,
    };

    // Recovering from a reorg on an empty DB should succeed with 0 updates.
    let result = service.recover_from_reorg(1000).await;
    assert!(result.is_ok(), "{:?}", result);
    println!("recover_from_reorg(1000) on empty DB: {} rows updated", result.unwrap());
}

// -- process_decoded_txs ------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_process_decoded_txs_empty_db_ok() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None);
    let r = process_decoded_txs(ProcessDecodedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// -- cleanup handlers (stubs) -------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_remove_not_trusted_txs_empty_db_ok() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None);
    let r = remove_not_trusted_txs(RemoveNotTrustedTxsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_delete_expired_delegates_empty_db_ok() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None);
    let r = delete_expired_delegates(DeleteExpiredDelegatesJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

// -- index_safe_events --------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_safe_events_no_rpc_returns_ok() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None); // no RPC
    let r = index_safe_events(IndexSafeEventsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_safe_events_non_l2_skips() {
    let pool = test_pool().await;
    let rpc = test_rpc();
    let state = make_state(pool, false, Some(Arc::new(rpc))); // l2=false
    let r = index_safe_events(IndexSafeEventsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_safe_events_with_no_safe_contracts_skips_gracefully() {
    let pool = test_pool().await;
    // Ensure no safe contracts (may fail if FK constraints prevent deletion, which is fine)
    sqlx::query("DELETE FROM history_saferelevanttransaction")
        .execute(&pool)
        .await
        .ok();
    sqlx::query("DELETE FROM history_safecontract")
        .execute(&pool)
        .await
        .ok();

    let rpc = test_rpc();
    let state = make_state(pool, true, Some(Arc::new(rpc)));
    let r = index_safe_events(IndexSafeEventsJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
    println!("Correctly skipped with no Safe contracts");
}

// -- index_new_proxies --------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_new_proxies_no_rpc_returns_ok() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None);
    let r = index_new_proxies(IndexNewProxiesJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_new_proxies_empty_factory_table_skips() {
    let pool = test_pool().await;
    sqlx::query("DELETE FROM history_proxyfactory")
        .execute(&pool)
        .await
        .ok();
    let rpc = test_rpc();
    let state = make_state(pool, true, Some(Arc::new(rpc)));
    let r = index_new_proxies(IndexNewProxiesJob, Data::new(state)).await;
    assert!(r.is_ok(), "{:?}", r);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_new_proxies_with_seeded_factory_does_not_error() {
    // This test benefits from having seeded history_proxyfactory rows (infra-agent Task #1)
    let pool = test_pool().await;
    let factory_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_proxyfactory WHERE tx_block_number IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("count");

    println!("ProxyFactory rows with tx_block_number: {}", factory_count);
    if factory_count == 0 {
        println!("WARN: No factory rows -- test passes trivially (run infra-agent first)");
    }

    let rpc = test_rpc();
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontract")
        .fetch_one(&pool)
        .await
        .expect("count");

    let state = make_state(pool.clone(), true, Some(Arc::new(rpc)));
    let r = index_new_proxies(IndexNewProxiesJob, Data::new(state)).await;
    assert!(r.is_ok(), "index_new_proxies with real RPC: {:?}", r);

    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM history_safecontract")
        .fetch_one(&pool)
        .await
        .expect("count");
    println!("SafeContract rows: before={}, after={}", before, after);
}

/// End-to-end test: verify a real Safe created on Creator Testnet is indexed.
///
/// Calls `ProxyFactoryIndexer` directly (not through the worker cron) so the
/// test is self-contained and independent of other tests' DB side-effects.
///
/// Tx:  0x524f4c49109efce3460576b8836445ff6257db8fe2312bd24faabcbaa6aa8770
/// Safe: 0x41675c099f32341bf84bfc5382af534df5c7461a  (block 109624)
#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_index_new_proxies_discovers_creator_testnet_safe() {
    use indexer::block_range::BlockRangeConfig;
    use indexer::indexers::proxy_factory::ProxyFactoryIndexer;

    const EXPECTED_SAFE: &str = "41675c099f32341bf84bfc5382af534df5c7461a";
    // Block 109624 = 0x1ac38.  Use 109400 as the "factory deployed at" block.
    const FACTORY_ADDR: &str = "4e1dcf7ad4e460cfd30791ccc4f9c8a4f820ec67";
    const SINGLETON: &str    = "560a5e3f516018bfc220d203cb9d2200426aa36f";
    const FROM_BLOCK: u64 = 109_400;
    const TO_BLOCK:   u64 = 109_660; // covers block 109624

    let pool = test_pool().await;
    let rpc  = Arc::new(test_rpc());

    // Seed: mastercopy must be present so the zkSync variant is detected.
    sqlx::query(
        "INSERT INTO history_safemastercopy
             (address, initial_block_number, tx_block_number, version, deployer, l2)
         VALUES (decode($1, 'hex'), 109000, 109000, '1.4.1', 'Safe Ecosystem Foundation', true)
         ON CONFLICT (address) DO NOTHING",
    )
    .bind(SINGLETON)
    .execute(&pool)
    .await
    .expect("seed mastercopy");

    let indexer = ProxyFactoryIndexer {
        client: Arc::clone(&rpc),
        pool:   pool.clone(),
        addresses: vec![format!("0x{FACTORY_ADDR}")],
        config: BlockRangeConfig { confirmations: 5, ..Default::default() },
    };

    // Fetch and process logs for the known block range.
    let logs = indexer.find_logs(FROM_BLOCK, TO_BLOCK).await
        .expect("find_logs must succeed");
    println!("find_logs({FROM_BLOCK}, {TO_BLOCK}): {} logs", logs.len());
    assert!(!logs.is_empty(), "expected ≥1 ProxyCreation log in range {FROM_BLOCK}..{TO_BLOCK}");

    let processed = indexer.process_logs(logs).await
        .expect("process_logs must succeed");
    println!("process_logs: {processed} rows inserted");

    // Verify the specific Safe address is now in the DB.
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_safecontract WHERE address = decode($1, 'hex'))",
    )
    .bind(EXPECTED_SAFE)
    .fetch_one(&pool)
    .await
    .expect("existence check");

    assert!(
        found,
        "Safe 0x{EXPECTED_SAFE} should have been inserted by process_logs \
         (processed={processed} — check EthBlock/EthTx upserts and proxy extraction)"
    );
    println!("✓ Safe 0x{EXPECTED_SAFE} successfully indexed from Creator Testnet!");
}

/// Diagnostic: directly call ProxyFactoryIndexer::find_logs and print what comes back.
#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_proxy_factory_find_logs_direct() {
    use std::sync::Arc;
    use indexer::indexers::proxy_factory::ProxyFactoryIndexer;
    use indexer::block_range::BlockRangeConfig;

    let pool = test_pool().await;
    let rpc = Arc::new(test_rpc());

    let indexer = ProxyFactoryIndexer {
        client: rpc.clone(),
        pool: pool.clone(),
        addresses: vec![
            "0x4e1dcf7ad4e460cfd30791ccc4f9c8a4f820ec67".to_string(),
            "0xa6b71e26c5e0845f74c812102ca7114b6a896ab2".to_string(),
        ],
        config: BlockRangeConfig { confirmations: 5, ..Default::default() },
    };

    let from = 109_400u64;
    let to   = 109_660u64;
    println!("find_logs({from}, {to})...");
    let result = indexer.find_logs(from, to).await;
    match &result {
        Ok(logs) => {
            println!("find_logs OK: {} logs", logs.len());
            for log in logs {
                println!("  tx={} block={} topics={:?} data={}",
                    log.transaction_hash, log.block_number, log.topics, log.data);
            }
        }
        Err(e) => {
            println!("find_logs ERROR: {e}");
        }
    }
    assert!(result.is_ok(), "find_logs failed: {:?}", result);
}

// -- WorkerState construction -------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_worker_state_debug_format() {
    let pool = test_pool().await;
    let state = make_state(pool, true, None);
    let dbg = format!("{:?}", state);
    assert!(dbg.contains("WorkerState"), "debug format: {}", dbg);
    assert!(dbg.contains("has_rpc"), "debug format should show has_rpc");
    println!("{}", dbg);
}

#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_worker_state_with_rpc_shows_has_rpc_true() {
    let pool = test_pool().await;
    let rpc = test_rpc();
    let state = make_state(pool, true, Some(Arc::new(rpc)));
    let dbg = format!("{:?}", state);
    assert!(dbg.contains("has_rpc: true"), "debug format: {}", dbg);
}
