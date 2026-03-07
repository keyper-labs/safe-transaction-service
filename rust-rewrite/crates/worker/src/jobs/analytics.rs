use std::time::Duration;

use apalis::prelude::Data;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use common::lock::DistributedLock;

use super::indexing::WorkerState;

/// Redis key for cached analytics results.
const REDIS_KEY: &str = "analytics:txs_per_safe_app";

/// TTL for the cached result: 7 days in seconds.
const REDIS_TTL_SECS: u64 = 604_800;

/// SQL query that aggregates multisig transaction counts by Safe app origin URL.
pub const ANALYTICS_SQL: &str = "\
    SELECT origin->>'url' as app_url, COUNT(*) as tx_count \
    FROM history_multisigtransaction \
    WHERE origin IS NOT NULL AND origin->>'url' IS NOT NULL \
    GROUP BY origin->>'url' \
    ORDER BY tx_count DESC";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransactionsPerSafeAppJob;

#[derive(Debug, FromRow, Serialize)]
struct AppTxCount {
    app_url: String,
    tx_count: i64,
}

/// Weekly analytics job: aggregate multisig transactions per Safe app origin
/// and cache the result in Redis.
///
/// Mirrors Python's `get_transactions_per_safe_app_task`.
pub async fn transactions_per_safe_app(
    _job: TransactionsPerSafeAppJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    if !state.config.enable_analytics {
        tracing::debug!("transactions_per_safe_app: analytics disabled, skipping");
        return Ok(());
    }

    let lock = DistributedLock::new(
        state.redis.clone(),
        "transactions_per_safe_app",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock
        .run_exclusive(|| async {
            let rows: Vec<AppTxCount> = sqlx::query_as(ANALYTICS_SQL)
                .fetch_all(&state.pool)
                .await
                .map_err(|e| format!("transactions_per_safe_app query failed: {e}"))?;

            let json = serde_json::to_string(&rows)
                .map_err(|e| format!("transactions_per_safe_app serialize failed: {e}"))?;

            let mut conn = state
                .redis
                .get_multiplexed_async_connection()
                .await
                .map_err(|e| format!("transactions_per_safe_app redis connect failed: {e}"))?;

            conn.set_ex::<_, _, ()>(REDIS_KEY, &json, REDIS_TTL_SECS)
                .await
                .map_err(|e| format!("transactions_per_safe_app redis set failed: {e}"))?;

            tracing::info!(
                count = rows.len(),
                "transactions_per_safe_app: cached {} app entries in Redis",
                rows.len()
            );
            Ok(())
        })
        .await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!(
                "transactions_per_safe_app: skipped (lock held by another instance)"
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_type_is_default_constructible() {
        let _ = TransactionsPerSafeAppJob::default();
    }

    #[test]
    fn job_type_is_serializable() {
        let json = serde_json::to_string(&TransactionsPerSafeAppJob).unwrap();
        assert_eq!(json, "null");
        let _: TransactionsPerSafeAppJob = serde_json::from_str(&json).unwrap();
    }

    #[test]
    fn sql_query_is_valid_syntax() {
        // Verify the SQL contains the expected clauses
        assert!(ANALYTICS_SQL.contains("SELECT"));
        assert!(ANALYTICS_SQL.contains("origin->>'url'"));
        assert!(ANALYTICS_SQL.contains("history_multisigtransaction"));
        assert!(ANALYTICS_SQL.contains("GROUP BY"));
        assert!(ANALYTICS_SQL.contains("ORDER BY tx_count DESC"));
    }

    #[test]
    fn app_tx_count_serializes_to_expected_json() {
        let row = AppTxCount {
            app_url: "https://app.safe.global".to_string(),
            tx_count: 42,
        };
        let json = serde_json::to_value(&row).unwrap();
        assert_eq!(json["app_url"], "https://app.safe.global");
        assert_eq!(json["tx_count"], 42);
    }

    #[test]
    fn results_serialize_as_json_array() {
        let rows = vec![
            AppTxCount {
                app_url: "https://app1.example.com".to_string(),
                tx_count: 100,
            },
            AppTxCount {
                app_url: "https://app2.example.com".to_string(),
                tx_count: 50,
            },
        ];
        let json = serde_json::to_string(&rows).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.is_array());
        assert_eq!(parsed.as_array().unwrap().len(), 2);
        assert_eq!(parsed[0]["app_url"], "https://app1.example.com");
        assert_eq!(parsed[0]["tx_count"], 100);
        assert_eq!(parsed[1]["tx_count"], 50);
    }

    #[test]
    fn redis_key_and_ttl_are_correct() {
        assert_eq!(REDIS_KEY, "analytics:txs_per_safe_app");
        assert_eq!(REDIS_TTL_SECS, 604_800); // 7 * 24 * 3600
    }
}
