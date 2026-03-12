use std::sync::OnceLock;

use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use sqlx::postgres::PgPoolOptions;

use common::events::EventPublisher;
use common::AppConfig;

use crate::state::AppState;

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

/// Build an `AppState` suitable for tests that do not touch the database.
///
/// The pool is created with zero minimum connections and will never actually
/// connect unless a test explicitly issues a query.
pub fn test_state() -> AppState {
    let config = AppConfig {
        database_url: "postgres://localhost/unused".to_string(),
        db_min_conns: 0,
        db_max_conns: 1,
        ..AppConfig::test_default()
    };

    // Lazy pool: will not connect until first query
    let pool = PgPoolOptions::new()
        .min_connections(0)
        .max_connections(1)
        .connect_lazy(&config.database_url)
        .unwrap();

    AppState::new(pool, config, EventPublisher::disabled(), None, get_test_metrics_handle())
}
