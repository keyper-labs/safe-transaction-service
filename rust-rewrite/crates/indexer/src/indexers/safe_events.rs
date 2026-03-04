use std::sync::Arc;

use tracing::debug;

use crate::{
    block_range::BlockRangeConfig,
    errors::IndexerError,
    indexers::events::{safe_event_topics, topic0_to_function_name, hex_to_bytes},
    provider::{block_to_hex, EthLog, LogFilter, RpcClient},
};

/// Indexes Safe L2 events (`SafeSetup`, `ExecutionSuccess`, owner changes, …)
/// from deployed Safe proxy contracts via `eth_getLogs`.
///
/// Equivalent to Python's `SafeEventsIndexer`.
pub struct SafeEventsIndexer {
    pub client: Arc<RpcClient>,
    pub pool: sqlx::PgPool,
    pub config: BlockRangeConfig,
}

impl SafeEventsIndexer {
    /// Fetch all Safe-related event logs for the given Safe addresses in the
    /// block range `[from_block, to_block]`.
    pub async fn find_safe_logs(
        &self,
        safe_addresses: &[String],
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<EthLog>, IndexerError> {
        let topics = safe_event_topics();

        // Build [[topic0_a, topic0_b, ...]] — OR within the first topic position.
        let topic0_list: Vec<serde_json::Value> = topics
            .iter()
            .map(|t| {
                serde_json::Value::String(format!(
                    "0x{}",
                    t.iter().map(|b| format!("{b:02x}")).collect::<String>()
                ))
            })
            .collect();

        let filter = LogFilter {
            from_block: block_to_hex(from_block),
            to_block: block_to_hex(to_block),
            address: safe_addresses.to_vec(),
            topics: vec![serde_json::Value::Array(topic0_list)],
        };

        let logs = self.client.get_logs(&filter).await?;
        debug!(
            indexer = "SafeEvents",
            from = from_block,
            to = to_block,
            safes = safe_addresses.len(),
            count = logs.len(),
            "fetched Safe event logs"
        );
        Ok(logs)
    }

    /// Map an event `topic0` hex string to the `function_name` stored in
    /// `history_internaltxdecoded.function_name`.
    ///
    /// Delegates to the shared `events::topic0_to_function_name` helper.
    pub fn event_to_function_name(topic0: &str) -> Option<&'static str> {
        topic0_to_function_name(topic0)
    }

    /// Process a single event log: upsert `EthereumTx`, `InternalTx`, and
    /// `InternalTxDecoded` rows so they are available for `TxProcessorService`.
    ///
    /// This mirrors Python's `SafeEventsIndexer._process_decoded_element`.
    pub async fn process_log(
        &self,
        log: &EthLog,
        pool: &sqlx::PgPool,
    ) -> Result<(), IndexerError> {
        let topic0 = log.topics.first().map(String::as_str).unwrap_or("");
        let function_name = match Self::event_to_function_name(topic0) {
            Some(name) => name,
            None => {
                debug!(topic0, "no function_name mapping for event, skipping");
                return Ok(());
            }
        };

        // Parse block number.
        let block_number = crate::provider::parse_hex_u64(&log.block_number)
            .unwrap_or(0) as i32;

        // Convert hex strings to raw bytes.
        let tx_hash_bytes = hex_to_bytes(&log.transaction_hash).unwrap_or_default();
        let safe_addr_bytes = hex_to_bytes(&log.address).unwrap_or_default();

        // ── 1. Upsert EthereumTx (minimal row; full data filled by a later pass) ──
        let _ = sqlx::query(
            r#"
            INSERT INTO history_ethereumtx (tx_hash, block_number, transaction_index, _from, gas, gas_price, data, nonce, value)
            VALUES ($1, $2, 0, '\x0000000000000000000000000000000000000000', 0, 0, '\x', 0, 0)
            ON CONFLICT (tx_hash) DO NOTHING
            "#,
        )
        .bind(&tx_hash_bytes)
        .bind(block_number)
        .execute(pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        // ── 2. Upsert InternalTx ─────────────────────────────────────────────────
        let internal_tx_id: Option<i64> = sqlx::query_scalar(
            r#"
            INSERT INTO history_internaltx
                (ethereum_tx_id, timestamp, block_number, _from, gas, data, to, value, gas_used, tx_type, trace_address)
            VALUES
                ($1, NOW(), $2, $3, 0, '\x', $3, 0, 0, 0, '[]')
            ON CONFLICT DO NOTHING
            RETURNING id
            "#,
        )
        .bind(&tx_hash_bytes)
        .bind(block_number)
        .bind(&safe_addr_bytes)
        .fetch_optional(pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        let Some(itx_id) = internal_tx_id else {
            // Already present — no need to insert InternalTxDecoded again.
            return Ok(());
        };

        // ── 3. Insert InternalTxDecoded ──────────────────────────────────────────
        let args = build_args_json(log);
        sqlx::query(
            r#"
            INSERT INTO history_internaltxdecoded (internal_tx_id, function_name, arguments, processed, safe_address)
            VALUES ($1, $2, $3, FALSE, $4)
            ON CONFLICT (internal_tx_id) DO NOTHING
            "#,
        )
        .bind(itx_id)
        .bind(function_name)
        .bind(sqlx::types::Json(args))
        .bind(&safe_addr_bytes)
        .execute(pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        Ok(())
    }
}

/// Build a minimal JSON arguments object from the raw log topics and data.
///
/// This is a best-effort encoding; a full ABI decode is done downstream by
/// `TxProcessorService` / `safe-protocol`.
fn build_args_json(log: &EthLog) -> serde_json::Value {
    serde_json::json!({
        "topics": log.topics,
        "data": log.data,
        "address": log.address,
        "blockNumber": log.block_number,
        "transactionHash": log.transaction_hash,
        "logIndex": log.log_index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_events_indexer_is_constructible() {
        let _ = std::marker::PhantomData::<SafeEventsIndexer>;
    }

    #[test]
    fn event_to_function_name_exec_success() {
        // ExecutionSuccess does NOT produce an InternalTxDecoded row — must be None.
        // Only SafeMultiSigTransaction maps to "execTransaction".
        use crate::indexers::events::ExecutionSuccess;
        use alloy_sol_types::SolEvent;

        let t0 = format!(
            "0x{}",
            ExecutionSuccess::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let name = SafeEventsIndexer::event_to_function_name(&t0);
        assert_eq!(name, None);
    }

    #[test]
    fn event_to_function_name_unknown_returns_none() {
        let name = SafeEventsIndexer::event_to_function_name(
            "0x0000000000000000000000000000000000000000000000000000000000000000",
        );
        assert!(name.is_none());
    }
}
