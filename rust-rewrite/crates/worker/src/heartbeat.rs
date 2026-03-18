//! Worker job heartbeat — writes job run metadata to Redis after each cycle.
//!
//! Each job calls `report_job_run()` after completing (success or error).
//! The API reads these via `GET /admin/worker` to show job health in the admin panel.
//!
//! Redis keys:
//!   `worker:job:{job_name}` → JSON hash with last_run, duration_ms, status, error, schedule

use chrono::Utc;
use redis::AsyncCommands;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRunReport {
    pub job_name: String,
    pub schedule: String,
    pub last_run: String,
    pub duration_ms: u64,
    pub status: String,    // "ok" | "error" | "skipped"
    pub error: Option<String>,
}

/// Report a job run to Redis. Fire-and-forget — errors are logged but not propagated.
pub async fn report_job_run(
    redis: &redis::Client,
    job_name: &str,
    schedule: &str,
    duration_ms: u64,
    status: &str,
    error: Option<&str>,
) {
    let report = JobRunReport {
        job_name: job_name.to_string(),
        schedule: schedule.to_string(),
        last_run: Utc::now().to_rfc3339(),
        duration_ms,
        status: status.to_string(),
        error: error.map(|e| e.to_string()),
    };

    let key = format!("worker:job:{job_name}");
    let value = match serde_json::to_string(&report) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(job_name, error = %e, "heartbeat: failed to serialize report");
            return;
        }
    };

    match redis.get_multiplexed_async_connection().await {
        Ok(mut conn) => {
            // TTL of 1 hour — if worker dies, stale data expires
            let _: Result<(), _> = conn.set_ex(&key, &value, 3600).await;
        }
        Err(e) => {
            tracing::debug!(job_name, error = %e, "heartbeat: redis connection failed (non-critical)");
        }
    }

    // Push to recent errors feed if this was an error
    if status == "error" {
        if let Some(err_msg) = error {
            push_error(redis, job_name, err_msg).await;
        }
    }
}

/// Push an error to the recent errors feed (Redis list, max 50 entries).
/// Called automatically by `report_job_run` when status is "error".
async fn push_error(redis: &redis::Client, job_name: &str, error: &str) {
    let entry = serde_json::json!({
        "jobName": job_name,
        "error": error,
        "timestamp": Utc::now().to_rfc3339(),
    });
    let value = match serde_json::to_string(&entry) {
        Ok(v) => v,
        Err(_) => return,
    };

    match redis.get_multiplexed_async_connection().await {
        Ok(mut conn) => {
            let _: Result<(), _> = redis::pipe()
                .cmd("LPUSH").arg("worker:errors").arg(&value)
                .cmd("LTRIM").arg("worker:errors").arg(0i64).arg(49i64)
                .query_async(&mut conn)
                .await;
        }
        Err(_) => {}
    }
}

/// Report a worker-level heartbeat (the worker process itself is alive).
pub async fn report_worker_heartbeat(redis: &redis::Client, shard_id: u64) {
    let key = format!("worker:heartbeat:{shard_id}");
    let value = Utc::now().to_rfc3339();

    match redis.get_multiplexed_async_connection().await {
        Ok(mut conn) => {
            let _: Result<(), _> = conn.set_ex(&key, &value, 120).await; // 2 min TTL
        }
        Err(_) => {}
    }
}

/// Helper to time a job and report. Returns the job's result.
pub async fn timed_report<F, T, E>(
    redis: &redis::Client,
    job_name: &str,
    schedule: &str,
    fut: F,
) -> Result<T, E>
where
    F: std::future::Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    let start = std::time::Instant::now();
    let result = fut.await;
    let duration_ms = start.elapsed().as_millis() as u64;

    match &result {
        Ok(_) => {
            report_job_run(redis, job_name, schedule, duration_ms, "ok", None).await;
        }
        Err(e) => {
            report_job_run(redis, job_name, schedule, duration_ms, "error", Some(&e.to_string())).await;
        }
    }

    result
}
