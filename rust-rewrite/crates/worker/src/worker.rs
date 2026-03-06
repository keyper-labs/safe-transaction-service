use std::str::FromStr;

use apalis::prelude::*;
use apalis_cron::CronStream;
use cron::Schedule;

use crate::jobs::cleanup::{
    delete_expired_delegates, remove_not_trusted_txs, DeleteExpiredDelegatesJob,
    RemoveNotTrustedTxsJob,
};
use crate::jobs::indexing::{
    check_reorgs, index_erc20_events, index_new_proxies, index_safe_events, CheckReorgsJob,
    IndexErc20EventsJob, IndexNewProxiesJob, IndexSafeEventsJob, WorkerState,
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
    if queue_enabled(&queues, "indexing") {
        // Every 15 seconds
        let every_15s = Schedule::from_str("0/15 * * * * *")?;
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

        let worker = WorkerBuilder::new("check-reorgs")
            .data(state.clone())
            .backend(CronStream::<CheckReorgsJob, _>::new(every_60s))
            .build_fn(check_reorgs);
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

    Ok(monitor)
}
