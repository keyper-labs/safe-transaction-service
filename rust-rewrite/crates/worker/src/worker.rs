use std::str::FromStr;
use std::time::Duration;

use apalis::prelude::*;
use apalis_cron::CronStream;
use cron::Schedule;
use tokio::task::JoinHandle;

use crate::jobs::analytics::{transactions_per_safe_app, TransactionsPerSafeAppJob};
use crate::jobs::cleanup::{
    delete_expired_delegates, remove_not_trusted_txs, DeleteExpiredDelegatesJob,
    RemoveNotTrustedTxsJob,
};
use crate::jobs::tokens::{
    discover_tokens_from_transfers, fix_pool_tokens, retry_get_metadata,
    update_token_info_from_list, DiscoverTokensFromTransfersJob, FixPoolTokensJob,
    RetryGetMetadataJob, UpdateTokenInfoFromListJob,
};
use crate::jobs::indexing::{
    check_reorgs, check_sync_status, index_erc20_events, index_internal_txs, index_new_proxies,
    index_safe_events, reindex_erc20_last_hours, reindex_mastercopies_last_hours,
    CheckReorgsJob, CheckSyncStatusJob, IndexErc20EventsJob, IndexInternalTxsJob,
    IndexNewProxiesJob, IndexSafeEventsJob, ReindexErc20LastHoursJob,
    ReindexMastercopiesLastHoursJob, WorkerState,
};
use crate::jobs::processing::{process_decoded_txs, ProcessDecodedTxsJob};

/// Which queue groups this worker instance should serve.
/// Controlled by `WORKER_QUEUES` env var (comma-separated).
/// Possible values: "indexing", "processing", "cleanup", "all" (default).
fn enabled_queues() -> Vec<String> {
    std::env::var("WORKER_QUEUES")
        .unwrap_or_else(|_| "all".to_string())
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .collect()
}

fn queue_enabled(queues: &[String], name: &str) -> bool {
    queues.iter().any(|q| q == "all" || q == name)
}

