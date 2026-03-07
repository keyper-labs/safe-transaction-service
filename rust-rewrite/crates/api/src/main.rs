use std::net::SocketAddr;

use common::events::EventPublisher;
use common::logging::init_logging;
use common::AppConfig;
use tokio::net::TcpListener;
use tracing::info;

mod address;
mod auth;
mod errors;
mod middleware;
mod pagination;
mod routes;
mod state;

#[cfg(test)]
mod test_utils;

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

    let app_state = state::AppState::new(db, config, event_publisher);

    let app = routes::router().with_state(app_state);

    let port = std::env::var("PORT")
        .unwrap_or_else(|_| "8000".to_string())
        .parse::<u16>()
        .unwrap_or(8000);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));

    info!("Starting safe-transaction-service-rs on {addr}");
    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
