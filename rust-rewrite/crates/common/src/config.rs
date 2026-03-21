use std::env;

use dotenvy::dotenv;

use crate::errors::AppError;

#[derive(Debug, Clone)]
pub struct AppConfig {
    // ── Database & Redis ─────────────────────────────────────────────────
    pub database_url: String,
    pub redis_url: String,
    pub db_min_conns: u32,
    pub db_max_conns: u32,
    pub db_statement_timeout_ms: i64,

    // ── Blockchain / RPC ─────────────────────────────────────────────────
    /// Primary RPC endpoint URL. Supports comma-separated list for multi-endpoint
    /// round-robin (e.g. `https://rpc1.com,https://rpc2.com`).
    pub ethereum_node_url: Option<String>,
    pub ethereum_tracing_node_url: Option<String>,
    pub eth_l2_network: bool,
    /// Chain ID for event publishing (e.g. "1" for mainnet).
    pub chain_id: String,

    // ── Indexing — block process limits ───────────────────────────────────
    /// Initial block batch for Safe events indexer (L2 mode).
    /// Django: `ETH_EVENTS_BLOCK_PROCESS_LIMIT` (default 50).
    pub eth_events_block_process_limit: u64,
    /// Max block batch for events; 0 = unlimited.
    /// Django: `ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX` (default 0).
    pub eth_events_block_process_limit_max: u64,
    /// Initial block batch for ERC20/721 Transfer events.
    /// Custom (not in Django — Django uses `ETH_EVENTS_BLOCK_PROCESS_LIMIT` for all).
    pub eth_erc20_block_process_limit: u64,
    /// Max block batch for ERC20/721; 0 = unlimited.
    /// Separate from safe events because Transfer events are much denser.
    pub eth_erc20_block_process_limit_max: u64,
    /// Initial block batch for ProxyFactory events.
    /// Custom (not in Django).
    pub eth_proxy_block_process_limit: u64,
    /// Max block batch for ProxyFactory; 0 = unlimited.
    /// Env: `ETH_PROXY_BLOCK_PROCESS_LIMIT_MAX` (default 10_000).
    /// Public RPCs (dRPC, SonicLabs) reject ranges over 10k blocks.
    pub eth_proxy_block_process_limit_max: u64,
    /// Initial block batch for internal tx indexer (L1 tracing mode).
    /// Django: `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT` (default 10_000).
    pub eth_internal_txs_block_process_limit: u64,
    /// Max block batch for internal tx; 0 = unlimited.
    /// Django: `ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT_MAX` (default 0).
    pub eth_internal_txs_block_process_limit_max: u64,

    // ── Indexing — reorg & safety ────────────────────────────────────────
    /// Confirmations before a block is considered final.
    /// Django: `ETH_REORG_BLOCKS` (default 200 L2, 10 L1).
    pub eth_reorg_blocks: u64,
    /// Blocks checked per reorg detection batch.
    /// Django: `ETH_REORG_BLOCKS_BATCH` (default 250).
    pub eth_reorg_blocks_batch: u64,
    /// Blocks to re-scan when near chain head (events indexer).
    /// Django: `ETH_EVENTS_BLOCKS_TO_REINDEX_AGAIN` (default 2).
    pub eth_events_blocks_to_reindex_again: u64,
    /// Blocks to re-scan when near chain head (internal tx indexer).
    /// Django: `ETH_INTERNAL_TXS_BLOCKS_TO_REINDEX_AGAIN` (default 1).
    pub eth_internal_txs_blocks_to_reindex_again: u64,
    /// Block distance considered "almost synced".
    /// Django: `ETH_EVENTS_UPDATED_BLOCK_BEHIND` (default 96).
    pub eth_events_updated_block_behind: u64,

    // ── Processing ───────────────────────────────────────────────────────
    /// Batch size for decoded transaction processing.
    /// Django: `ETH_INTERNAL_TX_DECODED_PROCESS_BATCH` (default 500).
    pub eth_internal_tx_decoded_process_batch: i64,

    // ── Worker — lock & timing ───────────────────────────────────────────
    /// Default lock timeout for worker tasks (seconds).
    /// Django: `CELERY_TASK_LOCK_TIMEOUT` (default 900).
    pub task_lock_timeout_secs: u64,

