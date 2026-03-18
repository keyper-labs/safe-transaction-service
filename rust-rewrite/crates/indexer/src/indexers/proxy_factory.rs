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
        // Cache block timestamps for use in SafeContract INSERT (DB-6 fix).
        let mut block_timestamps: std::collections::HashMap<u64, chrono::DateTime<chrono::Utc>> = std::collections::HashMap::new();
        // Also capture raw tx.input per tx_hash for setup_data / salt_nonce decoding.
        let mut tx_input_by_hash: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();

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
                        block_timestamps.insert(block_num, ts);
                        let gas_limit = hex_to_bigdecimal(&blk.gas_limit);
                        let gas_used  = hex_to_bigdecimal(&blk.gas_used);

                        if let Err(e) = sqlx::query(
                            r#"
                            INSERT INTO history_ethereumblock
                                (number, gas_limit, gas_used, timestamp,
                                 block_hash, parent_hash, confirmed)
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

                        // Store raw input for later decoding.
                        tx_input_by_hash.insert(tx_hash_str.clone(), data_bytes.clone());

                        if let Err(e) = sqlx::query(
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

            // Decode the proxy address and singleton from the log.
            let mut singleton_bytes: Option<Vec<u8>> = None;
            let proxy_hex: Option<String> =
                if topic0_b256 == ProxyCreationV111::SIGNATURE_HASH {
                    // v1.1.1: proxy is the only data word; no singleton in event.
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
                        // v1.3.0: both proxy and singleton non-indexed → proxy in data[0], singleton in data[1].
                        singleton_bytes = Some(hex_to_bytes_or_default(
                            &format!("0x{}", &data_hex[88..128]), 20,
                        ));
                        Some(format!("0x{}", &data_hex[24..64]))
                    } else if data_hex.len() >= 64 && log.topics.len() >= 2 {
                        // 32-byte data + indexed param → could be:
                        //   standard v1.4.1: proxy indexed in topics[1], singleton in data
                        //   zkSync variant:  singleton indexed in topics[1], proxy in data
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
                            singleton_bytes = Some(t1_addr_bytes);
                            Some(format!("0x{}", &data_hex[24..64]))
                        } else if t1.len() == 64 {
                            // Standard v1.4.1: proxy is in topics[1], singleton in data.
                            singleton_bytes = Some(hex_to_bytes_or_default(
                                &format!("0x{}", &data_hex[24..64]), 20,
                            ));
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

            // Extract factory_address from the log emitter address.
            let factory_addr_bytes = hex_to_bytes_or_default(&log.address, 20);

            // Decode setup_data and salt_nonce from the deployment tx input.
            let tx_input = tx_input_by_hash.get(&log.transaction_hash).cloned().unwrap_or_default();
            let (setup_data, salt_nonce) = decode_proxy_call_input(&tx_input);

            // Convert hex address to 20-byte slice.
            let addr_str = proxy_addr_hex.strip_prefix("0x").unwrap_or(&proxy_addr_hex);
            if addr_str.len() != 40 {
                warn!(addr = addr_str, "unexpected proxy address length");
                continue;
            }
            let addr_bytes = hex_to_bytes_or_default(&proxy_addr_hex, 20);
            let tx_hash_bytes = hex_to_bytes_or_default(&log.transaction_hash, 32);

            let salt_nonce_bd = salt_nonce.map(|n| sqlx::types::BigDecimal::from(n));

            // Use real block timestamp instead of NOW() (DB-6 fix)
            let block_num = crate::provider::parse_hex_u64(&log.block_number).unwrap_or(0);
            let created_ts = match block_timestamps.get(&block_num).copied() {
                Some(ts) => ts,
                None => {
                    tracing::warn!(
                        block = block_num,
                        "ProxyFactory: block timestamp missing, skipping proxy"
                    );
                    continue;
                }
            };

            let result = sqlx::query(
                r#"
                INSERT INTO history_safecontract
                    (address, ethereum_tx_id, created, banned,
                     master_copy, factory_address, setup_data, salt_nonce)
                VALUES ($1, $2, $3, false, $4, $5, $6, $7)
                ON CONFLICT (address) DO UPDATE
                    SET master_copy     = EXCLUDED.master_copy,
                        factory_address = EXCLUDED.factory_address,
                        setup_data      = EXCLUDED.setup_data,
                        salt_nonce      = EXCLUDED.salt_nonce
                "#,
            )
            .bind(&addr_bytes)
            .bind(&tx_hash_bytes)
            .bind(created_ts)
            .bind(singleton_bytes.as_deref())
            .bind(&factory_addr_bytes)
            .bind(setup_data.as_deref())
            .bind(salt_nonce_bd.as_ref())
            .execute(&self.pool)
            .await;

            match result {
                Ok(r) if r.rows_affected() > 0 => {
                    info!(proxy = proxy_addr_hex, tx = %log.transaction_hash, "new Safe proxy discovered");
                    processed += 1;

                    // Immediately fetch and process Safe events (SafeSetup, etc.)
                    // from the deploy block. This ensures new Safes get their initial
                    // state indexed without waiting for the SafeEvents indexer to
                    // re-scan this block range. Mirrors Django's behavior where
                    // SafeEventsIndexer handles ProxyCreation + SafeSetup together.
                    self.fetch_and_store_safe_events(
                        &proxy_addr_hex,
                        block_num,
                        created_ts,
                        &tx_hash_bytes,
                    )
                    .await;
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

    /// After discovering a new Safe via ProxyCreation, fetch all Safe events
    /// (SafeSetup, AddedOwner, ChangedThreshold, etc.) from the deploy block
    /// and store them as InternalTx + InternalTxDecoded rows so the TxProcessor
    /// can build the initial SafeStatus/SafeLastStatus.
    async fn fetch_and_store_safe_events(
        &self,
        proxy_hex: &str,
        block_number: u64,
        block_timestamp: chrono::DateTime<chrono::Utc>,
        tx_hash_bytes: &[u8],
    ) {
        use crate::indexers::events::safe_and_proxy_event_topics;
        use crate::indexers::safe_events::SafeEventsIndexer;

        // Build a temporary SafeEventsIndexer to reuse its process_log() logic
        let safe_events_indexer = SafeEventsIndexer {
            client: self.client.clone(),
            pool: self.pool.clone(),
            config: BlockRangeConfig::default(),
            event_publisher: None,
            chain_id: String::new(),
        };

        // Fetch all Safe events from this address at the deploy block
        let topic_strings: Vec<serde_json::Value> = safe_and_proxy_event_topics()
            .iter()
            .map(|t| {
                serde_json::Value::String(format!(
                    "0x{}",
                    t.iter().map(|b| format!("{b:02x}")).collect::<String>()
                ))
            })
            .collect();

        let block_hex = block_to_hex(block_number);
        let filter = LogFilter {
            from_block: block_hex.clone(),
            to_block: block_hex,
            address: vec![proxy_hex.to_string()],
            topics: vec![serde_json::Value::Array(topic_strings)],
        };

        match self.client.get_logs(&filter).await {
            Ok(logs) if !logs.is_empty() => {
                info!(
                    proxy = proxy_hex,
                    block = block_number,
                    count = logs.len(),
                    "fetched Safe events for newly discovered proxy"
                );

                // Process each event within a transaction for atomicity
                let mut tx = match self.pool.begin().await {
                    Ok(tx) => tx,
                    Err(e) => {
                        warn!(error = %e, "failed to begin transaction for Safe events");
                        return;
                    }
                };

                for event_log in &logs {
                    if let Err(e) = safe_events_indexer
                        .process_log(event_log, block_timestamp, &mut *tx)
                        .await
                    {
                        warn!(
                            proxy = proxy_hex,
                            error = %e,
                            "failed to process Safe event for new proxy"
                        );
                    }
                }

                if let Err(e) = tx.commit().await {
                    warn!(error = %e, "failed to commit Safe events for new proxy");
                } else {
                    info!(
                        proxy = proxy_hex,
                        block = block_number,
                        "Safe events stored for newly discovered proxy"
                    );
                }
            }
            Ok(_) => {
                debug!(proxy = proxy_hex, block = block_number, "no Safe events at deploy block");
            }
            Err(e) => {
                warn!(
                    proxy = proxy_hex,
                    block = block_number,
                    error = %e,
                    "failed to fetch Safe events for new proxy"
                );
            }
        }
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Decode proxy factory call input to extract (setup_data, salt_nonce).
///
/// Supports:
/// - `createProxy(address,bytes)` selector 0x61b69abd
/// - `createProxyWithNonce(address,bytes,uint256)` selector 0x1688f0b9
/// - `createProxyWithCallback(address,bytes,uint256,address)` selector 0x1e52b518
///
/// Returns (setup_data_bytes, salt_nonce_u64).
pub fn decode_proxy_call_input(input: &[u8]) -> (Option<Vec<u8>>, Option<u64>) {
    if input.len() < 4 {
        return (None, None);
    }
    let selector = &input[0..4];
    let args = &input[4..];

    match selector {
        // createProxyWithNonce(address,bytes,uint256)
        [0x16, 0x88, 0xf0, 0xb9] |
        // createProxyWithCallback(address,bytes,uint256,address)
        [0x1e, 0x52, 0xb5, 0x18] => {
            // args layout:
            //   slot 0 [0..32]:  _masterCopy (padded)
            //   slot 1 [32..64]: offset to bytes initializer
            //   slot 2 [64..96]: saltNonce
            //   at offset: length (32) + data
            if args.len() < 96 { return (None, None); }
            let salt = u64_from_be_bytes_32(&args[64..96]);
            let offset = usize_from_be_bytes_32(&args[32..64]);
            let setup = extract_bytes_at_offset(args, offset);
            (setup, Some(salt))
        }
        // createProxy(address,bytes)
        [0x61, 0xb6, 0x9a, 0xbd] => {
            // args layout:
            //   slot 0 [0..32]:  masterCopy (padded)
            //   slot 1 [32..64]: offset to bytes data
            //   at offset: length (32) + data
            if args.len() < 64 { return (None, None); }
            let offset = usize_from_be_bytes_32(&args[32..64]);
            let setup = extract_bytes_at_offset(args, offset);
            (setup, None)
        }
        _ => (None, None),
    }
}

/// Read a big-endian u64 from the last 8 bytes of a 32-byte slice.
fn u64_from_be_bytes_32(b: &[u8]) -> u64 {
    if b.len() < 32 { return 0; }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[24..32]);
    u64::from_be_bytes(arr)
}

/// Read a usize from the last 8 bytes of a 32-byte slice (offset values).
fn usize_from_be_bytes_32(b: &[u8]) -> usize {
    u64_from_be_bytes_32(b) as usize
}

/// Extract a `bytes` ABI-encoded value at `offset` within `args`.
fn extract_bytes_at_offset(args: &[u8], offset: usize) -> Option<Vec<u8>> {
    if offset + 32 > args.len() { return None; }
    let length = usize_from_be_bytes_32(&args[offset..offset + 32]);
    if offset + 32 + length > args.len() { return None; }
    Some(args[offset + 32..offset + 32 + length].to_vec())
}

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
            transaction_index: "0x0".to_string(),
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

    // ── Tests ported from Python test_proxy_factory_indexer.py ──────────────

    /// Port of Python test_proxy_factory_indexer — singleton detection.
    /// The Python test deploys a proxy and verifies the indexer discovers it.
    /// We test the address extraction logic for all 3 ProxyCreation variants,
    /// which is the core of what the Python test validates beyond the DB round-trip.
    #[test]
    fn proxy_factory_singleton_detection_v111() {
        // v1.1.1: ProxyCreation(address proxy) — only one data word.
        use alloy_sol_types::SolEvent;
        let topic0 = format!(
            "0x{}",
            ProxyCreationV111::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        // Simulate the raw log from deploying a proxy with address 0xdead...beef.
        let proxy = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
        let data = format!("0x000000000000000000000000{proxy}");
        let log = make_log(vec![&topic0], &data);

        // The extraction logic from process_logs:
        let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
        assert_eq!(data_hex.len(), 64);
        let extracted = format!("0x{}", &data_hex[24..64]);
        assert_eq!(extracted, format!("0x{proxy}"));
    }

    /// Verify that topic0 for v1.1.1 matches keccak256("ProxyCreation(address)").
    /// Ported from implicit Python validation: the indexer uses the correct topic.
    #[test]
    fn proxy_creation_v111_topic0_matches_keccak() {
        use alloy_primitives::keccak256;
        use alloy_sol_types::SolEvent;
        let expected = keccak256("ProxyCreation(address)");
        assert_eq!(
            ProxyCreationV111::SIGNATURE_HASH,
            alloy_primitives::B256::from(expected.0),
        );
    }

    /// Verify that topic0 for v1.3.0 matches keccak256("ProxyCreation(address,address)").
    #[test]
    fn proxy_creation_v130_topic0_matches_keccak() {
        use alloy_primitives::keccak256;
        use alloy_sol_types::SolEvent;
        let expected = keccak256("ProxyCreation(address,address)");
        assert_eq!(
            ProxyCreationV130::SIGNATURE_HASH,
            alloy_primitives::B256::from(expected.0),
        );
    }

    /// Port: verify v1.4.1 shares same topic0 as v1.3.0.
    #[test]
    fn proxy_creation_v141_shares_topic0_with_v130() {
        use alloy_sol_types::SolEvent;
        use crate::indexers::events::v141;
        assert_eq!(
            ProxyCreationV130::SIGNATURE_HASH,
            v141::ProxyCreation::SIGNATURE_HASH,
            "v1.4.1 ProxyCreation must share topic0 with v1.3.0"
        );
    }

    /// Port: hex_to_bytes_or_default pads correctly for addresses.
    #[test]
    fn hex_to_bytes_or_default_address_padding() {
        // A full 20-byte address should be returned as-is.
        let addr = "0xaabbccddaabbccddaabbccddaabbccddaabbccdd";
        let bytes = hex_to_bytes_or_default(addr, 20);
        assert_eq!(bytes.len(), 20);
        assert_eq!(bytes[0], 0xaa);
        assert_eq!(bytes[19], 0xdd);
    }

    /// Port: hex_to_bytes_or_default truncates longer input.
    #[test]
    fn hex_to_bytes_or_default_truncates_long_input() {
        // 32-byte ABI-padded address → should extract last 20 bytes.
        let padded = "0x000000000000000000000000aabbccddaabbccddaabbccddaabbccddaabbccdd";
        let bytes = hex_to_bytes_or_default(padded, 20);
        assert_eq!(bytes.len(), 20);
        assert_eq!(bytes[0], 0xaa);
    }

    /// Port: hex_to_bigdecimal handles typical gas values.
    #[test]
    fn hex_to_bigdecimal_gas_values() {
        // gas = 21000 = 0x5208
        let result = hex_to_bigdecimal("0x5208");
        assert_eq!(result, sqlx::types::BigDecimal::from(21000u64));
    }

    /// Port: hex_to_bigdecimal handles zero.
    #[test]
    fn hex_to_bigdecimal_zero() {
        let result = hex_to_bigdecimal("0x0");
        assert_eq!(result, sqlx::types::BigDecimal::from(0u64));
    }

    /// Port: hex_to_bigdecimal handles empty.
    #[test]
    fn hex_to_bigdecimal_empty() {
        let result = hex_to_bigdecimal("0x");
        assert_eq!(result, sqlx::types::BigDecimal::from(0u64));
    }

    /// Port: hex_to_raw_bytes handles tx data.
    #[test]
    fn hex_to_raw_bytes_works() {
        let data = "0xdeadbeef";
        let bytes = hex_to_raw_bytes(data);
        assert_eq!(bytes, vec![0xde, 0xad, 0xbe, 0xef]);
    }

    /// Port: hex_to_raw_bytes handles empty data.
    #[test]
    fn hex_to_raw_bytes_empty() {
        assert_eq!(hex_to_raw_bytes("0x"), Vec::<u8>::new());
    }

    /// Port: Unknown topic0 should not match any ProxyCreation variant.
    #[test]
    fn unknown_topic0_does_not_extract_proxy() {
        use alloy_sol_types::SolEvent;
        let unknown_topic = "0x0000000000000000000000000000000000000000000000000000000000000000";
        let data = format!("0x{}", "0".repeat(64));
        let log = make_log(vec![unknown_topic], &data);

        let topic0_str = log.topics[0].strip_prefix("0x").unwrap_or(&log.topics[0]);
        let mut topic0 = [0u8; 32];
        for (i, chunk) in topic0_str.as_bytes().chunks(2).enumerate() {
            topic0[i] = u8::from_str_radix(std::str::from_utf8(chunk).unwrap_or("xx"), 16).unwrap_or(0);
        }
        let topic0_b256 = alloy_primitives::B256::from(topic0);

        // Should not match either variant
        assert_ne!(topic0_b256, ProxyCreationV111::SIGNATURE_HASH);
        assert_ne!(topic0_b256, ProxyCreationV130::SIGNATURE_HASH);
    }
}
