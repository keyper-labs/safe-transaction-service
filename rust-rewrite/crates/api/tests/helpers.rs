use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use axum::Router;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt; // for `oneshot`

use common::AppConfig;

/// Build a real PgPool pointing at the Docker-Compose test database.
pub async fn test_pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5433/safe_tx_test".into());
    PgPoolOptions::new()
        .min_connections(1)
        .max_connections(5)
        .connect(&url)
        .await
        .expect("Failed to connect to test database")
}

/// Truncate all seeded tables so each test starts clean.
pub async fn clean_db(pool: &PgPool) {
    // Truncate safe messages tables if they exist (ignore errors)
    let _ = sqlx::query(
        "TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE",
    )
    .execute(pool)
    .await;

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
            history_ethereumtx,
            history_ethereumblock,
            tokens_token
         CASCADE",
    )
    .execute(pool)
    .await
    .expect("Failed to truncate tables");
}

/// Run the QA seed script.
pub async fn seed_db(pool: &PgPool) {
    let sql = include_str!("../../../scripts/seed_qa.sql");
    sqlx::raw_sql(sql)
        .execute(pool)
        .await
        .expect("Failed to seed database");
}

/// Build a Router wired to the given pool, ready for `oneshot`.
pub async fn test_app(pool: PgPool) -> Router {
    let config = AppConfig {
        database_url: String::new(),
        ethereum_node_url: None,
        ethereum_tracing_node_url: None,
        eth_l2_network: true,
        eth_reorg_blocks: 10,
        celery_broker_url: None,
        events_queue_url: None,
        events_queue_exchange_name: "safe-transactions".into(),
        redis_url: "redis://localhost:6380".into(),
        db_min_conns: 1,
        db_max_conns: 5,
        db_statement_timeout_ms: 60000,
        debug: false,
        tokens_logo_base_uri: "https://tokens-logo.localhost/".to_string(),
    };
    let decoder = common::tx_decoder::create_default_decoder();
    let state = api::state::AppState {
        db: Arc::new(pool),
        config: Arc::new(config),
        decoder: Arc::new(decoder),
    };
    api::routes::router().with_state(state)
}

/// Send a request through the app and return (status_code, json_body).
pub async fn response_json(
    app: Router,
    req: Request<Body>,
) -> (u16, serde_json::Value) {
    let resp = app.oneshot(req).await.expect("request failed");
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), 1_048_576)
        .await
        .expect("failed to read body");
    let body: serde_json::Value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    (status, body)
}