    // ── Events / messaging ───────────────────────────────────────────────
    pub celery_broker_url: Option<String>,
    pub events_queue_url: Option<String>,
    pub events_queue_exchange_name: String,
    /// Disable AMQP event publishing (useful during initial sync).
    /// Django: `DISABLE_SERVICE_EVENTS` (default false).
    pub disable_service_events: bool,

    // ── Token metadata ───────────────────────────────────────────────────
    pub tokens_logo_base_uri: String,
    /// Number of tokens to fetch balances for in a single batch RPC request.
    /// Django: `TOKENS_ERC20_GET_BALANCES_BATCH` (default 2000).
    /// From ~2500 some nodes raise HTTP 413.
    pub tokens_erc20_get_balances_batch: usize,

    // ── Feature flags ────────────────────────────────────────────────────
    pub debug: bool,
    /// Enable analytics endpoints and background jobs.
    /// Django: `ENABLE_ANALYTICS` (default false).
    pub enable_analytics: bool,

    // ── Security ──────────────────────────────────────────────────────────
    /// API key required to access admin endpoints (contract CRUD, job control, etc.).
    /// When unset or empty, admin endpoints return 403.
    /// Env: `ADMIN_API_KEY`
    pub admin_api_key: Option<String>,
    /// Banned EOA addresses that cannot propose or confirm transactions.
    /// Django: `BANNED_EOAS` (default empty set).
    /// Env: comma-separated checksummed addresses, e.g. "0xABC...,0xDEF..."
    pub banned_eoas: Vec<Vec<u8>>,
    /// Reject multisig transaction proposals with operation=1 (DELEGATE_CALL)
    /// unless the `to` address is in the trusted-for-delegate-call contract list.
    /// Django: `DISABLE_CREATION_MULTISIG_TRANSACTIONS_WITH_DELEGATE_CALL_OPERATION` (default false).
    pub disable_delegate_call_operations: bool,

    // ── HTTP caching ─────────────────────────────────────────────────
    /// Default Cache-Control max-age for GET responses (seconds).
    /// Set to 0 to disable HTTP caching. Env: `CACHE_PAGE_DEFAULT_TIMEOUT` (default 15).
    pub cache_page_default_timeout: u64,

    // ── View caching (Redis) ────────────────────────────────────────
    /// Default timeout for Redis view caching (seconds). 0 = disabled.
    /// Django: `CACHE_VIEW_DEFAULT_TIMEOUT` (default 0).
    pub cache_view_default_timeout: u64,
    /// Timeout for all-transactions view cache (seconds).
    /// Django: `CACHE_ALL_TXS_VIEW` (default 600 = 10 min).
    pub cache_all_txs_view_timeout: u64,

    // ── Transfer limits ──────────────────────────────────────────────
    /// Per-type transfer cap inside the UNION ALL query.
    /// Django: `TX_SERVICE_ALL_TXS_ENDPOINT_LIMIT_TRANSFERS` (default 1_000).
    /// Each of ERC20, ERC721, and Ether transfers is limited to this many rows
    /// before being UNIONed, so the max total is 3x this value.
    pub tx_service_all_txs_endpoint_limit_transfers: i64,

    // ── Sharding ────────────────────────────────────────────────────────
    /// Shard ID for this worker instance (0-based).
    /// Env: `WORKER_SHARD_ID` (default: 0).
    pub worker_shard_id: u64,
    /// Total number of shards across all worker instances.
    /// Env: `TOTAL_SHARDS` (default: 1).
    pub total_shards: u64,
    /// Batch size for the first scan of each shard.
    /// Must be small enough to avoid RPC timeout on dense blocks,
    /// but large enough to amortize per-request overhead.
    /// Env: `SHARD_INITIAL_BATCH` (default: 2000).
    pub shard_initial_batch: u64,
    /// Adaptive limit: cycle time (ms) above which batch is halved.
    /// Env: `SHARD_ADAPTIVE_HALVE_MS` (default: 120000).
    pub shard_adaptive_halve_ms: u64,
    /// Adaptive limit: cycle time (ms) above which batch shrinks 25%.
    /// Env: `SHARD_ADAPTIVE_SHRINK_MS` (default: 90000).
    pub shard_adaptive_shrink_ms: u64,
    /// Adaptive limit: cycle time (ms) below which batch grows 50%.
    /// Env: `SHARD_ADAPTIVE_GROW_MS` (default: 15000).
    pub shard_adaptive_grow_ms: u64,
    /// Adaptive limit: cycle time (ms) below which batch doubles.
    /// Env: `SHARD_ADAPTIVE_DOUBLE_MS` (default: 5000).
    pub shard_adaptive_double_ms: u64,
}

