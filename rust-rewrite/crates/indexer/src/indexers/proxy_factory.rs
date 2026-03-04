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
            let proxy_hex: Option<String> = if topic0_b256 == ProxyCreationV111::SIGNATURE_HASH
                || topic0_b256 == ProxyCreationV130::SIGNATURE_HASH
            {
                // The proxy address is always the first non-indexed parameter
                // (it is not indexed in either version).  It lives in `data`.
                // The first 32 bytes of `data` are the ABI-encoded address
                // (left-padded with 12 zero bytes).
                let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
                if data_hex.len() >= 64 {
                    // bytes 12..32 of the first word are the 20-byte address
                    let addr_hex = &data_hex[24..64];
                    Some(format!("0x{addr_hex}"))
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

    #[test]
    fn proxy_factory_indexer_is_constructible() {
        // Ensure the struct is nameable (compile-time test).
        let _ = std::marker::PhantomData::<ProxyFactoryIndexer>;
    }
}
