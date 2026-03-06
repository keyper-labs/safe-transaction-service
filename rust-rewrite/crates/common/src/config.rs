use std::env;

use dotenvy::dotenv;

use crate::errors::AppError;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
    pub ethereum_node_url: Option<String>,
    pub ethereum_tracing_node_url: Option<String>,
    pub eth_l2_network: bool,
    pub eth_reorg_blocks: u64,
    pub celery_broker_url: Option<String>,
    pub events_queue_url: Option<String>,
    pub events_queue_exchange_name: String,
    pub redis_url: String,
    pub db_min_conns: u32,
    pub db_max_conns: u32,
    pub db_statement_timeout_ms: i64,
    pub debug: bool,
    pub tokens_logo_base_uri: String,
    /// Chain ID for event publishing (e.g. "1" for mainnet).
    pub chain_id: String,
    /// Enable analytics endpoints and background jobs (from `ENABLE_ANALYTICS`).
    pub enable_analytics: bool,
}

fn parse_bool(val: &str) -> bool {
    matches!(val.to_lowercase().as_str(), "1" | "true" | "yes")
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

        let chain_id = env::var("CHAIN_ID")
            .unwrap_or_else(|_| "1".to_string());

        let enable_analytics = env::var("ENABLE_ANALYTICS")
            .map(|v| parse_bool(&v))
            .unwrap_or(false);

        Ok(Self {
            database_url,
            ethereum_node_url,
            ethereum_tracing_node_url,
            eth_l2_network,
            eth_reorg_blocks,
            celery_broker_url,
            events_queue_url,
            events_queue_exchange_name,
            redis_url,
            db_min_conns,
            db_max_conns,
            db_statement_timeout_ms,
            debug,
            tokens_logo_base_uri,
            chain_id,
            enable_analytics,
        })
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
        let _guard = ENV_LOCK.lock().unwrap();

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
        let _guard = ENV_LOCK.lock().unwrap();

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
        let _guard = ENV_LOCK.lock().unwrap();

        let saved_db = env::var("DATABASE_URL").ok();
        unsafe { env::remove_var("DATABASE_URL") };

        let result = AppConfig::from_env();
        assert!(result.is_err());

        restore_env("DATABASE_URL", saved_db);
    }

    #[test]
    fn test_default_reorg_blocks_l2_is_200() {
        // Python defaults to 200 for L2 mode — Rust now matches.
        let _guard = ENV_LOCK.lock().unwrap();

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
        let _guard = ENV_LOCK.lock().unwrap();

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
        let _guard = ENV_LOCK.lock().unwrap();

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