fn parse_bool(val: &str) -> bool {
    matches!(val.to_lowercase().as_str(), "1" | "true" | "yes")
}

fn parse_env_u64(key: &str, default: u64) -> u64 {
    env::var(key)
        .ok()
        .and_then(|v| v.replace('_', "").parse().ok())
        .unwrap_or(default)
}

/// Parse comma-separated hex addresses (with or without 0x prefix) into Vec<Vec<u8>>.
fn parse_address_list(val: &str) -> Vec<Vec<u8>> {
    val.split(',')
        .filter_map(|s| {
            let s = s.trim();
            if s.is_empty() {
                return None;
            }
            let hex = s.strip_prefix("0x").unwrap_or(s).to_lowercase();
            if hex.len() != 40 {
                return None;
            }
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
                .collect::<Option<Vec<u8>>>()
        })
        .collect()
}

impl AppConfig {
    pub fn from_env() -> Result<Self, AppError> {
        let _ = dotenv(); // ignore if .env not found

        let database_url = env::var("DATABASE_URL")
            .map_err(|_| AppError::Config("DATABASE_URL is required".to_string()))?;

        let ethereum_node_url = env::var("ETHEREUM_NODE_URL").ok();
        let ethereum_tracing_node_url = env::var("ETHEREUM_TRACING_NODE_URL").ok();

        let eth_l2_network = env::var("ETH_L2_NETWORK")
            .map(|v| parse_bool(&v))
            .unwrap_or_else(|_| ethereum_tracing_node_url.is_none());

        let eth_reorg_blocks = env::var("ETH_REORG_BLOCKS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| if eth_l2_network { 200 } else { 10 });

        let celery_broker_url = env::var("CELERY_BROKER_URL").ok();
        let events_queue_url = env::var("EVENTS_QUEUE_URL").ok();

        let events_queue_exchange_name = env::var("EVENTS_QUEUE_EXCHANGE_NAME")
            .unwrap_or_else(|_| "amq.fanout".to_string());

        let redis_url = env::var("REDIS_URL")
            .unwrap_or_else(|_| "redis://localhost:6379".to_string());

        let db_min_conns = env::var("DB_MIN_CONNECTIONS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);

        let db_max_conns = env::var("DB_MAX_CONNECTIONS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(100);

        let db_statement_timeout_ms = env::var("DB_STATEMENT_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60000);

        let debug = env::var("DEBUG")
            .map(|v| parse_bool(&v))
            .unwrap_or(false);

        let tokens_logo_base_uri = env::var("TOKENS_LOGO_BASE_URI")
            .unwrap_or_else(|_| "https://tokens-logo.localhost/".to_string());

        let tokens_erc20_get_balances_batch = parse_env_u64("TOKENS_ERC20_GET_BALANCES_BATCH", 2_000) as usize;

        let chain_id = env::var("CHAIN_ID")
            .unwrap_or_else(|_| "1".to_string());

        let enable_analytics = env::var("ENABLE_ANALYTICS")
            .map(|v| parse_bool(&v))
            .unwrap_or(false);

        // ── Indexing — block process limits ──────────────────────────────
        let eth_events_block_process_limit = parse_env_u64("ETH_EVENTS_BLOCK_PROCESS_LIMIT", 50_000);
        let eth_events_block_process_limit_max = parse_env_u64("ETH_EVENTS_BLOCK_PROCESS_LIMIT_MAX", 0);
        let eth_erc20_block_process_limit = parse_env_u64("ETH_ERC20_BLOCK_PROCESS_LIMIT", 5_000);
        let eth_erc20_block_process_limit_max = parse_env_u64("ETH_ERC20_BLOCK_PROCESS_LIMIT_MAX", 10_000);
        let eth_proxy_block_process_limit = parse_env_u64("ETH_PROXY_BLOCK_PROCESS_LIMIT", 200_000);
        let eth_proxy_block_process_limit_max = parse_env_u64("ETH_PROXY_BLOCK_PROCESS_LIMIT_MAX", 10_000);
        let eth_internal_txs_block_process_limit = parse_env_u64("ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT", 50_000);
        let eth_internal_txs_block_process_limit_max = parse_env_u64("ETH_INTERNAL_TXS_BLOCK_PROCESS_LIMIT_MAX", 0);

        // ── Indexing — reorg & safety ────────────────────────────────────
        let eth_reorg_blocks_batch = parse_env_u64("ETH_REORG_BLOCKS_BATCH", 250);
        let eth_events_blocks_to_reindex_again = parse_env_u64("ETH_EVENTS_BLOCKS_TO_REINDEX_AGAIN", 2);
        let eth_internal_txs_blocks_to_reindex_again = parse_env_u64("ETH_INTERNAL_TXS_BLOCKS_TO_REINDEX_AGAIN", 1);
        let eth_events_updated_block_behind = parse_env_u64("ETH_EVENTS_UPDATED_BLOCK_BEHIND", 96);

        // ── Processing ───────────────────────────────────────────────────
        let eth_internal_tx_decoded_process_batch = env::var("ETH_INTERNAL_TX_DECODED_PROCESS_BATCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(500i64);

        // ── Worker lock timeout ──────────────────────────────────────────
        let task_lock_timeout_secs = parse_env_u64("CELERY_TASK_LOCK_TIMEOUT", 900);

        // ── Events ───────────────────────────────────────────────────────
        let disable_service_events = env::var("DISABLE_SERVICE_EVENTS")
            .map(|v| parse_bool(&v))
            .unwrap_or(false);

        // ── Security ────────────────────────────────────────────────────
        let admin_api_key = env::var("ADMIN_API_KEY").ok().filter(|k| !k.is_empty());

        let banned_eoas = env::var("BANNED_EOAS")
            .map(|v| parse_address_list(&v))
            .unwrap_or_default();

        let disable_delegate_call_operations =
            env::var("DISABLE_CREATION_MULTISIG_TRANSACTIONS_WITH_DELEGATE_CALL_OPERATION")
                .map(|v| parse_bool(&v))
                .unwrap_or(false);

        // ── HTTP caching ──────────────────────────────────────────────
        let cache_page_default_timeout = parse_env_u64("CACHE_PAGE_DEFAULT_TIMEOUT", 15);

        // ── View caching (Redis) ─────────────────────────────────────
        let cache_view_default_timeout = parse_env_u64("CACHE_VIEW_DEFAULT_TIMEOUT", 0);
        let cache_all_txs_view_timeout = parse_env_u64("CACHE_ALL_TXS_VIEW", 600);

        // ── Transfer limits ───────────────────────────────────────────
        let tx_service_all_txs_endpoint_limit_transfers =
            parse_env_u64("TX_SERVICE_ALL_TXS_ENDPOINT_LIMIT_TRANSFERS", 1_000) as i64;

        // ── Sharding ──────────────────────────────────────────────────────
        let worker_shard_id = parse_env_u64("WORKER_SHARD_ID", 0);
        let total_shards = parse_env_u64("TOTAL_SHARDS", 1);
        if worker_shard_id >= total_shards {
            return Err(AppError::Config(format!(
                "WORKER_SHARD_ID ({worker_shard_id}) must be less than TOTAL_SHARDS ({total_shards})"
            )));
        }
        let shard_initial_batch = parse_env_u64("SHARD_INITIAL_BATCH", 2000);
        let shard_adaptive_halve_ms = parse_env_u64("SHARD_ADAPTIVE_HALVE_MS", 120_000);
        let shard_adaptive_shrink_ms = parse_env_u64("SHARD_ADAPTIVE_SHRINK_MS", 90_000);
        let shard_adaptive_grow_ms = parse_env_u64("SHARD_ADAPTIVE_GROW_MS", 15_000);
        let shard_adaptive_double_ms = parse_env_u64("SHARD_ADAPTIVE_DOUBLE_MS", 5_000);

        Ok(Self {
            database_url,
            redis_url,
            db_min_conns,
            db_max_conns,
            db_statement_timeout_ms,
            ethereum_node_url,
            ethereum_tracing_node_url,
            eth_l2_network,
            chain_id,
            eth_events_block_process_limit,
            eth_events_block_process_limit_max,
            eth_erc20_block_process_limit,
            eth_erc20_block_process_limit_max,
            eth_proxy_block_process_limit,
            eth_proxy_block_process_limit_max,
            eth_internal_txs_block_process_limit,
            eth_internal_txs_block_process_limit_max,
            eth_reorg_blocks,
            eth_reorg_blocks_batch,
            eth_events_blocks_to_reindex_again,
            eth_internal_txs_blocks_to_reindex_again,
            eth_events_updated_block_behind,
            eth_internal_tx_decoded_process_batch,
            task_lock_timeout_secs,
            celery_broker_url,
            events_queue_url,
            events_queue_exchange_name,
            disable_service_events,
            tokens_logo_base_uri,
            tokens_erc20_get_balances_batch,
            debug,
            enable_analytics,
            admin_api_key,
            banned_eoas,
            disable_delegate_call_operations,
            cache_page_default_timeout,
            cache_view_default_timeout,
            cache_all_txs_view_timeout,
            tx_service_all_txs_endpoint_limit_transfers,
            worker_shard_id,
            total_shards,
            shard_initial_batch,
            shard_adaptive_halve_ms,
            shard_adaptive_shrink_ms,
            shard_adaptive_grow_ms,
            shard_adaptive_double_ms,
        })
    }
}

impl AppConfig {
    /// Sensible defaults for tests. Callers can override individual fields
    /// using struct update syntax: `AppConfig { debug: true, ..AppConfig::test_default() }`.
    pub fn test_default() -> Self {
        Self {
            database_url: "postgres://postgres:postgres@localhost:5435/safe_tx_test".to_string(),
            redis_url: "redis://localhost:6381".to_string(),
            db_min_conns: 1,
            db_max_conns: 5,
            db_statement_timeout_ms: 60000,
            ethereum_node_url: None,
            ethereum_tracing_node_url: None,
            eth_l2_network: true,
            chain_id: "1".to_string(),
            eth_events_block_process_limit: 50_000,
            eth_events_block_process_limit_max: 0,
            eth_erc20_block_process_limit: 5_000,
            eth_erc20_block_process_limit_max: 10_000,
            eth_proxy_block_process_limit: 200_000,
            eth_proxy_block_process_limit_max: 10_000,
            eth_internal_txs_block_process_limit: 50_000,
            eth_internal_txs_block_process_limit_max: 0,
            eth_reorg_blocks: 10,
            eth_reorg_blocks_batch: 250,
            eth_events_blocks_to_reindex_again: 2,
            eth_internal_txs_blocks_to_reindex_again: 1,
            eth_events_updated_block_behind: 96,
            eth_internal_tx_decoded_process_batch: 500,
            task_lock_timeout_secs: 900,
            celery_broker_url: None,
            events_queue_url: None,
            events_queue_exchange_name: "amq.fanout".to_string(),
            disable_service_events: false,
            tokens_logo_base_uri: "https://tokens-logo.localhost/".to_string(),
            tokens_erc20_get_balances_batch: 2_000,
            debug: false,
            enable_analytics: false,
            admin_api_key: None,
            banned_eoas: vec![],
            disable_delegate_call_operations: false,
            cache_page_default_timeout: 15,
            cache_view_default_timeout: 0,
            cache_all_txs_view_timeout: 600,
            tx_service_all_txs_endpoint_limit_transfers: 1_000,
            worker_shard_id: 0,
            total_shards: 1,
            shard_initial_batch: 2000,
            shard_adaptive_halve_ms: 120_000,
            shard_adaptive_shrink_ms: 90_000,
            shard_adaptive_grow_ms: 15_000,
            shard_adaptive_double_ms: 5_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Serialize env-mutating tests
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn restore_env(key: &str, val: Option<String>) {
        match val {
            Some(v) => unsafe { env::set_var(key, v) },
            None => unsafe { env::remove_var(key) },
        }
    }

    #[test]
    fn test_from_env_with_required_vars() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Save env state
        let saved_db = env::var("DATABASE_URL").ok();
        let saved_node = env::var("ETHEREUM_NODE_URL").ok();
        let saved_tracing = env::var("ETHEREUM_TRACING_NODE_URL").ok();
        let saved_reorg = env::var("ETH_REORG_BLOCKS").ok();
        let saved_l2 = env::var("ETH_L2_NETWORK").ok();
        let saved_debug = env::var("DEBUG").ok();
        let saved_exchange = env::var("EVENTS_QUEUE_EXCHANGE_NAME").ok();
        let saved_redis = env::var("REDIS_URL").ok();

        unsafe {
            env::set_var("DATABASE_URL", "postgres://localhost/test");
            env::set_var("ETHEREUM_NODE_URL", "http://localhost:8545");
            env::set_var("ETHEREUM_TRACING_NODE_URL", "http://localhost:8546");
            env::set_var("ETH_REORG_BLOCKS", "20");
            env::set_var("ETH_L2_NETWORK", "false");
            env::set_var("DEBUG", "true");
            env::set_var("EVENTS_QUEUE_EXCHANGE_NAME", "my-exchange");
            env::set_var("REDIS_URL", "redis://myredis:6379");
        }

        let config = AppConfig::from_env().unwrap();

        assert_eq!(config.database_url, "postgres://localhost/test");
        assert_eq!(
            config.ethereum_node_url.as_deref(),
            Some("http://localhost:8545")
        );
        assert_eq!(
            config.ethereum_tracing_node_url.as_deref(),
            Some("http://localhost:8546")
        );
        assert!(!config.eth_l2_network);
        assert_eq!(config.eth_reorg_blocks, 20);
        assert!(config.debug);
        assert_eq!(config.events_queue_exchange_name, "my-exchange");
        assert_eq!(config.redis_url, "redis://myredis:6379");

        // Restore env
        restore_env("DATABASE_URL", saved_db);
        restore_env("ETHEREUM_NODE_URL", saved_node);
        restore_env("ETHEREUM_TRACING_NODE_URL", saved_tracing);
        restore_env("ETH_REORG_BLOCKS", saved_reorg);
        restore_env("ETH_L2_NETWORK", saved_l2);
        restore_env("DEBUG", saved_debug);
        restore_env("EVENTS_QUEUE_EXCHANGE_NAME", saved_exchange);
        restore_env("REDIS_URL", saved_redis);
    }

    #[test]
    fn test_l2_defaults_true_when_no_tracing_url() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_db = env::var("DATABASE_URL").ok();
        let saved_tracing = env::var("ETHEREUM_TRACING_NODE_URL").ok();
        let saved_l2 = env::var("ETH_L2_NETWORK").ok();

        unsafe {
            env::set_var("DATABASE_URL", "postgres://localhost/test");
            env::remove_var("ETHEREUM_TRACING_NODE_URL");
            env::remove_var("ETH_L2_NETWORK");
        }

        let config = AppConfig::from_env().unwrap();
        assert!(config.eth_l2_network);

        restore_env("DATABASE_URL", saved_db);
        restore_env("ETHEREUM_TRACING_NODE_URL", saved_tracing);
        restore_env("ETH_L2_NETWORK", saved_l2);
    }

    #[test]
    fn test_missing_database_url_returns_error() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_db = env::var("DATABASE_URL").ok();
        unsafe { env::remove_var("DATABASE_URL") };

        let result = AppConfig::from_env();

        // When a .env file is discoverable by dotenvy (it searches parent
        // directories), dotenv() inside from_env() will re-set DATABASE_URL
        // from that file, making the call succeed.  Detect this by checking
        // whether DATABASE_URL was re-populated after from_env().
        let restored_by_dotenv = env::var("DATABASE_URL").is_ok();
        if restored_by_dotenv {
            // dotenv found a .env with DATABASE_URL — from_env succeeds
            assert!(result.is_ok(),
                "from_env should succeed when dotenv restores DATABASE_URL");
        } else {
            assert!(result.is_err(),
                "missing DATABASE_URL without .env should return error");
        }

        restore_env("DATABASE_URL", saved_db);
    }

    #[test]
    fn test_default_reorg_blocks_l2_is_200() {
        // Python defaults to 200 for L2 mode — Rust now matches.
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_db = env::var("DATABASE_URL").ok();
        let saved_reorg = env::var("ETH_REORG_BLOCKS").ok();
        let saved_tracing = env::var("ETHEREUM_TRACING_NODE_URL").ok();
        let saved_l2 = env::var("ETH_L2_NETWORK").ok();

        unsafe {
            env::set_var("DATABASE_URL", "postgres://localhost/test");
            env::remove_var("ETH_REORG_BLOCKS");
            env::remove_var("ETHEREUM_TRACING_NODE_URL");
            env::remove_var("ETH_L2_NETWORK");
        }

        let config = AppConfig::from_env().unwrap();
        assert!(config.eth_l2_network);
        assert_eq!(config.eth_reorg_blocks, 200);

        restore_env("DATABASE_URL", saved_db);
        restore_env("ETH_REORG_BLOCKS", saved_reorg);
        restore_env("ETHEREUM_TRACING_NODE_URL", saved_tracing);
        restore_env("ETH_L2_NETWORK", saved_l2);
    }

    #[test]
    fn test_default_reorg_blocks_non_l2_is_10() {
        // Python defaults to 10 for non-L2 mode.
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_db = env::var("DATABASE_URL").ok();
        let saved_reorg = env::var("ETH_REORG_BLOCKS").ok();
        let saved_tracing = env::var("ETHEREUM_TRACING_NODE_URL").ok();
        let saved_l2 = env::var("ETH_L2_NETWORK").ok();

        unsafe {
            env::set_var("DATABASE_URL", "postgres://localhost/test");
            env::remove_var("ETH_REORG_BLOCKS");
            env::set_var("ETHEREUM_TRACING_NODE_URL", "http://localhost:8546");
            env::remove_var("ETH_L2_NETWORK");
        }

        let config = AppConfig::from_env().unwrap();
        assert!(!config.eth_l2_network);
        assert_eq!(config.eth_reorg_blocks, 10);

        restore_env("DATABASE_URL", saved_db);
        restore_env("ETH_REORG_BLOCKS", saved_reorg);
        restore_env("ETHEREUM_TRACING_NODE_URL", saved_tracing);
        restore_env("ETH_L2_NETWORK", saved_l2);
    }

    #[test]
    fn test_default_exchange_name_is_amq_fanout() {
        // Matches Python's default EVENTS_QUEUE_EXCHANGE_NAME.
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_db = env::var("DATABASE_URL").ok();
        let saved_exchange = env::var("EVENTS_QUEUE_EXCHANGE_NAME").ok();

        unsafe {
            env::set_var("DATABASE_URL", "postgres://localhost/test");
            env::remove_var("EVENTS_QUEUE_EXCHANGE_NAME");
        }

        let config = AppConfig::from_env().unwrap();
        assert_eq!(config.events_queue_exchange_name, "amq.fanout");

        restore_env("DATABASE_URL", saved_db);
        restore_env("EVENTS_QUEUE_EXCHANGE_NAME", saved_exchange);
    }

    #[test]
    fn test_parse_bool_variants() {
        assert!(parse_bool("1"));
        assert!(parse_bool("true"));
        assert!(parse_bool("True"));
        assert!(parse_bool("TRUE"));
        assert!(parse_bool("yes"));
        assert!(parse_bool("YES"));
        assert!(!parse_bool("0"));
        assert!(!parse_bool("false"));
        assert!(!parse_bool("no"));
        assert!(!parse_bool(""));
        assert!(!parse_bool("random"));
    }
}
