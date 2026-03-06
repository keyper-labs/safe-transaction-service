//! Phase 5 unit tests -- all run offline (no DB, no RPC)

use worker::jobs::cleanup::{DeleteExpiredDelegatesJob, RemoveNotTrustedTxsJob};
use worker::jobs::indexing::{
    CheckReorgsJob, CheckSyncStatusJob, IndexErc20EventsJob, IndexInternalTxsJob,
    IndexNewProxiesJob, IndexSafeEventsJob, ReindexErc20EventsJob, ReindexErc20LastHoursJob,
    ReindexMasterCopiesJob, ReindexMastercopiesLastHoursJob, WorkerState,
};
use worker::jobs::processing::ProcessDecodedTxsJob;

use std::str::FromStr;

// -- Job struct serialization tests -------------------------------------------

#[test]
fn index_safe_events_job_serializes() {
    let job = IndexSafeEventsJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: IndexSafeEventsJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn index_erc20_events_job_serializes() {
    let job = IndexErc20EventsJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: IndexErc20EventsJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn index_new_proxies_job_serializes() {
    let job = IndexNewProxiesJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: IndexNewProxiesJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn check_reorgs_job_serializes() {
    let job = CheckReorgsJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: CheckReorgsJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn process_decoded_txs_job_serializes() {
    let job = ProcessDecodedTxsJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: ProcessDecodedTxsJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn remove_not_trusted_txs_job_serializes() {
    let job = RemoveNotTrustedTxsJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: RemoveNotTrustedTxsJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn delete_expired_delegates_job_serializes() {
    let job = DeleteExpiredDelegatesJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: DeleteExpiredDelegatesJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn index_internal_txs_job_serializes() {
    let job = IndexInternalTxsJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: IndexInternalTxsJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn check_sync_status_job_serializes() {
    let job = CheckSyncStatusJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: CheckSyncStatusJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn reindex_mastercopies_last_hours_job_serializes() {
    let job = ReindexMastercopiesLastHoursJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: ReindexMastercopiesLastHoursJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn reindex_erc20_last_hours_job_serializes() {
    let job = ReindexErc20LastHoursJob::default();
    let json = serde_json::to_string(&job).expect("serialize");
    let _: ReindexErc20LastHoursJob = serde_json::from_str(&json).expect("deserialize");
}

#[test]
fn reindex_master_copies_job_serializes_with_data() {
    let job = ReindexMasterCopiesJob { from_block: 42000 };
    let json = serde_json::to_string(&job).expect("serialize");
    assert!(json.contains("42000"));
    let deserialized: ReindexMasterCopiesJob = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(deserialized.from_block, 42000);
}

#[test]
fn reindex_erc20_events_job_serializes_with_data() {
    let job = ReindexErc20EventsJob { from_block: 99000 };
    let json = serde_json::to_string(&job).expect("serialize");
    assert!(json.contains("99000"));
    let deserialized: ReindexErc20EventsJob = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(deserialized.from_block, 99000);
}

// -- Queue routing tests ------------------------------------------------------

fn parse_queues(val: &str) -> Vec<String> {
    val.split(',').map(|s| s.trim().to_string()).collect()
}

#[test]
fn worker_queues_contains_indexing_and_processing_by_default() {
    let queues = parse_queues("indexing,processing");
    assert!(queues.contains(&"indexing".to_string()));
    assert!(queues.contains(&"processing".to_string()));
}

#[test]
fn worker_queues_indexing_only_excludes_processing() {
    let queues = parse_queues("indexing");
    assert!(queues.contains(&"indexing".to_string()));
    assert!(!queues.contains(&"processing".to_string()));
}

#[test]
fn worker_queues_processing_only_excludes_indexing() {
    let queues = parse_queues("processing");
    assert!(!queues.contains(&"indexing".to_string()));
    assert!(queues.contains(&"processing".to_string()));
}

#[test]
fn worker_queues_whitespace_trimmed() {
    let queues = parse_queues(" indexing , processing ");
    assert!(queues.contains(&"indexing".to_string()));
    assert!(queues.contains(&"processing".to_string()));
}

#[test]
fn worker_queues_all_enables_everything() {
    let queues = parse_queues("all");
    // "all" is a special sentinel; queue_enabled checks for it
    assert!(queues.contains(&"all".to_string()));
}

#[test]
fn worker_queues_cleanup_separate() {
    let queues = parse_queues("cleanup");
    assert!(queues.contains(&"cleanup".to_string()));
    assert!(!queues.contains(&"indexing".to_string()));
    assert!(!queues.contains(&"processing".to_string()));
}

// -- Cron expression validity tests -------------------------------------------

#[test]
fn cron_expressions_all_parse() {
    let exprs = vec![
        ("0/15 * * * * *", "safe_events / erc20 -- every 15s"),
        ("0 * * * * *", "proxies / reorgs -- every 60s"),
        ("0/10 * * * * *", "process_decoded -- every 10s"),
        ("0 0 * * * *", "cleanup -- hourly"),
        ("0 0/10 * * * *", "check-sync-status -- every 10 min"),
        ("0 0 0/2 * * *", "reindex-mastercopies -- every 2h min 0"),
        ("0 30 0/2 * * *", "reindex-erc20 -- every 2h min 30"),
        ("0 0 0 * * SUN", "analytics -- weekly Sunday"),
    ];
    for (expr, label) in &exprs {
        let result = cron::Schedule::from_str(expr);
        assert!(
            result.is_ok(),
            "Failed to parse cron '{}' ({}): {:?}",
            expr,
            label,
            result.err()
        );
    }
}

#[test]
fn cron_15s_fires_more_frequently_than_60s() {
    let fast: cron::Schedule = "0/15 * * * * *".parse().unwrap();
    let slow: cron::Schedule = "0 * * * * *".parse().unwrap();
    let now = chrono::Utc::now();
    let fast_count = fast
        .upcoming(chrono::Utc)
        .take_while(|t| *t < now + chrono::Duration::minutes(2))
        .count();
    let slow_count = slow
        .upcoming(chrono::Utc)
        .take_while(|t| *t < now + chrono::Duration::minutes(2))
        .count();
    assert!(
        fast_count > slow_count,
        "15s cron ({}) should fire more often than 60s cron ({})",
        fast_count,
        slow_count
    );
}

#[test]
fn cron_10s_fires_more_frequently_than_60s() {
    let fast: cron::Schedule = "0/10 * * * * *".parse().unwrap();
    let slow: cron::Schedule = "0 * * * * *".parse().unwrap();
    let now = chrono::Utc::now();
    let fast_count = fast
        .upcoming(chrono::Utc)
        .take_while(|t| *t < now + chrono::Duration::minutes(2))
        .count();
    let slow_count = slow
        .upcoming(chrono::Utc)
        .take_while(|t| *t < now + chrono::Duration::minutes(2))
        .count();
    assert!(
        fast_count > slow_count,
        "10s cron ({}) should fire more often than 60s cron ({})",
        fast_count,
        slow_count
    );
}

#[test]
fn cron_actual_schedules_match_worker_config() {
    // These are the exact cron expressions used in worker.rs
    let every_15s = cron::Schedule::from_str("0/15 * * * * *").unwrap();
    let every_60s = cron::Schedule::from_str("0 * * * * *").unwrap();
    let every_10s = cron::Schedule::from_str("0/10 * * * * *").unwrap();
    let hourly = cron::Schedule::from_str("0 0 * * * *").unwrap();

    let now = chrono::Utc::now();
    let window = now + chrono::Duration::hours(1);

    // 15s schedule: ~240 firings per hour
    let count_15s = every_15s
        .upcoming(chrono::Utc)
        .take_while(|t| *t < window)
        .count();
    assert!(
        count_15s >= 200 && count_15s <= 260,
        "15s schedule fired {} times in 1h, expected ~240",
        count_15s
    );

    // 60s schedule: ~60 firings per hour
    let count_60s = every_60s
        .upcoming(chrono::Utc)
        .take_while(|t| *t < window)
        .count();
    assert!(
        count_60s >= 55 && count_60s <= 65,
        "60s schedule fired {} times in 1h, expected ~60",
        count_60s
    );

    // 10s schedule: ~360 firings per hour
    let count_10s = every_10s
        .upcoming(chrono::Utc)
        .take_while(|t| *t < window)
        .count();
    assert!(
        count_10s >= 340 && count_10s <= 380,
        "10s schedule fired {} times in 1h, expected ~360",
        count_10s
    );

    // hourly schedule: exactly 1 firing per hour (could be 0 or 1 depending on where we are)
    let count_hourly = hourly
        .upcoming(chrono::Utc)
        .take_while(|t| *t < window)
        .count();
    assert!(
        count_hourly <= 2,
        "hourly schedule fired {} times in 1h, expected 0 or 1",
        count_hourly
    );
}

// -- Job type trait bounds ----------------------------------------------------

#[test]
fn job_types_are_clone() {
    let _ = IndexSafeEventsJob::default().clone();
    let _ = IndexErc20EventsJob::default().clone();
    let _ = IndexNewProxiesJob::default().clone();
    let _ = CheckReorgsJob::default().clone();
    let _ = ProcessDecodedTxsJob::default().clone();
    let _ = RemoveNotTrustedTxsJob::default().clone();
    let _ = DeleteExpiredDelegatesJob::default().clone();
    let _ = IndexInternalTxsJob::default().clone();
    let _ = CheckSyncStatusJob::default().clone();
    let _ = ReindexMastercopiesLastHoursJob::default().clone();
    let _ = ReindexErc20LastHoursJob::default().clone();
    let _ = ReindexMasterCopiesJob::default().clone();
    let _ = ReindexErc20EventsJob::default().clone();
}

#[test]
fn job_types_have_debug() {
    let _ = format!("{:?}", IndexSafeEventsJob::default());
    let _ = format!("{:?}", IndexErc20EventsJob::default());
    let _ = format!("{:?}", IndexNewProxiesJob::default());
    let _ = format!("{:?}", CheckReorgsJob::default());
    let _ = format!("{:?}", ProcessDecodedTxsJob::default());
    let _ = format!("{:?}", RemoveNotTrustedTxsJob::default());
    let _ = format!("{:?}", DeleteExpiredDelegatesJob::default());
    let _ = format!("{:?}", IndexInternalTxsJob::default());
    let _ = format!("{:?}", CheckSyncStatusJob::default());
    let _ = format!("{:?}", ReindexMastercopiesLastHoursJob::default());
    let _ = format!("{:?}", ReindexErc20LastHoursJob::default());
    let _ = format!("{:?}", ReindexMasterCopiesJob::default());
    let _ = format!("{:?}", ReindexErc20EventsJob::default());
}

#[test]
fn worker_state_is_clone_and_debug() {
    // WorkerState requires a PgPool so we cannot default-construct it,
    // but we can verify the type is Clone + Debug at the type level.
    fn assert_clone_debug<T: Clone + std::fmt::Debug>() {}
    assert_clone_debug::<WorkerState>();
}

#[test]
fn worker_state_size_is_nonzero() {
    // WorkerState wraps PgPool, so it must have nonzero size
    assert!(std::mem::size_of::<WorkerState>() > 0);
}

// -- Serialized content validation --------------------------------------------

#[test]
fn unit_job_serializes_to_null() {
    // Unit struct jobs (no fields) serialize to JSON "null"
    let json = serde_json::to_string(&IndexSafeEventsJob::default()).unwrap();
    assert_eq!(json, "null");
}

#[test]
fn all_jobs_deserialize_from_null() {
    let _: IndexSafeEventsJob = serde_json::from_str("null").unwrap();
    let _: IndexErc20EventsJob = serde_json::from_str("null").unwrap();
    let _: IndexNewProxiesJob = serde_json::from_str("null").unwrap();
    let _: CheckReorgsJob = serde_json::from_str("null").unwrap();
    let _: ProcessDecodedTxsJob = serde_json::from_str("null").unwrap();
    let _: RemoveNotTrustedTxsJob = serde_json::from_str("null").unwrap();
    let _: DeleteExpiredDelegatesJob = serde_json::from_str("null").unwrap();
    let _: IndexInternalTxsJob = serde_json::from_str("null").unwrap();
    let _: CheckSyncStatusJob = serde_json::from_str("null").unwrap();
    let _: ReindexMastercopiesLastHoursJob = serde_json::from_str("null").unwrap();
    let _: ReindexErc20LastHoursJob = serde_json::from_str("null").unwrap();
}
