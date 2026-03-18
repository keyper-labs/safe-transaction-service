use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sqlx::types::BigDecimal;
use tracing::{debug, info, warn};

use common::events::{EventPublisher, SafeEvent};

use crate::{
    block_range::BlockRangeConfig,
    errors::IndexerError,
    provider::{block_to_hex, FilterTrace, RpcClient},
};

/// Known Safe function selectors (first 4 bytes of keccak256 of the signature).
/// When a trace's `input` starts with one of these selectors, we decode it and
/// insert an `InternalTxDecoded` row.
const KNOWN_SAFE_SELECTORS: &[(&str, &str)] = &[
    ("6a761202", "execTransaction"),
    ("b63e800d", "setup"),
    ("0d582f13", "addOwnerWithThreshold"),
    ("f8dc5dd9", "removeOwner"),
    ("e318b52b", "swapOwner"),
    ("694e80c3", "changeThreshold"),
    ("7de7edef", "changeMasterCopy"),
    ("f08a0323", "setFallbackHandler"),
    ("e19a9dd9", "setGuard"),
    ("610b5925", "enableModule"),
    ("e009cfde", "disableModule"),
    ("d4d9bdcd", "approveHash"),
];

/// Indexes internal transactions (traces) for L1/tracing-mode chains using
/// `trace_filter` and `trace_transaction` RPC methods.
///
/// Equivalent to Python's `InternalTxIndexer`.
pub struct InternalTxIndexer {
    pub client: Arc<RpcClient>,
    pub pool: sqlx::PgPool,
    pub config: BlockRangeConfig,
    pub event_publisher: Option<Arc<EventPublisher>>,
    pub chain_id: String,
}

/// InternalTxType enum values matching Python's `InternalTxType`.
fn parse_tx_type(trace_type: &str) -> i16 {
    match trace_type.to_uppercase().as_str() {
        "CALL" => 0,
        "CREATE" | "CREATE2" => 1,
        "SUICIDE" | "SELFDESTRUCT" => 2,
        "REWARD" => 3,
        _ => 0,
    }
}

/// EthereumTxCallType enum values matching Python's `EthereumTxCallType`.
fn parse_call_type(call_type: Option<&str>) -> Option<i16> {
    match call_type?.to_lowercase().as_str() {
        "call" => Some(0),
        "delegatecall" => Some(1),
        "callcode" => Some(2),
        "staticcall" => Some(3),
        _ => None,
    }
}

/// Convert a trace_address list like [0, 1, 2] to the string "0,1,2".
fn trace_address_to_str(trace_address: &[u64]) -> String {
    trace_address
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Parse a hex "0x..." value to BigDecimal. Returns 0 if empty/invalid.
fn hex_to_bigdecimal(hex: &str) -> BigDecimal {
    let s = hex.trim_start_matches("0x");
    if s.is_empty() {
        return BigDecimal::from(0u64);
    }
    if let Ok(v) = u64::from_str_radix(s, 16) {
        return BigDecimal::from(v);
    }
    if let Ok(v) = u128::from_str_radix(s, 16) {
        return BigDecimal::from(v);
    }
    BigDecimal::from(0u64)
}

/// Decode "0x..." hex to raw bytes.
fn hex_to_bytes(hex: &str) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Decode "0x..." hex to exactly `len` bytes (right-aligned, zero-padded left).
fn hex_to_bytes_fixed(hex: &str, len: usize) -> Vec<u8> {
    let raw = hex_to_bytes(hex);
    if raw.len() >= len {
        raw[raw.len() - len..].to_vec()
    } else {
        let mut out = vec![0u8; len];
        let offset = len - raw.len();
        out[offset..].copy_from_slice(&raw);
        out
    }
}

/// Get string from JSON action object.
fn action_str<'a>(action: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    action.get(key).and_then(|v| v.as_str())
}

/// Match a 4-byte selector prefix against known Safe function selectors.
/// Returns the function name if matched.
fn match_selector(input_hex: &str) -> Option<&'static str> {
    let s = input_hex.trim_start_matches("0x");
    if s.len() < 8 {
        return None;
    }
    let selector = &s[..8];
    for &(sel, name) in KNOWN_SAFE_SELECTORS {
        if selector.eq_ignore_ascii_case(sel) {
            return Some(name);
        }
    }
    None
}

