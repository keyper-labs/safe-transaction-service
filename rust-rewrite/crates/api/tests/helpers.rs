use std::sync::OnceLock;

use axum::body::Body;
use axum::http::Request;
use axum::Router;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt; // for `oneshot`

use common::events::EventPublisher;
use common::AppConfig;

static TEST_METRICS_HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

fn get_test_metrics_handle() -> PrometheusHandle {
    TEST_METRICS_HANDLE
        .get_or_init(|| {
            PrometheusBuilder::new()
                .install_recorder()
                .expect("failed to install test Prometheus recorder")
        })
        .clone()
}

/// Build a real PgPool pointing at the Docker-Compose test database.
pub async fn test_pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5435/safe_tx_test".into());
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
    let config = AppConfig::test_default();
    let state = api::state::AppState::new(pool, config, EventPublisher::disabled(), None, get_test_metrics_handle());
    api::routes::router().with_state(state)
}

/// Build a Router with a custom AppConfig, ready for `oneshot`.
pub async fn test_app_with_config(pool: PgPool, config: AppConfig) -> Router {
    let state = api::state::AppState::new(pool, config, EventPublisher::disabled(), None, get_test_metrics_handle());
    api::routes::router().with_state(state)
}

/// Send a request through the app and return (status_code, json_body).
/// Automatically strips trailing slashes from the request URI to match
/// the production NormalizePathLayer behavior.
pub async fn response_json(
    app: Router,
    req: Request<Body>,
) -> (u16, serde_json::Value) {
    // Strip trailing slash from URI to match production NormalizePath behavior.
    // In production, NormalizePathLayer runs before Axum routing, but in tests
    // we use Router directly, so we normalize here.
    let req = normalize_request_path(req);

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

/// Strip trailing slash from request URI path (matching NormalizePathLayer behavior).
/// Preserves query string if present.
fn normalize_request_path(req: Request<Body>) -> Request<Body> {
    let (mut parts, body) = req.into_parts();
    let path = parts.uri.path();
    if path.len() > 1 && path.ends_with('/') {
        let trimmed_path = path.trim_end_matches('/');
        let new_uri = if let Some(query) = parts.uri.query() {
            format!("{}?{}", trimmed_path, query)
        } else {
            trimmed_path.to_string()
        };
        if let Ok(parsed) = new_uri.parse() {
            parts.uri = parsed;
        }
    }
    Request::from_parts(parts, body)
}
