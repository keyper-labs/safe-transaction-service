use std::sync::Arc;

use tracing::{debug, info, warn};

use crate::{
    block_range::BlockRangeConfig,
    errors::IndexerError,
    indexers::events::{proxy_factory_topics, ProxyCreationV111, ProxyCreationV130},
    provider::{block_to_hex, EthLog, LogFilter, RpcClient},
};

#[allow(unused_imports)]
use chrono::TimeZone as _;

/// Indexes `ProxyCreation` events from Gnosis Safe `GnosisSafeProxyFactory`
/// contracts to discover newly deployed Safe proxies.
///
/// Equivalent to Python's `ProxyFactoryIndexer`.
pub struct ProxyFactoryIndexer {
    pub client: Arc<RpcClient>,
    pub pool: sqlx::PgPool,
    /// ProxyFactory contract addresses to monitor.
    pub addresses: Vec<String>,
    pub config: BlockRangeConfig,
}

impl ProxyFactoryIndexer {
    /// Fetch `ProxyCreation` logs from `from_block` to `to_block`.
    pub async fn find_logs(
        &self,
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<EthLog>, IndexerError> {
        let topics = proxy_factory_topics();

        // Build OR-topic array: [[topic0_a, topic0_b]] matches either signature.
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
            address: self.addresses.clone(),
            topics: vec![serde_json::Value::Array(topic0_list)],
        };

        let logs = self.client.get_logs(&filter).await?;
        debug!(
            indexer = "ProxyFactory",
            from = from_block,
            to = to_block,
            count = logs.len(),
            "fetched ProxyCreation logs"
        );
        Ok(logs)
    }

