use std::time::Duration;

use serde::{Deserialize, Serialize};
use apalis::prelude::Data;

use common::lock::DistributedLock;
use indexer::tx_processor::TxProcessorService;

use super::indexing::WorkerState;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProcessDecodedTxsJob;

pub async fn process_decoded_txs(
    _job: ProcessDecodedTxsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "process_decoded_txs",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        let processor = TxProcessorService {
            pool: state.pool.clone(),
            event_publisher: Some(state.event_publisher.clone()),
            chain_id: state.config.chain_id.clone(),
        };
        let batch_limit = state.config.eth_internal_tx_decoded_process_batch;

        // Fetch distinct Safe addresses that have unprocessed decoded transactions.
        let pending_safes: Vec<Vec<u8>> = sqlx::query_scalar(
            &format!("SELECT DISTINCT safe_address FROM history_internaltxdecoded WHERE processed = FALSE LIMIT {batch_limit}"),
        )
        .fetch_all(&state.pool)
        .await
        .map_err(|e| format!("failed to fetch pending safes: {e}"))?;

        if pending_safes.is_empty() {
            tracing::debug!("process_decoded_txs: no pending decoded transactions");
            return Ok(());
        }

        let mut total_processed = 0usize;
        for safe_address in &pending_safes {
            match processor.process_for_safe(safe_address).await {
                Ok(n) => total_processed += n,
                Err(e) => {
                    tracing::warn!(
                        safe = hex::encode(safe_address),
                        error = %e,
                        "process_decoded_txs: error processing safe"
                    );
                }
            }
        }

        tracing::info!(
            safes = pending_safes.len(),
            processed = total_processed,
            "process_decoded_txs: completed"
        );
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("process_decoded_txs: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

/// Hex-encode a byte slice (used for logging).
mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
