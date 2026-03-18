//! Phase 5 worker integration tests.
//! Require PostgreSQL + Ethereum RPC.
//! Run: DATABASE_URL=... ETHEREUM_NODE_URL=... cargo test --test integration_indexing -- --ignored --nocapture

use std::sync::Arc;

use apalis::prelude::Data;
use sqlx::postgres::PgPoolOptions;

use common::config::AppConfig;
use common::events::EventPublisher;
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

/// Decode a hex string (without 0x prefix) into bytes.
fn hex_decode(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

const DB_URL: &str = "postgres://postgres:postgres@localhost:5435/safe_tx_test";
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
        eth_l2_network: l2,
        eth_reorg_blocks: if l2 { 200 } else { 10 },
        db_max_conns: 3,
        debug: true,
        ..AppConfig::test_default()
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
        event_publisher: Arc::new(EventPublisher::disabled()),
        safe_address_cache: indexer::cache::SafeAddressCache::new(),
        block_timestamp_cache: indexer::cache::BlockTimestampCache::default(),
        processed_log_cache: indexer::cache::ProcessedLogCache::default(),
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

// ── Ported from Python test_safe_events_indexer.py ──────────────────────────

/// Port of Python test_safe_events_indexer — SafeEventsIndexer.process_log
/// writes EthereumTx, InternalTx, and InternalTxDecoded rows.
/// Requires a real DB to verify the SQL inserts.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_safe_events_process_log_inserts_rows() {
    use indexer::indexers::safe_events::SafeEventsIndexer;
    use indexer::provider::EthLog;
    use indexer::block_range::BlockRangeConfig;

    let pool = test_pool().await;

    // Clean up any previous test data
    sqlx::query("DELETE FROM history_internaltxdecoded WHERE function_name = 'setup' AND safe_address = decode('0059c65c3d2325d77e9288e022d24d3972b1799d', 'hex')")
        .execute(&pool).await.ok();
    sqlx::query("DELETE FROM history_internaltx WHERE _from = decode('0059c65c3d2325d77e9288e022d24d3972b1799d', 'hex')")
        .execute(&pool).await.ok();

    let rpc = Arc::new(test_rpc());
    let indexer = SafeEventsIndexer {
        client: rpc,
        pool: pool.clone(),
        config: BlockRangeConfig::default(),
        event_publisher: None,
        chain_id: "1".to_string(),
    };

    // SafeSetup event from Python mock data
    let log = EthLog {
        address: "0x0059c65c3d2325D77E9288E022D24d3972b1799D".to_string(),
        topics: vec![
            "0x141df868a6331af528e38c83b7aa03edc19be66e37ae67f9285bf4f8e3c6a1a8".to_string(),
            "0x000000000000000000000000a21e2615ed32ce9ddfc53a1b0ccfe689e9152f25".to_string(),
        ],
        data: "0x0000000000000000000000000000000000000000000000000000000000000080000000000000000000000000000000000000000000000000000000000000000100000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000100000000000000000000000022d491bde2303f2f43325b2108d26f1eaba1e32b".to_string(),
        block_number: "0x4c".to_string(),
        transaction_hash: "0x2b4d9886e32fdd5b05072b592c7b5d2e50020282cd7d234a2054e71458887c36".to_string(),
        block_hash: "0xdfa4d85183c64488211b6a270a9b1231463d014538fe61586fe83a650ca62576".to_string(),
        log_index: "0x0".to_string(),
        transaction_index: "0x0".to_string(),
    };

    let mut conn = pool.acquire().await.expect("acquire connection");
    let block_ts = chrono::Utc::now();
    let result = indexer.process_log(&log, block_ts, &mut *conn).await;
    assert!(result.is_ok(), "process_log must succeed: {:?}", result);

    // Verify EthereumTx was inserted
    let tx_hash = hex_decode("2b4d9886e32fdd5b05072b592c7b5d2e50020282cd7d234a2054e71458887c36");
    let tx_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_ethereumtx WHERE tx_hash = $1)",
    )
    .bind(&tx_hash)
    .fetch_one(&pool)
    .await
    .expect("tx check");
    assert!(tx_exists, "EthereumTx row must be inserted");

    // Verify InternalTxDecoded was inserted with function_name = 'setup'
    let decoded_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM history_internaltxdecoded WHERE function_name = 'setup')",
    )
    .fetch_one(&pool)
    .await
    .expect("decoded check");
    assert!(decoded_exists, "InternalTxDecoded row must be inserted with function_name='setup'");

    // Verify the SafeSetup args were decoded and include _owners, _threshold
    let args: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT arguments FROM history_internaltxdecoded WHERE function_name = 'setup' ORDER BY internal_tx_id DESC LIMIT 1",
    )
    .fetch_optional(&pool)
    .await
    .expect("args query")
    .map(|v: sqlx::types::Json<serde_json::Value>| v.0);

    if let Some(args) = args {
        assert!(
            args.get("_owners").is_some(),
            "SafeSetup decoded args must include _owners"
        );
        assert!(
            args.get("_threshold").is_some(),
            "SafeSetup decoded args must include _threshold"
        );
    }

    println!("test_safe_events_process_log_inserts_rows PASSED");
}

