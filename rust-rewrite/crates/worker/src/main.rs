#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

use std::sync::Arc;

use anyhow::Context;
use apalis::prelude::Data;
use common::config::AppConfig;
use common::db::create_pool;
use common::events::EventPublisher;
use common::lock::{init_lock_registry, lock_registry};
use indexer::cache::{BlockTimestampCache, ProcessedLogCache, SafeAddressCache};
use indexer::provider::RpcClient;
use tracing::info;
use tracing_subscriber::EnvFilter;

use worker::jobs::indexing::{
    reindex_erc20_events, reindex_master_copies, ReindexErc20EventsJob, ReindexMasterCopiesJob,
    WorkerState,
};
use worker::worker::{build_monitor, spawn_indexing_tasks};

async fn shutdown_signal() -> Result<(), std::io::Error> {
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
        result = ctrl_c => { result?; },
        _ = terminate => {},
    }

    info!("received shutdown signal, shutting down gracefully...");
    Ok(())
}

/// Simple CLI argument parser for reindex subcommands.
enum CliCommand {
    /// Normal worker mode (no special arguments).
    Worker,
    /// `--reindex-master-copies --from-block <N>`
    ReindexMasterCopies { from_block: u64 },
    /// `--reindex-erc20 --from-block <N>`
    ReindexErc20 { from_block: u64 },
    /// `--reprocess-safes [--safe 0xABC...]`
    /// Resets SafeStatus and marks events for reprocessing.
    /// Equivalent to Django's `manage.py process_txs_again`.
    ReprocessSafes { addresses: Vec<String> },
}

fn parse_args() -> anyhow::Result<CliCommand> {
    let args: Vec<String> = std::env::args().collect();

    if args.contains(&"--reindex-master-copies".to_string()) {
        let from_block = parse_from_block(&args)?;
        return Ok(CliCommand::ReindexMasterCopies { from_block });
    }

    if args.contains(&"--reindex-erc20".to_string()) {
        let from_block = parse_from_block(&args)?;
        return Ok(CliCommand::ReindexErc20 { from_block });
    }

    if args.contains(&"--reprocess-safes".to_string()) {
        let addresses = parse_safe_addresses(&args);
        return Ok(CliCommand::ReprocessSafes { addresses });
    }

    Ok(CliCommand::Worker)
}