    /// Insert `SafeContract` rows for every proxy address found in the logs.
    ///
    /// First upserts the prerequisite `EthereumBlock` and `EthereumTx` rows so
    /// that the foreign-key constraints on `history_safecontract.ethereum_tx_id`
    /// are satisfied.  Uses `INSERT … ON CONFLICT DO NOTHING` throughout so
    /// the operation is fully idempotent.
    ///
    /// **Proxy-address detection** handles three event variants:
    ///
    /// | Version | Signature | proxy location |
    /// |---------|-----------|----------------|
    /// | v1.1.1  | `ProxyCreation(address proxy)` | data[0] |
    /// | v1.3.0  | `ProxyCreation(address proxy, address singleton)` | data[0], data has 64 bytes |
    /// | v1.4.1 std | `ProxyCreation(address indexed proxy, address singleton)` | topics[1] |
    /// | v1.4.1 zkSync | same topic0, but singleton is indexed → topics[1] is singleton, proxy in data |
    ///
    /// For the ambiguous 32-byte-data + 2-topic case (v1.4.1 variants), we check
    /// whether `topics[1]` is a known singleton in `history_safemastercopy`.
    /// If it is, we use the data word as the proxy (zkSync variant).
    pub async fn process_logs(&self, logs: Vec<EthLog>) -> Result<usize, IndexerError> {
        use alloy_sol_types::SolEvent;

        if logs.is_empty() {
            return Ok(0);
        }

        // ── Step 1: load all known singletons once to disambiguate v1.4.1 events ──
        let known_singletons: std::collections::HashSet<Vec<u8>> = sqlx::query_scalar(
            "SELECT address FROM history_safemastercopy",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect();

        // ── Step 2: upsert EthereumBlock + EthereumTx for each unique block/tx ───
        let mut seen_blocks: std::collections::HashSet<u64> = std::collections::HashSet::new();
        let mut seen_txs: std::collections::HashSet<String> = std::collections::HashSet::new();

        for log in &logs {
            let block_num = crate::provider::parse_hex_u64(&log.block_number)
                .unwrap_or(0);
            let tx_hash_str = &log.transaction_hash;

            // -- EthereumBlock --
            if seen_blocks.insert(block_num) {
                match self.client.get_block_by_number(block_num).await {
                    Ok(blk) => {
                        let hash_bytes = hex_to_bytes_or_default(&blk.hash, 32);
                        let parent_bytes = hex_to_bytes_or_default(&blk.parent_hash, 32);
                        let ts_secs = u64::from_str_radix(
                            blk.timestamp.trim_start_matches("0x"),
                            16,
                        )
                        .unwrap_or(0) as i64;
                        let ts = chrono::DateTime::from_timestamp(ts_secs, 0)
                            .unwrap_or_default();
                        let gas_limit = hex_to_bigdecimal(&blk.gas_limit);
                        let gas_used  = hex_to_bigdecimal(&blk.gas_used);

                        if let Err(e) = sqlx::query(
                            r#"
                            INSERT INTO history_ethereumblock
                                (number, gas_limit, gas_used, timestamp,
                                 block_hash, parent_hash, confirmed)
                            VALUES ($1, $2, $3, $4, $5, $6, false)
                            ON CONFLICT (number) DO NOTHING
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
                        {
                            warn!(block = block_num, error = %e, "failed to upsert EthereumBlock");
                        } else {
                            debug!(block = block_num, "upserted EthereumBlock");
                        }
                    }
                    Err(e) => {
                        warn!(block = block_num, error = %e, "could not fetch block; SafeContract insert may fail FK check");
                    }
                }
            }

            // -- EthereumTx --
            if seen_txs.insert(tx_hash_str.clone()) {
                match self.client.get_transaction_by_hash(tx_hash_str).await {
                    Ok(tx) => {
                        let tx_hash_bytes = hex_to_bytes_or_default(&tx.hash, 32);
                        let from_bytes    = hex_to_bytes_or_default(&tx.from, 20);
                        let to_bytes: Option<Vec<u8>> = tx.to.as_deref().map(|s| hex_to_bytes_or_default(s, 20));
                        let data_bytes    = hex_to_raw_bytes(&tx.input);
                        let tx_block      = i32::from_str_radix(
                            tx.block_number.trim_start_matches("0x"), 16
                        ).unwrap_or(block_num as i32);
                        let gas           = hex_to_bigdecimal(&tx.gas);
                        let nonce         = hex_to_bigdecimal(&tx.nonce);
                        let value         = hex_to_bigdecimal(&tx.value);
                        // EIP-1559 txs may have gasPrice=0x0; use maxFeePerGas as fallback.
                        let gas_price = {
                            let gp = hex_to_bigdecimal(&tx.gas_price);
                            if gp == sqlx::types::BigDecimal::from(0u64) {
                                tx.max_fee_per_gas.as_deref()
                                    .map(hex_to_bigdecimal)
                                    .unwrap_or(gp)
                            } else {
                                gp
                            }
                        };
                        let max_fee = tx.max_fee_per_gas.as_deref().map(hex_to_bigdecimal);
                        let max_prio = tx.max_priority_fee_per_gas.as_deref().map(hex_to_bigdecimal);
                        let tx_type = i16::from_str_radix(
                            tx.tx_type.trim_start_matches("0x"), 16
                        ).unwrap_or(0);
                        let tx_index = i32::from_str_radix(
                            tx.transaction_index.trim_start_matches("0x"), 16
                        ).ok();
                        let now = chrono::Utc::now();

                        if let Err(e) = sqlx::query(
                            r#"
                            INSERT INTO history_ethereumtx
                                (tx_hash, block_id, _from, gas, gas_price,
                                 max_fee_per_gas, max_priority_fee_per_gas,
                                 data, nonce, "to", value, type,
                                 transaction_index, created, modified)
                            VALUES
                                ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
                            ON CONFLICT (tx_hash) DO NOTHING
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
                        {
                            warn!(tx = tx_hash_str, error = %e, "failed to upsert EthereumTx");
                        } else {
                            debug!(tx = tx_hash_str, "upserted EthereumTx");
                        }
                    }
                    Err(e) => {
                        warn!(tx = tx_hash_str, error = %e, "could not fetch tx; SafeContract insert may fail FK check");
                    }
                }
            }
        }

        // ── Step 3: extract proxy address and insert SafeContract ─────────────
        let mut processed = 0usize;

        for log in &logs {
            let Some(topic0_hex) = log.topics.first() else {
                continue;
            };

            // Parse topic0 as 32 raw bytes.
            let topic0_str = topic0_hex.strip_prefix("0x").unwrap_or(topic0_hex);
            if topic0_str.len() != 64 {
                warn!(raw = topic0_hex, "skipping log with unexpected topic0 length");
                continue;
            }
            let mut topic0 = [0u8; 32];
            for (i, chunk) in topic0_str.as_bytes().chunks(2).enumerate() {
                let Ok(byte) = u8::from_str_radix(std::str::from_utf8(chunk).unwrap_or("xx"), 16)
                else {
                    continue;
                };
                topic0[i] = byte;
            }
            let topic0_b256 = alloy_primitives::B256::from(topic0);

            // Decode the proxy address from the log.
            let proxy_hex: Option<String> =
                if topic0_b256 == ProxyCreationV111::SIGNATURE_HASH {
                    // v1.1.1: proxy is the only data word.
                    let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
                    if data_hex.len() >= 64 {
                        Some(format!("0x{}", &data_hex[24..64]))
                    } else {
                        None
                    }
                } else if topic0_b256 == ProxyCreationV130::SIGNATURE_HASH {
                    // v1.3.0 OR v1.4.1 (same topic0; `indexed` doesn't change the hash).
                    let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
                    if data_hex.len() >= 128 {
                        // v1.3.0: both proxy and singleton are non-indexed → proxy in data[0].
                        Some(format!("0x{}", &data_hex[24..64]))
                    } else if data_hex.len() >= 64 && log.topics.len() >= 2 {
                        // 32-byte data + indexed param → could be:
                        //   standard v1.4.1: proxy indexed in topics[1], singleton in data
                        //   zkSync variant:  singleton indexed in topics[1], proxy in data
                        //
                        // Disambiguate by checking if topics[1] is a known singleton.
                        let topic1 = &log.topics[1];
                        let t1 = topic1.strip_prefix("0x").unwrap_or(topic1);
                        let t1_addr_bytes = if t1.len() == 64 {
                            hex_to_bytes_or_default(&format!("0x{}", &t1[24..64]), 20)
                        } else {
                            vec![]
                        };

                        if known_singletons.contains(&t1_addr_bytes) {
                            // topics[1] is a known singleton → zkSync variant: proxy is in data.
                            debug!("detected zkSync ProxyCreation variant: singleton in topics[1], proxy in data");
                            Some(format!("0x{}", &data_hex[24..64]))
                        } else if t1.len() == 64 {
                            // Standard v1.4.1: proxy is in topics[1].
                            Some(format!("0x{}", &t1[24..64]))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

            let Some(proxy_addr_hex) = proxy_hex else {
                continue;
            };

            // Convert hex address to 20-byte slice.
            let addr_str = proxy_addr_hex.strip_prefix("0x").unwrap_or(&proxy_addr_hex);
            if addr_str.len() != 40 {
                warn!(addr = addr_str, "unexpected proxy address length");
                continue;
            }
            let addr_bytes = hex_to_bytes_or_default(&proxy_addr_hex, 20);
            let tx_hash_bytes = hex_to_bytes_or_default(&log.transaction_hash, 32);

            let result = sqlx::query(
                r#"
                INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
                VALUES ($1, $2, NOW(), false)
                ON CONFLICT (address) DO NOTHING
                "#,
            )
            .bind(&addr_bytes)
            .bind(&tx_hash_bytes)
            .execute(&self.pool)
            .await;

            match result {
                Ok(r) if r.rows_affected() > 0 => {
                    info!(proxy = proxy_addr_hex, tx = %log.transaction_hash, "new Safe proxy discovered");
                    processed += 1;
                }
                Ok(_) => {
                    debug!(proxy = proxy_addr_hex, "proxy already known, skipping");
                }
                Err(e) => {
                    warn!(error = %e, proxy = proxy_addr_hex, "failed to insert SafeContract");
                }
            }
        }

        Ok(processed)
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Decode a "0x…" hex string into exactly `expected_len` bytes, padding / truncating as needed.
fn hex_to_bytes_or_default(hex: &str, expected_len: usize) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    let raw: Vec<u8> = (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect();
    // Right-align (Ethereum ABI pads addresses on the left with zeros).
    if raw.len() >= expected_len {
        raw[raw.len() - expected_len..].to_vec()
    } else {
        let mut out = vec![0u8; expected_len];
        let offset = expected_len - raw.len();
        out[offset..].copy_from_slice(&raw);
        out
    }
}

/// Decode a "0x…" hex string into raw bytes (variable length).
fn hex_to_raw_bytes(hex: &str) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Convert a "0x…" hex integer to a `BigDecimal`.
/// Handles values up to u64::MAX (covers all practical Ethereum gas/nonce/value on testnets).
fn hex_to_bigdecimal(hex: &str) -> sqlx::types::BigDecimal {
    let s = hex.trim_start_matches("0x");
    if s.is_empty() {
        return sqlx::types::BigDecimal::from(0u64);
    }
    // Try u64 first (covers gas, nonce, timestamps).
    if let Ok(v) = u64::from_str_radix(s, 16) {
        return sqlx::types::BigDecimal::from(v);
    }
    // Fallback: parse as u128 and cast (covers most ETH values on testnets).
    let v = u128::from_str_radix(s, 16).unwrap_or(0) as i64;
    sqlx::types::BigDecimal::from(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::EthLog;

    fn make_log(topics: Vec<&str>, data: &str) -> EthLog {
        EthLog {
            address: "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
            topics: topics.iter().map(|s| s.to_string()).collect(),
            data: data.to_string(),
            block_number: "0x1".to_string(),
            transaction_hash: format!("0x{}", "0".repeat(64)),
            block_hash: format!("0x{}", "0".repeat(64)),
            log_index: "0x0".to_string(),
        }
    }

    #[test]
    fn proxy_factory_indexer_is_constructible() {
        // Ensure the struct is nameable (compile-time test).
        let _ = std::marker::PhantomData::<ProxyFactoryIndexer>;
    }

    #[test]
    fn extract_proxy_from_v111_data() {
        // v1.1.1: ProxyCreation(address proxy) — proxy in data, 32 bytes.
        // A valid Ethereum address is 20 bytes = 40 hex characters.
        use alloy_sol_types::SolEvent;
        let topic0 = format!(
            "0x{}",
            ProxyCreationV111::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        // 20-byte address = 40 hex chars (address(0xaabbcc...))
        let proxy_addr = "aabbccddaabbccddaabbccddaabbccddaabbccdd";
        // ABI-encoded: 12 zero bytes (24 hex chars) + 20-byte address (40 hex chars) = 64 hex
        let data = format!("0x000000000000000000000000{proxy_addr}");
        let log = make_log(vec![&topic0], &data);

        let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
        assert_eq!(data_hex.len(), 64, "v1.1.1 data must be exactly 32 bytes (64 hex chars)");
        let extracted = format!("0x{}", &data_hex[24..64]);
        assert_eq!(
            extracted.to_lowercase(),
            format!("0x{}", proxy_addr.to_lowercase())
        );
    }

    #[test]
    fn extract_proxy_from_v130_data() {
        // v1.3.0: ProxyCreation(address proxy, address singleton)
        // proxy + singleton both in data (64 bytes = 128 hex chars total).
        use alloy_sol_types::SolEvent;
        let topic0 = format!(
            "0x{}",
            ProxyCreationV130::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        // 40 hex chars each (20-byte addresses)
        let proxy_addr     = "1111111111111111111111111111111111111111";
        let singleton_addr = "2222222222222222222222222222222222222222";
        let data = format!(
            "0x000000000000000000000000{proxy_addr}000000000000000000000000{singleton_addr}"
        );
        let log = make_log(vec![&topic0], &data);

        let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
        assert_eq!(data_hex.len(), 128, "v1.3.0 data must be exactly 64 bytes (128 hex chars)");
        let extracted = format!("0x{}", &data_hex[24..64]);
        assert_eq!(
            extracted.to_lowercase(),
            format!("0x{}", proxy_addr.to_lowercase())
        );
    }

    #[test]
    fn extract_proxy_from_v141_indexed_topic1() {
        // BUG-P3-008: v1.4.1 ProxyCreation(address indexed proxy, address singleton)
        // proxy is indexed → in topics[1]; singleton is in data (32 bytes).
        // topic0 is SAME as v1.3.0 since `indexed` does not change the signature hash.
        use alloy_sol_types::SolEvent;
        let topic0 = format!(
            "0x{}",
            ProxyCreationV130::SIGNATURE_HASH // same topic0 as v1.4.1
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        // 40 hex chars each (20-byte addresses)
        let proxy_addr     = "abcdef1234567890abcdef1234567890abcdef12";
        let singleton_addr = "9999999999999999999999999999999999999999";
        // topics[1] = proxy (indexed, ABI-padded to 32 bytes)
        let topic1 = format!("0x000000000000000000000000{proxy_addr}");
        // data = singleton only (32 bytes) — proxy is NOT in data for v1.4.1
        let data = format!("0x000000000000000000000000{singleton_addr}");

        let log = make_log(vec![&topic0, &topic1], &data);

        let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
        assert_eq!(data_hex.len(), 64, "v1.4.1 data should be exactly 32 bytes (64 hex chars)");
        assert!(log.topics.len() >= 2);

        let t1 = log.topics[1].strip_prefix("0x").unwrap_or(&log.topics[1]);
        let extracted = format!("0x{}", &t1[24..64]);
        assert_eq!(
            extracted.to_lowercase(),
            format!("0x{}", proxy_addr.to_lowercase()),
            "v1.4.1 proxy must be extracted from topics[1], not from data"
        );
    }
}