/// Port of Python test_safe_events_indexer — process_log is idempotent.
/// Processing the same event twice should not create duplicates.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_safe_events_process_log_is_idempotent() {
    use indexer::indexers::safe_events::SafeEventsIndexer;
    use indexer::provider::EthLog;
    use indexer::block_range::BlockRangeConfig;

    let pool = test_pool().await;
    let rpc = Arc::new(test_rpc());
    let indexer = SafeEventsIndexer {
        client: rpc,
        pool: pool.clone(),
        config: BlockRangeConfig::default(),
        event_publisher: None,
        chain_id: "1".to_string(),
    };

    // Use a unique tx hash for this test.
    // Use SafeSetup topic0 (known from Python mock) with well-formed data.
    let log = EthLog {
        address: "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        topics: vec![
            // SafeSetup topic0
            "0x141df868a6331af528e38c83b7aa03edc19be66e37ae67f9285bf4f8e3c6a1a8".to_string(),
            "0x000000000000000000000000a21e2615ed32ce9ddfc53a1b0ccfe689e9152f25".to_string(),
        ],
        data: "0x0000000000000000000000000000000000000000000000000000000000000080000000000000000000000000000000000000000000000000000000000000000100000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000100000000000000000000000022d491bde2303f2f43325b2108d26f1eaba1e32b".to_string(),
        block_number: "0xff".to_string(),
        transaction_hash: format!("0x{}", "ee".repeat(32)),
        block_hash: format!("0x{}", "ff".repeat(32)),
        log_index: "0x0".to_string(),
        transaction_index: "0x0".to_string(),
    };

    // Process twice
    let mut conn = pool.acquire().await.expect("acquire connection");
    let block_ts = chrono::Utc::now();
    indexer.process_log(&log, block_ts, &mut *conn).await.expect("first process_log");
    indexer.process_log(&log, block_ts, &mut *conn).await.expect("second process_log");

    // Verify only one InternalTx was created (ON CONFLICT DO NOTHING)
    let tx_hash = vec![0xeeu8; 32];
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_internaltx WHERE ethereum_tx_id = $1",
    )
    .bind(&tx_hash)
    .fetch_one(&pool)
    .await
    .expect("count");

    assert!(count <= 1, "process_log must be idempotent (found {} rows)", count);
    println!("test_safe_events_process_log_is_idempotent PASSED");
}

