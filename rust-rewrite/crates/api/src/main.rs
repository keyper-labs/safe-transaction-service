use std::net::SocketAddr;

use axum::extract::Request;
use common::events::EventPublisher;
use common::logging::init_logging;
use common::view_cache::ViewCache;
use common::AppConfig;
use tokio::net::TcpListener;
use tracing::info;

mod address;
mod auth;
pub mod erc1271;
mod errors;
mod middleware;
mod openapi;
mod pagination;
mod routes;
mod state;

#[cfg(test)]
mod test_utils;

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    info!("received shutdown signal, shutting down gracefully...");
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_logging(false);

    let config =
        AppConfig::from_env().map_err(|e| anyhow::anyhow!("Config error: {e}"))?;

    let db = common::db::create_pool(&config).await?;

    let event_publisher = if config.disable_service_events {
        tracing::info!("Event publishing disabled (DISABLE_SERVICE_EVENTS=true)");
        EventPublisher::disabled()
    } else {
        EventPublisher::new(
            config.events_queue_url.as_deref(),
            config.events_queue_exchange_name.clone(),
        )
        .await?
    };

    // Initialize view cache if timeout > 0
    let view_cache = if config.cache_view_default_timeout > 0 {
        match common::redis_client::create_redis(&config).await {
            Ok(redis_conn) => {
                info!(
                    "View cache enabled (timeout={}s)",
                    config.cache_view_default_timeout
                );
                Some(ViewCache::new(redis_conn, config.cache_view_default_timeout))
            }
            Err(e) => {
                tracing::warn!("Failed to connect to Redis for view cache: {e}. Caching disabled.");
                None
            }
        }
    } else {
        info!("View cache disabled (CACHE_VIEW_DEFAULT_TIMEOUT=0)");
        None
    };

    let metrics_handle = middleware::metrics::setup_prometheus();

    let app_state = state::AppState::new(db, config, event_publisher, view_cache, metrics_handle);

    // NormalizePathLayer::trim_trailing_slash() strips trailing slashes so
    // both `/api/v1/safes/0x.../` and `/api/v1/safes/0x...` hit the same
    // handler.  This mirrors Django's APPEND_SLASH that the client-gateway
    // relies on.  Must be applied as an outer tower Service (not an Axum
    // layer) so it runs BEFORE Axum's route matching.
    let app = routes::router().with_state(app_state);

    // Wrap with NormalizePath to trim trailing slashes so both
    // `/api/v1/safes/0x.../` and `/api/v1/safes/0x...` resolve.
    // This mirrors Django's APPEND_SLASH that the client-gateway relies on.
    // NormalizePath trims trailing slashes so both `/safes/0x.../` and
    // `/safes/0x...` resolve. Mirrors Django APPEND_SLASH for the
    // client-gateway.
    let app = tower::ServiceBuilder::new()
        .layer(tower_http::normalize_path::NormalizePathLayer::trim_trailing_slash())
        .service(app);

    let port = std::env::var("PORT")
        .unwrap_or_else(|_| "8000".to_string())
        .parse::<u16>()
        .unwrap_or(8000);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));

    info!("Starting safe-transaction-service-rs on {addr}");
    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, tower::make::Shared::new(app))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}
