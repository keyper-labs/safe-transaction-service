use std::sync::Arc;

use alloy_sol_types::SolEvent;
use tracing::debug;

use crate::{
    block_range::BlockRangeConfig,
    errors::IndexerError,
    indexers::events::{hex_to_b256, hex_to_bytes, safe_event_topics, topic0_to_function_name, SafeSetup},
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
        let mut args = build_args_json(log);

        // For SafeSetup events, decode the event data and inject structured args
        // (_owners, _threshold, fallbackHandler) so that TxProcessorService can
        // reconstruct the initial Safe state.  Without this, decode_to_safe_function
        // silently returns None because the keys are absent (BUG-P3-007 fix).
        if function_name == "setup" {
            if let Some(setup_args) = decode_safe_setup_args(log) {
                if let (Some(base), Some(extra)) =
                    (args.as_object_mut(), setup_args.as_object())
                {
                    for (k, v) in extra {
                        base.insert(k.clone(), v.clone());
                    }
                }
            }
        }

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

/// Decode a `SafeSetup` event log and return the structured arguments needed by
/// `TxProcessorService::decode_to_safe_function("setup")`:
/// `_owners` (array of hex addresses), `_threshold` (u64), `fallbackHandler`.
///
/// Returns `None` when the log cannot be decoded as a `SafeSetup` event.
pub fn decode_safe_setup_args(log: &EthLog) -> Option<serde_json::Value> {
    let all_topics: Vec<alloy_primitives::B256> = log
        .topics
        .iter()
        .filter_map(|t| hex_to_b256(t).map(alloy_primitives::B256::from))
        .collect();

    let data_bytes = hex_to_bytes(&log.data).unwrap_or_default();

    let decoded = SafeSetup::decode_raw_log(&all_topics, &data_bytes, true).ok()?;

    let owners: Vec<serde_json::Value> = decoded
        .owners
        .iter()
        .map(|a| {
            let hex: String = a.as_slice().iter().map(|b| format!("{b:02x}")).collect();
            serde_json::Value::String(format!("0x{hex}"))
        })
        .collect();

    // Use string conversion to safely handle U256 → u64 (threshold is always small).
    let threshold: u64 = decoded.threshold.to_string().parse().unwrap_or(0);

    let fallback_hex: String = decoded
        .fallbackHandler
        .as_slice()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    Some(serde_json::json!({
        "_owners": owners,
        "_threshold": threshold,
        "fallbackHandler": format!("0x{fallback_hex}"),
    }))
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

    #[test]
    fn decode_safe_setup_args_extracts_owners_threshold_fallback() {
        // BUG-P3-007: verify that SafeSetup event data is decoded into the
        // structured keys (_owners, _threshold, fallbackHandler) required by
        // decode_to_safe_function("setup") in tx_processor.rs.
        //
        // SafeSetup(address indexed initiator, address[] owners, uint256 threshold,
        //           address initializer, address fallbackHandler)
        // Non-indexed data ABI encoding for (address[], uint256, address, address):
        //   Slot 0: 0x80 (offset to owners array)
        //   Slot 1: 2    (threshold)
        //   Slot 2: 0    (initializer = address(0))
        //   Slot 3: 3    (fallbackHandler = address(3))
        //   Slot 4: 1    (owners array length)
        //   Slot 5: 2    (owners[0] = address(2))

        let topic0 = format!(
            "0x{}",
            SafeSetup::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        // topics[1] = initiator (indexed) = address(1) padded to 32 bytes
        let topic1 = "0x0000000000000000000000000000000000000000000000000000000000000001";

        // ABI-encoded data (6 words × 64 hex chars = 384 chars + "0x" prefix)
        let data = concat!(
            "0x",
            "0000000000000000000000000000000000000000000000000000000000000080",
            "0000000000000000000000000000000000000000000000000000000000000002",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000003",
            "0000000000000000000000000000000000000000000000000000000000000001",
            "0000000000000000000000000000000000000000000000000000000000000002",
        );

        let log = EthLog {
            address: "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
            topics: vec![topic0, topic1.to_string()],
            data: data.to_string(),
            block_number: "0x1".to_string(),
            transaction_hash: format!("0x{}", "0".repeat(64)),
            block_hash: format!("0x{}", "0".repeat(64)),
            log_index: "0x0".to_string(),
        };

        let args = decode_safe_setup_args(&log)
            .expect("SafeSetup decode must succeed for well-formed log");

        let owners = args["_owners"].as_array().expect("_owners must be an array");
        assert_eq!(owners.len(), 1, "_owners must have exactly 1 element");
        let owner0 = owners[0].as_str().expect("owner must be a string");
        assert!(
            owner0.to_lowercase().ends_with("0000000000000000000000000000000000000002"),
            "owners[0] must be address(2), got: {owner0}"
        );

        let threshold = args["_threshold"].as_u64().expect("_threshold must be a number");
        assert_eq!(threshold, 2, "_threshold must be 2");

        let fh = args["fallbackHandler"]
            .as_str()
            .expect("fallbackHandler must be a string");
        assert!(
            fh.to_lowercase().ends_with("0000000000000000000000000000000000000003"),
            "fallbackHandler must be address(3), got: {fh}"
        );
    }

    #[test]
    fn decode_safe_setup_args_returns_none_for_invalid_data() {
        let log = EthLog {
            address: "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
            topics: vec!["0x000000000000000000000000000000000000000000000000000000000000dead"
                .to_string()],
            data: "0xinvaliddata".to_string(),
            block_number: "0x1".to_string(),
            transaction_hash: format!("0x{}", "0".repeat(64)),
            block_hash: format!("0x{}", "0".repeat(64)),
            log_index: "0x0".to_string(),
        };
        // Wrong topic0 + invalid data → None
        assert!(decode_safe_setup_args(&log).is_none());
    }

    // ── Gap analysis Task D: additional SafeEventsIndexer unit tests ──

    #[test]
    fn safe_setup_topic0_matches_keccak_of_solidity_signature() {
        // Verify SafeSetup topic0 matches keccak256 of the canonical event signature.
        use alloy_primitives::keccak256;
        let expected = keccak256(
            "SafeSetup(address,address[],uint256,address,address)",
        );
        assert_eq!(
            SafeSetup::SIGNATURE_HASH,
            alloy_primitives::B256::from(expected.0),
            "SafeSetup topic0 must match keccak256 of its Solidity signature"
        );
    }

    #[test]
    fn safe_event_topics_list_contains_safe_setup() {
        let topics = safe_event_topics();
        assert!(
            topics.contains(&SafeSetup::SIGNATURE_HASH),
            "safe_event_topics must include SafeSetup"
        );
    }

    #[test]
    fn safe_event_topics_list_contains_safe_multisig_transaction() {
        use crate::indexers::events::SafeMultiSigTransaction;
        let topics = safe_event_topics();
        assert!(
            topics.contains(&SafeMultiSigTransaction::SIGNATURE_HASH),
            "safe_event_topics must include SafeMultiSigTransaction"
        );
    }

    #[test]
    fn event_to_function_name_setup() {
        let t0 = format!(
            "0x{}",
            SafeSetup::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            SafeEventsIndexer::event_to_function_name(&t0),
            Some("setup"),
            "SafeSetup must map to function_name 'setup'"
        );
    }

    #[test]
    fn event_to_function_name_exec_transaction() {
        use crate::indexers::events::SafeMultiSigTransaction;
        let t0 = format!(
            "0x{}",
            SafeMultiSigTransaction::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            SafeEventsIndexer::event_to_function_name(&t0),
            Some("execTransaction"),
            "SafeMultiSigTransaction must map to 'execTransaction'"
        );
    }

    #[test]
    fn event_to_function_name_added_owner() {
        use crate::indexers::events::AddedOwner;
        let t0 = format!(
            "0x{}",
            AddedOwner::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            SafeEventsIndexer::event_to_function_name(&t0),
            Some("addOwnerWithThreshold"),
        );
    }

    #[test]
    fn event_to_function_name_removed_owner() {
        use crate::indexers::events::RemovedOwner;
        let t0 = format!(
            "0x{}",
            RemovedOwner::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            SafeEventsIndexer::event_to_function_name(&t0),
            Some("removeOwner"),
        );
    }

    #[test]
    fn event_to_function_name_changed_threshold() {
        use crate::indexers::events::ChangedThreshold;
        let t0 = format!(
            "0x{}",
            ChangedThreshold::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            SafeEventsIndexer::event_to_function_name(&t0),
            Some("changeThreshold"),
        );
    }

    #[test]
    fn hex_to_bytes_valid() {
        assert_eq!(
            hex_to_bytes("0xdeadbeef"),
            Some(vec![0xde, 0xad, 0xbe, 0xef])
        );
    }

    #[test]
    fn hex_to_bytes_empty() {
        assert_eq!(hex_to_bytes("0x"), Some(vec![]));
    }

    #[test]
    fn hex_to_bytes_odd_length_returns_none() {
        assert_eq!(hex_to_bytes("0xabc"), None);
    }

    #[test]
    fn hex_to_b256_valid_32_bytes() {
        let input = format!("0x{}", "ab".repeat(32));
        let result = hex_to_b256(&input);
        assert!(result.is_some());
        assert_eq!(result.unwrap()[0], 0xab);
    }

    #[test]
    fn hex_to_b256_wrong_length_returns_none() {
        assert!(hex_to_b256("0xabcd").is_none());
        assert!(hex_to_b256("0x").is_none());
    }

    #[test]
    fn build_args_json_contains_all_log_fields() {
        let log = EthLog {
            address: "0xaaaa000000000000000000000000000000000000".to_string(),
            topics: vec!["0xtopic0".to_string()],
            data: "0xdata".to_string(),
            block_number: "0x1".to_string(),
            transaction_hash: "0xtxhash".to_string(),
            block_hash: "0xblockhash".to_string(),
            log_index: "0x0".to_string(),
        };

        let args = build_args_json(&log);
        assert_eq!(args["address"], "0xaaaa000000000000000000000000000000000000");
        assert_eq!(args["blockNumber"], "0x1");
        assert_eq!(args["transactionHash"], "0xtxhash");
        assert_eq!(args["logIndex"], "0x0");
        assert_eq!(args["data"], "0xdata");
        assert!(args["topics"].is_array());
    }
}