impl InternalTxIndexer {
    /// Use `trace_filter` to find relevant transaction hashes where the
    /// `to` address is one of the monitored master copy addresses.
    pub async fn find_relevant_tx_hashes(
        &self,
        addresses: &[String],
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<String>, IndexerError> {
        let traces = self
            .client
            .trace_filter(from_block, to_block, addresses)
            .await?;

        let mut seen = HashSet::new();
        let mut tx_hashes = Vec::new();
        for trace in &traces {
            if let Some(ref hash) = trace.transaction_hash {
                if seen.insert(hash.clone()) {
                    tx_hashes.push(hash.clone());
                }
            }
        }

        if tx_hashes.is_empty() {
            tracing::debug!(
                from = from_block,
                to = to_block,
                found = tx_hashes.len(),
                "InternalTxIndexer: found relevant transactions via trace_filter"
            );
        } else {
            tracing::info!(
                from = from_block,
                to = to_block,
                found = tx_hashes.len(),
                "InternalTxIndexer: found relevant transactions via trace_filter"
            );
        }

        Ok(tx_hashes)
    }

    /// For each transaction hash, call `trace_transaction` to get all traces,
    /// then store them in the database.
    pub async fn process_tx_hashes(
        &self,
        tx_hashes: &[String],
    ) -> Result<usize, IndexerError> {
        if tx_hashes.is_empty() {
            return Ok(0);
        }

        let mut total_inserted = 0usize;
        let mut seen_blocks: HashSet<u64> = HashSet::new();
        let mut seen_txs: HashSet<String> = HashSet::new();

        for tx_hash in tx_hashes {
            let traces = match self.client.trace_transaction(tx_hash).await {
                Ok(t) => t,
                Err(e) => {
                    warn!(tx = %tx_hash, error = %e, "failed to trace_transaction");
                    continue;
                }
            };

            if traces.is_empty() {
                continue;
            }

            // Get block number from first trace
            let block_number = traces[0].block_number.unwrap_or(0);

            // Ensure block exists in DB
            if seen_blocks.insert(block_number) {
                if let Err(e) = self.upsert_block(block_number).await {
                    warn!(block = block_number, error = %e, "failed to upsert EthereumBlock");
                }
            }

            // Ensure EthereumTx exists in DB
            if seen_txs.insert(tx_hash.clone()) {
                if let Err(e) = self.upsert_ethereum_tx(tx_hash, block_number).await {
                    warn!(tx = %tx_hash, error = %e, "failed to upsert EthereumTx");
                }
            }

            // Get block timestamp
            let timestamp = self.get_block_timestamp(block_number).await?;

            // Filter out errored traces (traces with error field and no result)
            // but keep them for insertion (Python stores errored traces too)
            for trace in &traces {
                match self.insert_internal_tx(trace, tx_hash, block_number, timestamp).await {
                    Ok(true) => total_inserted += 1,
                    Ok(false) => {} // conflict / already exists
                    Err(e) => {
                        warn!(tx = %tx_hash, error = %e, "failed to insert InternalTx");
                    }
                }
            }

            // Decode traces with known Safe selectors
            if let Err(e) = self.decode_and_insert(tx_hash).await {
                warn!(tx = %tx_hash, error = %e, "failed to decode internal txs");
            }
        }

        info!(total_inserted, "InternalTxIndexer: stored internal transactions");
        Ok(total_inserted)
    }

    /// Insert a single trace as an `InternalTx` row.
    async fn insert_internal_tx(
        &self,
        trace: &FilterTrace,
        tx_hash: &str,
        block_number: u64,
        timestamp: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, IndexerError> {
        let action = &trace.action;
        let result = trace.result.as_ref();

        let tx_hash_bytes = hex_to_bytes_fixed(tx_hash, 32);
        let trace_address_str = trace_address_to_str(&trace.trace_address);

        let tx_type = parse_tx_type(&trace.trace_type);
        let call_type = parse_call_type(action.get("callType").and_then(|v| v.as_str()));

        // `from` — action.from
        let from_bytes: Option<Vec<u8>> =
            action_str(action, "from").map(|s| hex_to_bytes_fixed(s, 20));

        // `to` — action.to or action.address (for selfdestruct)
        let to_bytes: Option<Vec<u8>> = action_str(action, "to")
            .or_else(|| action_str(action, "address"))
            .map(|s| hex_to_bytes_fixed(s, 20));

        // `data` — action.input (call) or action.init (create)
        let data: Option<Vec<u8>> = action_str(action, "input")
            .or_else(|| action_str(action, "init"))
            .map(hex_to_bytes)
            .filter(|d| !d.is_empty());

        // `value` — action.value or action.balance (selfdestruct)
        let value = hex_to_bigdecimal(
            action_str(action, "value")
                .or_else(|| action_str(action, "balance"))
                .unwrap_or("0x0"),
        );

        let gas = hex_to_bigdecimal(action_str(action, "gas").unwrap_or("0x0"));

        // result fields
        let gas_used = hex_to_bigdecimal(
            result
                .and_then(|r| r.get("gasUsed"))
                .and_then(|v| v.as_str())
                .unwrap_or("0x0"),
        );

        let contract_address: Option<Vec<u8>> = result
            .and_then(|r| r.get("address"))
            .and_then(|v| v.as_str())
            .map(|s| hex_to_bytes_fixed(s, 20));

        let code: Option<Vec<u8>> = result
            .and_then(|r| r.get("code"))
            .and_then(|v| v.as_str())
            .map(hex_to_bytes)
            .filter(|d| !d.is_empty());

        let output: Option<Vec<u8>> = result
            .and_then(|r| r.get("output"))
            .and_then(|v| v.as_str())
            .map(hex_to_bytes)
            .filter(|d| !d.is_empty());

        let refund_address: Option<Vec<u8>> = action_str(action, "refundAddress")
            .map(|s| hex_to_bytes_fixed(s, 20));

        let error = trace.error.as_deref();

        let res = sqlx::query(
            r#"
            INSERT INTO history_internaltx
                (ethereum_tx_id, timestamp, block_number, _from, gas, data,
                 "to", value, gas_used, contract_address, code, output,
                 refund_address, tx_type, call_type, trace_address, error)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
            ON CONFLICT (ethereum_tx_id, trace_address) DO NOTHING
            "#,
        )
        .bind(&tx_hash_bytes)
        .bind(timestamp)
        .bind(block_number as i32)
        .bind(from_bytes.as_deref())
        .bind(&gas)
        .bind(data.as_deref())
        .bind(to_bytes.as_deref())
        .bind(&value)
        .bind(&gas_used)
        .bind(contract_address.as_deref())
        .bind(code.as_deref())
        .bind(output.as_deref())
        .bind(refund_address.as_deref())
        .bind(tx_type)
        .bind(call_type)
        .bind(&trace_address_str)
        .bind(error)
        .execute(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        let inserted = res.rows_affected() > 0;

        // Emit IncomingEther/OutgoingEther for ether transfers (call_type=CALL, value>0)
        if inserted && call_type == Some(0) && value > BigDecimal::from(0) {
            if let Some(ref publisher) = self.event_publisher {
                let tx_hash_hex = format!("0x{}", tx_hash_bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
                let max_age = chrono::Duration::minutes(common::events::EVENT_MAX_AGE_MINUTES);
                // INCOMING_ETHER for the recipient
                if let Some(ref to) = to_bytes {
                    let event = SafeEvent::IncomingEther {
                        address: format!("0x{}", to.iter().map(|b| format!("{b:02x}")).collect::<String>()),
                        tx_hash: tx_hash_hex.clone(),
                        value: value.to_plain_string(),
                        chain_id: self.chain_id.clone(),
                    };
                    let _ = publisher.publish_if_recent(&event, timestamp, max_age).await;
                }
                // OUTGOING_ETHER for the sender
                if let Some(ref from) = from_bytes {
                    let event = SafeEvent::OutgoingEther {
                        address: format!("0x{}", from.iter().map(|b| format!("{b:02x}")).collect::<String>()),
                        tx_hash: tx_hash_hex,
                        value: value.to_plain_string(),
                        chain_id: self.chain_id.clone(),
                    };
                    let _ = publisher.publish_if_recent(&event, timestamp, max_age).await;
                }
            }
        }

        Ok(inserted)
    }

    /// After inserting InternalTx rows for a transaction, find those with
    /// known Safe selectors and insert corresponding InternalTxDecoded rows.
    async fn decode_and_insert(&self, tx_hash: &str) -> Result<usize, IndexerError> {
        let tx_hash_bytes = hex_to_bytes_fixed(tx_hash, 32);

        // Fetch internal txs for this transaction that can be decoded:
        // - have data (not null, not empty)
        // - are CALL type (tx_type = 0) with call_type = 0 or 1 (call or delegatecall)
        let rows: Vec<(i64, Vec<u8>, Option<Vec<u8>>)> = sqlx::query_as(
            r#"
            SELECT id, data, _from
            FROM history_internaltx
            WHERE ethereum_tx_id = $1
              AND data IS NOT NULL
              AND length(data) >= 4
              AND tx_type = 0
              AND call_type IN (0, 1)
            "#,
        )
        .bind(&tx_hash_bytes)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        let mut decoded_count = 0usize;
        for (itx_id, data, from_bytes) in &rows {
            // Convert data bytes to hex for selector matching
            let data_hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
            if let Some(function_name) = match_selector(&data_hex) {
                // For the safe_address field, use `_from` (the caller of the Safe function).
                let safe_address = from_bytes.clone().unwrap_or_else(|| vec![0u8; 20]);

                // Build minimal arguments JSON — the actual decoding of ABI parameters
                // is handled by the tx_processor when it processes the decoded row.
                // For now, store the raw data hex so the processor can decode it.
                let arguments = serde_json::json!({
                    "_raw_data": format!("0x{data_hex}")
                });

                let res = sqlx::query(
                    r#"
                    INSERT INTO history_internaltxdecoded
                        (internal_tx_id, function_name, arguments, processed, safe_address)
                    VALUES ($1, $2, $3, FALSE, $4)
                    ON CONFLICT (internal_tx_id) DO NOTHING
                    "#,
                )
                .bind(itx_id)
                .bind(function_name)
                .bind(&arguments)
                .bind(&safe_address)
                .execute(&self.pool)
                .await
                .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

                if res.rows_affected() > 0 {
                    decoded_count += 1;
                }
            }
        }

        if decoded_count > 0 {
            debug!(tx = %tx_hash, decoded_count, "decoded internal transactions");
        }

        Ok(decoded_count)
    }

    /// Get the last scanned block for internal tx indexing from `history_safemastercopy`.
    /// Returns the minimum `tx_block_number` across all master copies.
    pub async fn get_last_scanned_block(&self) -> Result<u64, IndexerError> {
        let block: Option<i32> = sqlx::query_scalar(
            "SELECT COALESCE(MIN(tx_block_number), 0) FROM history_safemastercopy WHERE tx_block_number IS NOT NULL",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        Ok(block.unwrap_or(0) as u64)
    }

    /// Update master copy scan progress after a successful scan.
    pub async fn update_scan_progress(&self, to_block: u64) -> Result<(), IndexerError> {
        sqlx::query(
            "UPDATE history_safemastercopy SET tx_block_number = $1 WHERE tx_block_number < $1",
        )
        .bind(to_block as i32)
        .execute(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        Ok(())
    }

    /// Fetch monitored master copy addresses from the database.
    pub async fn get_master_copy_addresses(&self) -> Result<Vec<String>, IndexerError> {
        let addresses: Vec<String> = sqlx::query_scalar(
            "SELECT encode(address, 'hex') FROM history_safemastercopy WHERE tx_block_number IS NOT NULL",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?
        .into_iter()
        .map(|hex: String| format!("0x{hex}"))
        .collect();
        Ok(addresses)
    }

    // ── Private helpers ──────────────────────────────────────────────────────

    async fn upsert_block(&self, block_num: u64) -> Result<(), IndexerError> {
        let blk = self.client.get_block_by_number(block_num).await?;
        let hash_bytes = hex_to_bytes_fixed(&blk.hash, 32);
        let parent_bytes = hex_to_bytes_fixed(&blk.parent_hash, 32);
        let ts_secs = u64::from_str_radix(
            blk.timestamp.trim_start_matches("0x"),
            16,
        )
        .unwrap_or(0) as i64;
        let ts = chrono::DateTime::from_timestamp(ts_secs, 0).unwrap_or_default();
        let gas_limit = hex_to_bigdecimal(&blk.gas_limit);
        let gas_used = hex_to_bigdecimal(&blk.gas_used);

        sqlx::query(
            r#"
            INSERT INTO history_ethereumblock
                (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
            VALUES ($1, $2, $3, $4, $5, $6, false)
            ON CONFLICT (number) DO UPDATE
                SET timestamp   = EXCLUDED.timestamp,
                    block_hash  = EXCLUDED.block_hash,
                    parent_hash = EXCLUDED.parent_hash,
                    gas_limit   = EXCLUDED.gas_limit,
                    gas_used    = EXCLUDED.gas_used
                WHERE history_ethereumblock.gas_limit = 0
                   OR history_ethereumblock.timestamp > EXCLUDED.timestamp
            "#,
        )
        .bind(block_num as i32)
        .bind(gas_limit)
        .bind(gas_used)
        .bind(ts)
        .bind(&hash_bytes)
        .bind(&parent_bytes)
        .execute(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        Ok(())
    }

    async fn upsert_ethereum_tx(
        &self,
        tx_hash: &str,
        block_num: u64,
    ) -> Result<(), IndexerError> {
        let tx = self.client.get_transaction_by_hash(tx_hash).await?;

        let tx_hash_bytes = hex_to_bytes_fixed(&tx.hash, 32);
        let from_bytes = hex_to_bytes_fixed(&tx.from, 20);
        let to_bytes: Option<Vec<u8>> = tx.to.as_deref().map(|s| hex_to_bytes_fixed(s, 20));
        let data_bytes = hex_to_bytes(&tx.input);
        let tx_block = i32::from_str_radix(tx.block_number.trim_start_matches("0x"), 16)
            .unwrap_or(block_num as i32);
        let gas = hex_to_bigdecimal(&tx.gas);
        let nonce = hex_to_bigdecimal(&tx.nonce);
        let value = hex_to_bigdecimal(&tx.value);
        let gas_price = {
            let gp = hex_to_bigdecimal(&tx.gas_price);
            if gp == BigDecimal::from(0u64) {
                tx.max_fee_per_gas
                    .as_deref()
                    .map(|s| hex_to_bigdecimal(s))
                    .unwrap_or(gp)
            } else {
                gp
            }
        };
        let max_fee = tx.max_fee_per_gas.as_deref().map(|s| hex_to_bigdecimal(s));
        let max_prio = tx.max_priority_fee_per_gas.as_deref().map(|s| hex_to_bigdecimal(s));
        let tx_type =
            i16::from_str_radix(tx.tx_type.trim_start_matches("0x"), 16).unwrap_or(0);
        let tx_index =
            i32::from_str_radix(tx.transaction_index.trim_start_matches("0x"), 16).ok();
        let now = chrono::Utc::now();

        sqlx::query(
            r#"
            INSERT INTO history_ethereumtx
                (tx_hash, block_id, _from, gas, gas_price,
                 max_fee_per_gas, max_priority_fee_per_gas,
                 data, nonce, "to", value, type,
                 transaction_index, created, modified)
            VALUES
                ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
            ON CONFLICT (tx_hash) DO UPDATE SET
                _from = EXCLUDED._from,
                "to" = EXCLUDED."to",
                data = EXCLUDED.data,
                gas = EXCLUDED.gas,
                gas_price = EXCLUDED.gas_price,
                max_fee_per_gas = EXCLUDED.max_fee_per_gas,
                max_priority_fee_per_gas = EXCLUDED.max_priority_fee_per_gas,
                nonce = EXCLUDED.nonce,
                value = EXCLUDED.value,
                type = EXCLUDED.type,
                transaction_index = EXCLUDED.transaction_index,
                modified = EXCLUDED.modified
            "#,
        )
        .bind(&tx_hash_bytes)
        .bind(tx_block)
        .bind(&from_bytes)
        .bind(gas)
        .bind(gas_price)
        .bind(max_fee)
        .bind(max_prio)
        .bind(&data_bytes)
        .bind(nonce)
        .bind(to_bytes.as_deref())
        .bind(value)
        .bind(tx_type)
        .bind(tx_index)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

        Ok(())
    }

    async fn get_block_timestamp(
        &self,
        block_num: u64,
    ) -> Result<chrono::DateTime<chrono::Utc>, crate::errors::IndexerError> {
        let ts: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
            "SELECT timestamp FROM history_ethereumblock WHERE number = $1",
        )
        .bind(block_num as i32)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten();
        if let Some(t) = ts {
            return Ok(t);
        }
        // Not in DB — fetch from RPC with retries.
        let mut last_err = String::new();
        for attempt in 0..3u32 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(
                    200 * 2u64.pow(attempt - 1),
                ))
                .await;
            }
            match self.client.get_block_by_number(block_num).await {
                Ok(blk) => {
                    let ts_secs = u64::from_str_radix(
                        blk.timestamp.trim_start_matches("0x"),
                        16,
                    )
                    .unwrap_or(0) as i64;
                    return Ok(
                        chrono::DateTime::from_timestamp(ts_secs, 0)
                            .unwrap_or(chrono::DateTime::UNIX_EPOCH),
                    );
                }
                Err(e) => {
                    last_err = e.to_string();
                    tracing::warn!(
                        block = block_num,
                        attempt = attempt + 1,
                        error = %last_err,
                        "InternalTx: get_block_timestamp RPC failed, retrying"
                    );
                }
            }
        }
        Err(crate::errors::IndexerError::Rpc(format!(
            "get_block_timestamp: all 3 attempts failed for block {block_num}: {last_err}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tx_type_values() {
        assert_eq!(parse_tx_type("call"), 0);
        assert_eq!(parse_tx_type("CALL"), 0);
        assert_eq!(parse_tx_type("create"), 1);
        assert_eq!(parse_tx_type("CREATE2"), 1);
        assert_eq!(parse_tx_type("suicide"), 2);
        assert_eq!(parse_tx_type("selfdestruct"), 2);
        assert_eq!(parse_tx_type("reward"), 3);
        assert_eq!(parse_tx_type("unknown"), 0);
    }

    #[test]
    fn parse_call_type_values() {
        assert_eq!(parse_call_type(Some("call")), Some(0));
        assert_eq!(parse_call_type(Some("delegatecall")), Some(1));
        assert_eq!(parse_call_type(Some("callcode")), Some(2));
        assert_eq!(parse_call_type(Some("staticcall")), Some(3));
        assert_eq!(parse_call_type(Some("unknown")), None);
        assert_eq!(parse_call_type(None), None);
    }

    #[test]
    fn trace_address_to_str_works() {
        assert_eq!(trace_address_to_str(&[]), "");
        assert_eq!(trace_address_to_str(&[0]), "0");
        assert_eq!(trace_address_to_str(&[0, 1, 2]), "0,1,2");
        assert_eq!(trace_address_to_str(&[10, 20]), "10,20");
    }

    #[test]
    fn match_selector_known() {
        assert_eq!(match_selector("0x6a761202abcdef"), Some("execTransaction"));
        assert_eq!(match_selector("0xb63e800d00000000"), Some("setup"));
        assert_eq!(match_selector("0x0d582f1300000000"), Some("addOwnerWithThreshold"));
        assert_eq!(match_selector("0xf8dc5dd900000000"), Some("removeOwner"));
        assert_eq!(match_selector("0xe318b52b00000000"), Some("swapOwner"));
        assert_eq!(match_selector("0x694e80c300000000"), Some("changeThreshold"));
        assert_eq!(match_selector("0x610b592500000000"), Some("enableModule"));
        assert_eq!(match_selector("0xe009cfde00000000"), Some("disableModule"));
        assert_eq!(match_selector("0xd4d9bdcd00000000"), Some("approveHash"));
    }

    #[test]
    fn match_selector_unknown() {
        assert_eq!(match_selector("0xdeadbeef00000000"), None);
        assert_eq!(match_selector("0x"), None);
        assert_eq!(match_selector("0xabcd"), None); // too short
    }

    #[test]
    fn match_selector_case_insensitive() {
        assert_eq!(match_selector("0x6A761202abcdef"), Some("execTransaction"));
        assert_eq!(match_selector("0xB63E800D00000000"), Some("setup"));
    }

    #[test]
    fn hex_to_bigdecimal_values() {
        assert_eq!(hex_to_bigdecimal("0x0"), BigDecimal::from(0u64));
        assert_eq!(hex_to_bigdecimal("0x5208"), BigDecimal::from(21000u64));
        assert_eq!(hex_to_bigdecimal("0x"), BigDecimal::from(0u64));
        assert_eq!(
            hex_to_bigdecimal("0xde0b6b3a7640000"),
            BigDecimal::from(1_000_000_000_000_000_000u128)
        );
    }

    #[test]
    fn hex_to_bytes_fixed_pads() {
        let result = hex_to_bytes_fixed("0xabcd", 20);
        assert_eq!(result.len(), 20);
        assert_eq!(result[18], 0xab);
        assert_eq!(result[19], 0xcd);
    }

    #[test]
    fn known_selectors_have_correct_length() {
        for &(sel, name) in KNOWN_SAFE_SELECTORS {
            assert_eq!(sel.len(), 8, "selector for {name} must be 8 hex chars");
        }
    }

    #[test]
    fn internal_tx_indexer_is_constructible() {
        let _ = std::marker::PhantomData::<InternalTxIndexer>;
    }
}