/// Spawn the 4 core indexers as independent tokio tasks.
///
/// Each indexer runs in its own loop with a 5-second interval between cycles.
/// This guarantees true parallel execution — unlike apalis cron workers which
/// can starve slower indexers when fast ones monopolize the scheduler.
///
/// Returns the join handles so the caller can await them alongside the monitor.
pub fn spawn_indexing_tasks(state: &WorkerState) -> Vec<JoinHandle<()>> {
    let queues = enabled_queues();
    if !queue_enabled(&queues, "indexing") {
        return vec![];
    }

    let interval = Duration::from_secs(5);
    let mut handles = Vec::new();

    let has_tracing = state.config.ethereum_tracing_node_url.is_some();
    let is_l2 = state.config.eth_l2_network;

    // ── Safe Events (L2 mode only) ──────────────────────────────────────
    if is_l2 {
        let s = state.clone();
        handles.push(tokio::spawn(async move {
            tracing::info!("indexer-loop: safe_events started");
            loop {
                let start = std::time::Instant::now();
                let job = IndexSafeEventsJob;
                let result = index_safe_events(job, Data::new(s.clone())).await;
                let ms = start.elapsed().as_millis() as u64;
                match &result {
                    Ok(_) => crate::heartbeat::report_job_run(&s.redis, "index_safe_events", "5s loop", ms, "ok", None).await,
                    Err(e) => {
                        tracing::error!(error = %e, "indexer-loop: safe_events failed");
                        crate::heartbeat::report_job_run(&s.redis, "index_safe_events", "5s loop", ms, "error", Some(&e.to_string())).await;
                    }
                }
                tokio::time::sleep(interval).await;
            }
        }));
    }

    // ── ERC20 Events (stagger 2s to avoid RPC stampede) ─────────────────
    {
        let s = state.clone();
        handles.push(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            tracing::info!("indexer-loop: erc20_events started");
            loop {
                let start = std::time::Instant::now();
                let job = IndexErc20EventsJob;
                let result = index_erc20_events(job, Data::new(s.clone())).await;
                let ms = start.elapsed().as_millis() as u64;
                match &result {
                    Ok(_) => crate::heartbeat::report_job_run(&s.redis, "index_erc20_events", "5s loop", ms, "ok", None).await,
                    Err(e) => {
                        tracing::error!(error = %e, "indexer-loop: erc20_events failed");
                        crate::heartbeat::report_job_run(&s.redis, "index_erc20_events", "5s loop", ms, "error", Some(&e.to_string())).await;
                    }
                }
                tokio::time::sleep(interval).await;
            }
        }));
    }

    // ── Proxy Factory (stagger 4s) ──────────────────────────────────────
    {
        let s = state.clone();
        handles.push(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            tracing::info!("indexer-loop: proxy_factory started");
            loop {
                let start = std::time::Instant::now();
                let job = IndexNewProxiesJob;
                let result = index_new_proxies(job, Data::new(s.clone())).await;
                let ms = start.elapsed().as_millis() as u64;
                match &result {
                    Ok(_) => crate::heartbeat::report_job_run(&s.redis, "index_new_proxies", "5s loop", ms, "ok", None).await,
                    Err(e) => {
                        tracing::error!(error = %e, "indexer-loop: proxy_factory failed");
                        crate::heartbeat::report_job_run(&s.redis, "index_new_proxies", "5s loop", ms, "error", Some(&e.to_string())).await;
                    }
                }
                tokio::time::sleep(interval).await;
            }
        }));
    }

    // ── Internal Txs (L1 tracing mode only) ─────────────────────────────
    if has_tracing {
        let s = state.clone();
        handles.push(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(6)).await;
            tracing::info!("indexer-loop: internal_txs started");
            loop {
                let start = std::time::Instant::now();
                let job = IndexInternalTxsJob;
                let result = index_internal_txs(job, Data::new(s.clone())).await;
                let ms = start.elapsed().as_millis() as u64;
                match &result {
                    Ok(_) => crate::heartbeat::report_job_run(&s.redis, "index_internal_txs", "5s loop", ms, "ok", None).await,
                    Err(e) => {
                        tracing::error!(error = %e, "indexer-loop: internal_txs failed");
                        crate::heartbeat::report_job_run(&s.redis, "index_internal_txs", "5s loop", ms, "error", Some(&e.to_string())).await;
                    }
                }
                tokio::time::sleep(interval).await;
            }
        }));
    }

    // ── Worker heartbeat (reports every 30s that worker process is alive) ──
    {
        let s = state.clone();
        handles.push(tokio::spawn(async move {
            loop {
                crate::heartbeat::report_worker_heartbeat(&s.redis, s.config.worker_shard_id).await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        }));
    }

    tracing::info!(count = handles.len(), "indexer-loop: spawned indexing tasks");
    handles
}

