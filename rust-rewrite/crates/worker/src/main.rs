use std::sync::Arc;

use anyhow::Context;
use common::config::AppConfig;
use common::db::create_pool;
use indexer::provider::RpcClient;
use tracing_subscriber::EnvFilter;

use worker::jobs::indexing::WorkerState;
use worker::worker::build_monitor;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Logging
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Config + DB pool
    let config = AppConfig::from_env().context("failed to load config")?;
    let pool = create_pool(&config).await.context("failed to create db pool")?;

    // RPC client (optional — only needed when ETHEREUM_NODE_URL is set)
    let rpc = config.ethereum_node_url.as_ref().map(|url| {
        tracing::info!(url = %url, "RPC client configured");
        Arc::new(RpcClient::new(url.clone()))
    });

    tracing::info!(
        l2_mode = config.eth_l2_network,
        reorg_blocks = config.eth_reorg_blocks,
        has_rpc = rpc.is_some(),
        "worker starting"
    );

    let redis = redis::Client::open(config.redis_url.as_str())
        .context("failed to create Redis client")?;

    let state = WorkerState {
        pool,
        config: Arc::new(config),
        rpc,
        redis,
    };
    let monitor = build_monitor(state)?;

    // Run until ctrl-c or SIGTERM
    monitor
        .run_with_signal(async {
            tokio::signal::ctrl_c()
                .await
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        })
        .await?;

    tracing::info!("worker shut down");
    Ok(())
}
