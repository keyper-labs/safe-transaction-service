use std::time::Duration;

use apalis::prelude::Data;
use serde::{Deserialize, Serialize};

use common::lock::DistributedLock;

use super::indexing::WorkerState;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemoveNotTrustedTxsJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeleteExpiredDelegatesJob;

/// Delete untrusted multisig transactions that have no confirmations
/// and belong to a known Safe contract.
///
/// Mirrors Python's `remove_not_trusted_multisig_txs_task`.
pub async fn remove_not_trusted_txs(
    _job: RemoveNotTrustedTxsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "remove_not_trusted_txs",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        let result = sqlx::query(
            "DELETE FROM history_multisigtransaction
             WHERE trusted = false
               AND safe IN (SELECT address FROM history_safecontract)
               AND safe_tx_hash NOT IN (
                   SELECT multisig_transaction_id
                   FROM history_multisigconfirmation
                   WHERE multisig_transaction_id IS NOT NULL
               )",
        )
        .execute(&state.pool)
        .await
        .map_err(|e| format!("remove_not_trusted_txs failed: {e}"))?;

        let deleted = result.rows_affected();
        tracing::info!(deleted, "remove_not_trusted_txs: completed");
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("remove_not_trusted_txs: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

/// Delete delegates whose expiry_date has passed.
///
/// Mirrors Python's `delete_expired_delegates_task`.
pub async fn delete_expired_delegates(
    _job: DeleteExpiredDelegatesJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "delete_expired_delegates",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        let result = sqlx::query(
            "DELETE FROM history_safecontractdelegate
             WHERE expiry_date IS NOT NULL AND expiry_date < NOW()",
        )
        .execute(&state.pool)
        .await
        .map_err(|e| format!("delete_expired_delegates failed: {e}"))?;

        let deleted = result.rows_affected();
        tracing::info!(deleted, "delete_expired_delegates: completed");
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("delete_expired_delegates: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_types_are_default_constructible() {
        let _ = RemoveNotTrustedTxsJob::default();
        let _ = DeleteExpiredDelegatesJob::default();
    }

    #[test]
    fn job_types_are_serializable() {
        let json = serde_json::to_string(&RemoveNotTrustedTxsJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&DeleteExpiredDelegatesJob).unwrap();
        assert_eq!(json, "null");
    }
}
