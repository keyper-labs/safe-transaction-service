use sqlx::postgres::PgPoolOptions;

use common::events::EventPublisher;
use common::AppConfig;

use crate::state::AppState;

/// Build an `AppState` suitable for tests that do not touch the database.
///
/// The pool is created with zero minimum connections and will never actually
/// connect unless a test explicitly issues a query.
pub fn test_state() -> AppState {
    let config = AppConfig {
        database_url: "postgres://localhost/unused".to_string(),
        ethereum_node_url: None,
        ethereum_tracing_node_url: None,
        eth_l2_network: true,
        eth_reorg_blocks: 10,
        celery_broker_url: None,
        events_queue_url: None,
        events_queue_exchange_name: "safe-transactions".to_string(),
        redis_url: "redis://localhost:6379".to_string(),
        db_min_conns: 0,
        db_max_conns: 1,
        db_statement_timeout_ms: 60000,
        debug: false,
        tokens_logo_base_uri: "https://tokens-logo.localhost/".to_string(),
        chain_id: "1".to_string(),
        enable_analytics: false,
    };

    // Lazy pool: will not connect until first query
    let pool = PgPoolOptions::new()
        .min_connections(0)
        .max_connections(1)
        .connect_lazy(&config.database_url)
        .unwrap();

    AppState::new(pool, config, EventPublisher::disabled())
}