/// Build a [`Monitor`] for non-indexing periodic jobs.
///
/// The 4 core indexers (safe_events, erc20, proxy_factory, internal_txs) are
/// now spawned as dedicated tokio tasks via [`spawn_indexing_tasks`] for
/// guaranteed parallel execution. This monitor handles everything else:
/// reorg checks, sync status, reindexing, processing, cleanup, tokens, analytics.
pub fn build_monitor(state: WorkerState) -> anyhow::Result<Monitor> {
    let queues = enabled_queues();
    let mut monitor = Monitor::new();

    // ── Indexing support jobs (not the core indexers) ────────────────────
    tracing::info!(queues = ?queues, "build_monitor: enabled queues");
    if queue_enabled(&queues, "indexing") {
        let every_60s = Schedule::from_str("0 * * * * *")?;

        let worker = WorkerBuilder::new("check-reorgs")
            .data(state.clone())
            .backend(CronStream::<CheckReorgsJob, _>::new(every_60s.clone()))
            .build_fn(check_reorgs);
        monitor = monitor.register(worker);

        // Every 10 minutes
        let every_10m = Schedule::from_str("0 0/10 * * * *")?;
        let worker = WorkerBuilder::new("check-sync-status")
            .data(state.clone())
            .backend(CronStream::<CheckSyncStatusJob, _>::new(every_10m))
            .build_fn(check_sync_status);
        monitor = monitor.register(worker);

        // Every 2 hours at minute 0
        let every_2h_min0 = Schedule::from_str("0 0 0/2 * * *")?;
        let worker = WorkerBuilder::new("reindex-mastercopies-last-hours")
            .data(state.clone())
            .backend(CronStream::<ReindexMastercopiesLastHoursJob, _>::new(every_2h_min0))
            .build_fn(reindex_mastercopies_last_hours);
        monitor = monitor.register(worker);

        // Every 2 hours at minute 30
        let every_2h_min30 = Schedule::from_str("0 30 0/2 * * *")?;
        let worker = WorkerBuilder::new("reindex-erc20-last-hours")
            .data(state.clone())
            .backend(CronStream::<ReindexErc20LastHoursJob, _>::new(every_2h_min30))
            .build_fn(reindex_erc20_last_hours);
        monitor = monitor.register(worker);
    }

    // ── Processing queue ────────────────────────────────────────────────
    if queue_enabled(&queues, "processing") {
        let every_10s = Schedule::from_str("0/10 * * * * *")?;

        let worker = WorkerBuilder::new("process-decoded-txs")
            .data(state.clone())
            .backend(CronStream::<ProcessDecodedTxsJob, _>::new(every_10s))
            .build_fn(process_decoded_txs);
        monitor = monitor.register(worker);
    }

    // ── Cleanup queue ───────────────────────────────────────────────────
    if queue_enabled(&queues, "cleanup") {
        let hourly = Schedule::from_str("0 0 * * * *")?;

        let worker = WorkerBuilder::new("remove-not-trusted-txs")
            .data(state.clone())
            .backend(CronStream::<RemoveNotTrustedTxsJob, _>::new(hourly.clone()))
            .build_fn(remove_not_trusted_txs);
        monitor = monitor.register(worker);

        let worker = WorkerBuilder::new("delete-expired-delegates")
            .data(state.clone())
            .backend(CronStream::<DeleteExpiredDelegatesJob, _>::new(hourly))
            .build_fn(delete_expired_delegates);
        monitor = monitor.register(worker);
    }

    // ── Tokens queue ─────────────────────────────────────────────────
    if queue_enabled(&queues, "tokens") {
        let daily_midnight = Schedule::from_str("0 0 0 * * *")?;
        let hourly_tokens = Schedule::from_str("0 0 * * * *")?;

        let worker = WorkerBuilder::new("update-token-info-from-list")
            .data(state.clone())
            .backend(CronStream::<UpdateTokenInfoFromListJob, _>::new(daily_midnight))
            .build_fn(update_token_info_from_list);
        monitor = monitor.register(worker);

        let worker = WorkerBuilder::new("fix-pool-tokens")
            .data(state.clone())
            .backend(CronStream::<FixPoolTokensJob, _>::new(hourly_tokens.clone()))
            .build_fn(fix_pool_tokens);
        monitor = monitor.register(worker);

        let worker = WorkerBuilder::new("retry-get-metadata")
            .data(state.clone())
            .backend(CronStream::<RetryGetMetadataJob, _>::new(hourly_tokens.clone()))
            .build_fn(retry_get_metadata);
        monitor = monitor.register(worker);

        // Discover tokens from ERC20 transfers not yet in tokens_token.
        // Runs every 10 minutes to catch up quickly, then becomes a no-op.
        let every_10_min = Schedule::from_str("0 */10 * * * *")?;
        let worker = WorkerBuilder::new("discover-tokens-from-transfers")
            .data(state.clone())
            .backend(CronStream::<DiscoverTokensFromTransfersJob, _>::new(every_10_min))
            .build_fn(discover_tokens_from_transfers);
        monitor = monitor.register(worker);
    }

    // ── Analytics queue ────────────────────────────────────────────────
    if state.config.enable_analytics && queue_enabled(&queues, "analytics") {
        let weekly_sunday = Schedule::from_str("0 0 0 * * SUN")?;

        let worker = WorkerBuilder::new("transactions-per-safe-app")
            .data(state.clone())
            .backend(CronStream::<TransactionsPerSafeAppJob, _>::new(weekly_sunday))
            .build_fn(transactions_per_safe_app);
        monitor = monitor.register(worker);
    }

    Ok(monitor)
}