/// Parse `--safe 0xABC --safe 0xDEF` arguments. If none given, returns empty
/// (meaning: reprocess ALL Safes).
fn parse_safe_addresses(args: &[String]) -> Vec<String> {
    let mut addrs = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--safe" {
            if let Some(addr) = args.get(i + 1) {
                addrs.push(addr.clone());
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    addrs
}

fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 { return None; }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

fn parse_from_block(args: &[String]) -> anyhow::Result<u64> {
    let idx = args
        .iter()
        .position(|a| a == "--from-block")
        .ok_or_else(|| anyhow::anyhow!("--from-block <N> is required"))?;
    let val = args
        .get(idx + 1)
        .ok_or_else(|| anyhow::anyhow!("--from-block requires a value"))?;
    val.parse::<u64>()
        .map_err(|e| anyhow::anyhow!("invalid --from-block value: {e}"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Logging
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let command = parse_args()?;

    // Config + DB pool
    let mut config = AppConfig::from_env().context("failed to load config")?;

    // In K8s StatefulSet, parse shard ID from pod name (e.g., "worker-2" → shard_id=2).
    // POD_NAME is injected via the downward API. WORKER_SHARD_ID env takes precedence.
    if std::env::var("WORKER_SHARD_ID").is_err() {
        if let Ok(pod_name) = std::env::var("POD_NAME") {
            if let Some(ordinal) = pod_name.rsplit('-').next().and_then(|s| s.parse::<u64>().ok()) {
                tracing::info!(pod_name, ordinal, "parsed shard ID from pod name");
                config.worker_shard_id = ordinal;
            }
        }
    }

    let pool = create_pool(&config).await.context("failed to create db pool")?;

    // RPC client (optional — only needed when ETHEREUM_NODE_URL is set).
    // Supports comma-separated URLs for multi-endpoint round-robin.
    let rpc = config.ethereum_node_url.as_ref().map(|url_str| {
        let urls: Vec<String> = url_str
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        if urls.len() > 1 {
            tracing::info!(endpoints = urls.len(), "RPC client configured (multi-endpoint round-robin)");
            for (i, u) in urls.iter().enumerate() {
                tracing::info!(endpoint = i, url = %u, "  endpoint");
            }
            Arc::new(RpcClient::new_multi(urls))
        } else {
            tracing::info!(url = %urls[0], "RPC client configured");
            Arc::new(RpcClient::new(urls[0].clone()))
        }
    });

    let redis = redis::Client::open(config.redis_url.as_str())
        .context("failed to create Redis client")?;

    // Initialize the global lock registry so DistributedLock can register
    // held keys for graceful shutdown cleanup.
    init_lock_registry(redis.clone());

    // AMQP event publisher — matches the API server's initialization.
    let event_publisher = if config.disable_service_events {
        tracing::info!("Event publishing disabled (DISABLE_SERVICE_EVENTS=true)");
        Arc::new(EventPublisher::disabled())
    } else {
        Arc::new(
            EventPublisher::new(
                config.events_queue_url.as_deref(),
                config.events_queue_exchange_name.clone(),
            )
            .await
            .context("failed to create event publisher")?,
        )
    };

    let state = WorkerState {
        pool,
        config: Arc::new(config),
        rpc,
        redis,
        event_publisher,
        safe_address_cache: SafeAddressCache::new(),
        block_timestamp_cache: BlockTimestampCache::default(),
        processed_log_cache: ProcessedLogCache::default(),
    };

    match command {
        CliCommand::Worker => {
            tracing::info!(
                l2_mode = state.config.eth_l2_network,
                reorg_blocks = state.config.eth_reorg_blocks,
                has_rpc = state.rpc.is_some(),
                shard_id = state.config.worker_shard_id,
                total_shards = state.config.total_shards,
                shard_initial_batch = state.config.shard_initial_batch,
                "worker starting"
            );

            // Spawn core indexers as independent tokio tasks (true parallelism).
            let indexer_handles = spawn_indexing_tasks(&state);

            // Build apalis monitor for non-indexing periodic jobs.
            let monitor = build_monitor(state)?;

            // Run monitor until ctrl-c or SIGTERM. Indexer tasks run alongside.
            monitor
                .run_with_signal(shutdown_signal())
                .await?;

            // Cancel indexer tasks on shutdown.
            for h in indexer_handles {
                h.abort();
            }

            // Release all held locks so other workers can proceed immediately
            // instead of waiting for the heartbeat TTL to expire.
            if let Some(reg) = lock_registry() {
                reg.release_all().await;
            }

            tracing::info!("worker shut down");
        }
        CliCommand::ReindexMasterCopies { from_block } => {
            tracing::info!(from_block, "running reindex-master-copies");
            let job = ReindexMasterCopiesJob { from_block };
            reindex_master_copies(job, Data::new(state))
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
        }
        CliCommand::ReindexErc20 { from_block } => {
            tracing::info!(from_block, "running reindex-erc20");
            let job = ReindexErc20EventsJob { from_block };
            reindex_erc20_events(job, Data::new(state))
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
        }
        CliCommand::ReprocessSafes { addresses } => {
            // Equivalent to Django's `manage.py process_txs_again`.
            // Resets SafeStatus/SafeLastStatus and marks all InternalTxDecoded
            // as unprocessed so the TxProcessor rebuilds the state chain.
            if addresses.is_empty() {
                tracing::info!("reprocess-safes: resetting ALL Safes");
                let deleted_status = sqlx::query("DELETE FROM history_safestatus")
                    .execute(&state.pool).await.context("delete safestatus")?;
                let deleted_last = sqlx::query("DELETE FROM history_safelaststatus")
                    .execute(&state.pool).await.context("delete safelaststatus")?;
                let updated = sqlx::query("UPDATE history_internaltxdecoded SET processed = FALSE WHERE processed = TRUE")
                    .execute(&state.pool).await.context("reset processed flags")?;
                tracing::info!(
                    safestatus_deleted = deleted_status.rows_affected(),
                    safelaststatus_deleted = deleted_last.rows_affected(),
                    decoded_reset = updated.rows_affected(),
                    "reprocess-safes: ALL Safes reset. TxProcessor will rebuild on next cycle."
                );
            } else {
                tracing::info!(count = addresses.len(), "reprocess-safes: resetting specific Safes");
                for addr_str in &addresses {
                    let addr_hex = addr_str.strip_prefix("0x").unwrap_or(addr_str);
                    let addr_bytes = match hex_decode(addr_hex) {
                        Some(b) if b.len() == 20 => b,
                        _ => {
                            tracing::error!(address = %addr_str, "invalid address, skipping");
                            continue;
                        }
                    };

                    let d1 = sqlx::query("DELETE FROM history_safestatus WHERE address = $1")
                        .bind(&addr_bytes).execute(&state.pool).await.context("delete safestatus")?;
                    let d2 = sqlx::query("DELETE FROM history_safelaststatus WHERE address = $1")
                        .bind(&addr_bytes).execute(&state.pool).await.context("delete safelaststatus")?;
                    let u = sqlx::query("UPDATE history_internaltxdecoded SET processed = FALSE WHERE safe_address = $1")
                        .bind(&addr_bytes).execute(&state.pool).await.context("reset processed")?;

                    tracing::info!(
                        address = %addr_str,
                        safestatus_deleted = d1.rows_affected(),
                        safelaststatus_deleted = d2.rows_affected(),
                        decoded_reset = u.rows_affected(),
                        "reprocess-safes: Safe reset"
                    );
                }
                tracing::info!("reprocess-safes: done. TxProcessor will rebuild on next cycle.");
            }
        }
    }

    Ok(())
}