/// Port of Python test_check_reorgs — with real DB data.
/// Insert a block, verify check_reorgs detects mismatched hash.
#[tokio::test]
#[ignore = "requires PostgreSQL + Ethereum RPC"]
async fn test_reorg_service_detects_mismatched_block_hash() {
    use indexer::reorg::ReorgService;

    let pool = test_pool().await;
    let rpc = Arc::new(test_rpc());

    // Get current block number
    let current_block = rpc.block_number().await.expect("block_number");
    // Pick a block from 200 blocks ago (should be final)
    let test_block = current_block.saturating_sub(200);

    // Get the real block hash
    let real_block = rpc.get_block_by_number(test_block).await.expect("get_block");
    let real_hash_bytes: Vec<u8> = {
        let s = real_block.hash.strip_prefix("0x").unwrap_or(&real_block.hash);
        (0..s.len() / 2)
            .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
            .collect()
    };

    // Insert block with WRONG hash (fake hash)
    let fake_hash = vec![0xFFu8; 32];
    let parent_hash = vec![0u8; 32];
    let now = chrono::Utc::now();
    sqlx::query(
        "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
         VALUES ($1, 0, 0, $2, $3, $4, false)
         ON CONFLICT (number) DO UPDATE SET block_hash = $3, confirmed = false",
    )
    .bind(test_block as i32)
    .bind(now)
    .bind(&fake_hash)
    .bind(&parent_hash)
    .execute(&pool)
    .await
    .expect("insert fake block");

    let service = ReorgService {
        client: rpc.clone(),
        pool: pool.clone(),
        eth_reorg_blocks: 10,
        eth_reorg_rewind_blocks: 10,
    };

    // check_reorgs should detect the mismatch
    let result = service.check_reorgs().await.expect("check_reorgs");
    assert_eq!(
        result, Some(test_block),
        "check_reorgs should detect hash mismatch at block {test_block}"
    );

    // Now fix the block hash and verify it passes
    sqlx::query(
        "UPDATE history_ethereumblock SET block_hash = $1 WHERE number = $2",
    )
    .bind(&real_hash_bytes)
    .bind(test_block as i32)
    .execute(&pool)
    .await
    .expect("fix block hash");

    let result2 = service.check_reorgs().await.expect("check_reorgs after fix");
    assert!(
        result2.is_none(),
        "check_reorgs should return None after fixing block hash"
    );

    // Clean up
    sqlx::query("DELETE FROM history_ethereumblock WHERE number = $1")
        .bind(test_block as i32)
        .execute(&pool)
        .await
        .ok();

    println!("test_reorg_service_detects_mismatched_block_hash PASSED");
}

/// Port of Python test_recover_from_reorg — full recovery cycle with real DB.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_reorg_service_recover_from_reorg_cleans_blocks() {
    use indexer::reorg::ReorgService;

    let pool = test_pool().await;
    let rpc = Arc::new(test_rpc());

    let now = chrono::Utc::now();

    // Insert 5 blocks: 1000, 1500, 2000, 2500, 3000
    // Each block needs a unique block_hash and parent_hash (unique constraints).
    for block_num in [1000i32, 1500, 2000, 2500, 3000] {
        let mut block_hash = vec![0xAAu8; 32];
        block_hash[0] = (block_num & 0xFF) as u8;
        block_hash[1] = ((block_num >> 8) & 0xFF) as u8;
        let mut parent_hash = vec![0xBBu8; 32];
        parent_hash[0] = (block_num & 0xFF) as u8;
        parent_hash[1] = ((block_num >> 8) & 0xFF) as u8;

        sqlx::query(
            "INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
             VALUES ($1, 0, 0, $2, $3, $4, false)
             ON CONFLICT (number) DO UPDATE SET block_hash = EXCLUDED.block_hash, parent_hash = EXCLUDED.parent_hash, confirmed = false",
        )
        .bind(block_num)
        .bind(now)
        .bind(&block_hash)
        .bind(&parent_hash)
        .execute(&pool)
        .await
        .expect("insert block");
    }

    let service = ReorgService {
        client: rpc,
        pool: pool.clone(),
        eth_reorg_blocks: 10,
        eth_reorg_rewind_blocks: 10,
    };

    // Recover from reorg at block 2000
    let result = service.recover_from_reorg(2000).await;
    assert!(result.is_ok(), "recover_from_reorg must succeed: {:?}", result);

    // Blocks >= 2000 should be deleted
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_ethereumblock WHERE number >= 2000 AND number IN (1000, 1500, 2000, 2500, 3000)",
    )
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(remaining, 0, "blocks >= 2000 should be deleted");

    // Blocks < 2000 should remain
    let remaining_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_ethereumblock WHERE number < 2000 AND number IN (1000, 1500)",
    )
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(remaining_before, 2, "blocks < 2000 should remain");

    // Clean up
    sqlx::query("DELETE FROM history_ethereumblock WHERE number IN (1000, 1500)")
        .execute(&pool)
        .await
        .ok();

    println!("test_reorg_service_recover_from_reorg_cleans_blocks PASSED");
}
