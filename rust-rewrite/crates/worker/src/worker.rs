use std::str::FromStr;

use apalis::prelude::*;
use apalis_cron::CronStream;
use cron::Schedule;

use crate::jobs::analytics::{transactions_per_safe_app, TransactionsPerSafeAppJob};
use crate::jobs::cleanup::{
    delete_expired_delegates, remove_not_trusted_txs, DeleteExpiredDelegatesJob,
    RemoveNotTrustedTxsJob,
};
use crate::jobs::tokens::{
    fix_pool_tokens, retry_get_metadata, update_token_info_from_list, FixPoolTokensJob,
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

/// Build a [`Monitor`] that runs cron-triggered workers for the enabled queues.
pub fn build_monitor(state: WorkerState) -> anyhow::Result<Monitor> {
    let queues = enabled_queues();
    let mut monitor = Monitor::new();

    // ── Indexing queue ──────────────────────────────────────────────────
    tracing::info!(queues = ?queues, "build_monitor: enabled queues");
    if queue_enabled(&queues, "indexing") {
        // Every 5 seconds
        let every_15s = Schedule::from_str("0/5 * * * * *")?;
        // Every 60 seconds
        let every_60s = Schedule::from_str("0 * * * * *")?;

        let worker = WorkerBuilder::new("index-safe-events")
            .data(state.clone())
            .backend(CronStream::<IndexSafeEventsJob, _>::new(every_15s.clone()))
            .build_fn(index_safe_events);
        monitor = monitor.register(worker);

        let worker = WorkerBuilder::new("index-erc20-events")
            .data(state.clone())
            .backend(CronStream::<IndexErc20EventsJob, _>::new(every_15s.clone()))
            .build_fn(index_erc20_events);
        monitor = monitor.register(worker);

        let worker = WorkerBuilder::new("index-new-proxies")
            .data(state.clone())
            .backend(CronStream::<IndexNewProxiesJob, _>::new(every_15s.clone()))
            .build_fn(index_new_proxies);
        monitor = monitor.register(worker);
        tracing::info!("build_monitor: registered index-new-proxies worker");

        let worker = WorkerBuilder::new("check-reorgs")
            .data(state.clone())
            .backend(CronStream::<CheckReorgsJob, _>::new(every_60s.clone()))
            .build_fn(check_reorgs);
        monitor = monitor.register(worker);

        let worker = WorkerBuilder::new("index-internal-txs")
            .data(state.clone())
            .backend(CronStream::<IndexInternalTxsJob, _>::new(every_15s))
            .build_fn(index_internal_txs);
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
        // Once per hour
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
        // Daily at 00:00
        let daily_midnight = Schedule::from_str("0 0 0 * * *")?;
        // Hourly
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
            .backend(CronStream::<RetryGetMetadataJob, _>::new(hourly_tokens))
            .build_fn(retry_get_metadata);
        monitor = monitor.register(worker);
    }

    // ── Analytics queue ────────────────────────────────────────────────
    if state.config.enable_analytics && queue_enabled(&queues, "analytics") {
        // Weekly: Sunday 00:00
        let weekly_sunday = Schedule::from_str("0 0 0 * * SUN")?;

        let worker = WorkerBuilder::new("transactions-per-safe-app")
            .data(state.clone())
            .backend(CronStream::<TransactionsPerSafeAppJob, _>::new(weekly_sunday))
            .build_fn(transactions_per_safe_app);
        monitor = monitor.register(worker);
    }

    Ok(monitor)
}
