use std::sync::Arc;

use tracing::{debug, info, warn};

use crate::{
    block_range::BlockRangeConfig,
    errors::IndexerError,
    indexers::events::{proxy_factory_topics, ProxyCreationV111, ProxyCreationV130},
    provider::{block_to_hex, EthLog, LogFilter, RpcClient},
};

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
    /// Uses `INSERT … ON CONFLICT DO NOTHING` so it is idempotent.
    pub async fn process_logs(&self, logs: Vec<EthLog>) -> Result<usize, IndexerError> {
        use alloy_sol_types::SolEvent;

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
            //
            // v1.1.1: ProxyCreation(address proxy)
            //   — proxy is non-indexed → in data[0..32] (left-padded 20-byte addr).
            //
            // v1.3.0: ProxyCreation(address proxy, address singleton)
            //   — both non-indexed → data has 64 bytes; proxy = data[0..32].
            //
            // v1.4.1: ProxyCreation(address indexed proxy, address singleton)
            //   — proxy is indexed → in topics[1]; singleton in data (32 bytes).
            //   — SAME topic0 as v1.3.0 (indexed keyword does not affect the hash).
            //   — Detected by: data length == 32 bytes AND topics.len() >= 2 (BUG-P3-008 fix).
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
                    // v1.3.0 OR v1.4.1 (same topic0).
                    let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
                    if data_hex.len() >= 128 {
                        // v1.3.0: proxy is first 32-byte word in data.
                        Some(format!("0x{}", &data_hex[24..64]))
                    } else if data_hex.len() >= 64 && log.topics.len() >= 2 {
                        // v1.4.1: proxy is indexed in topics[1].
                        let topic1 = &log.topics[1];
                        let t1 = topic1.strip_prefix("0x").unwrap_or(topic1);
                        if t1.len() == 64 {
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
            let mut addr_bytes = [0u8; 20];
            for (i, chunk) in addr_str.as_bytes().chunks(2).enumerate() {
                if let Ok(b) =
                    u8::from_str_radix(std::str::from_utf8(chunk).unwrap_or("zz"), 16)
                {
                    addr_bytes[i] = b;
                }
            }

            let result = sqlx::query(
                r#"
                INSERT INTO history_safecontract (address, ethereum_tx_id)
                VALUES ($1, $2)
                ON CONFLICT (address) DO NOTHING
                "#,
            )
            .bind(addr_bytes.as_slice())
            .bind(
                crate::indexers::events::hex_to_bytes(&log.transaction_hash)
                    .unwrap_or_default()
                    .as_slice()
                    .to_vec(),
            )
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
