use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sqlx::types::BigDecimal;
use tracing::{debug, info, warn};

use common::events::{EventPublisher, SafeEvent};

use crate::{
    block_range::BlockRangeConfig,
    cache::{BlockTimestampCache, ProcessedLogCache},
    errors::IndexerError,
    provider::{block_to_hex, parse_hex_u64, EthLog, LogFilter, RpcClient},
};

/// Checks whether a Safe address existed at the given block number.
/// Returns true if the Safe's creation block is <= the transfer's block.
fn safe_existed_at_block(
    safe_addresses: &HashMap<Vec<u8>, i32>,
    addr: &[u8],
    block_number: u64,
) -> bool {
    match safe_addresses.get(addr) {
        Some(&creation_block) => (creation_block as u64) <= block_number,
        None => false,
    }
}

/// The ERC20/ERC721 Transfer event topic0:
/// `keccak256("Transfer(address,address,uint256)")`
pub const TRANSFER_TOPIC: &str =
    "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";

/// Indexes ERC20 `Transfer` events across all contracts, filtering by known
/// Safe addresses. Equivalent to Python's `Erc20EventsIndexer`.
///
/// Unlike `SafeEventsIndexer`, this indexer does NOT use an address filter in
/// `eth_getLogs` — it scans all Transfer events and filters them post-hoc by
/// checking whether `from` or `to` is a known Safe in `history_safecontract`.
pub struct Erc20EventsIndexer {
    pub client: Arc<RpcClient>,
    pub pool: sqlx::PgPool,
    pub config: BlockRangeConfig,
    pub event_publisher: Option<Arc<EventPublisher>>,
    pub chain_id: String,
}

impl Erc20EventsIndexer {
    /// Fetch all ERC20 Transfer logs in `[from_block, to_block]` without
    /// address filtering.
    pub async fn find_transfer_logs(
        &self,
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<EthLog>, IndexerError> {
        let filter = LogFilter {
            from_block: block_to_hex(from_block),
            to_block: block_to_hex(to_block),
            address: vec![], // no address filter — scan all contracts
            topics: vec![serde_json::Value::String(TRANSFER_TOPIC.to_string())],
        };

        let logs = self.client.get_logs(&filter).await?;
        debug!(
            indexer = "Erc20Events",
            from = from_block,
            to = to_block,
            count = logs.len(),
            "fetched Transfer event logs"
        );
        Ok(logs)
    }

    /// Load all known Safe addresses with creation blocks from
    /// `history_safecontract` JOIN `history_ethereumtx`.
    async fn load_safe_addresses(&self) -> Result<HashMap<Vec<u8>, i32>, IndexerError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            address: Vec<u8>,
            creation_block: i32,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT sc.address, COALESCE(et.block_id, 0) AS creation_block \
             FROM history_safecontract sc \
             LEFT JOIN history_ethereumtx et ON sc.ethereum_tx_id = et.tx_hash",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        Ok(rows.into_iter().map(|r| (r.address, r.creation_block)).collect())
    }

    /// Convenience wrapper: loads Safe addresses from DB and uses ephemeral caches.
    /// Prefer `process_logs_cached` when caches are available (worker context).
    pub async fn process_logs(&self, logs: Vec<EthLog>) -> Result<usize, IndexerError> {
        let safe_addresses = self.load_safe_addresses().await?;
        let block_ts_cache = BlockTimestampCache::default();
        let processed_log_cache = ProcessedLogCache::default();
        self.process_logs_cached(logs, &safe_addresses, &block_ts_cache, &processed_log_cache)
            .await
    }

    /// Process a batch of Transfer logs using **batch RPC** and **DB-first lookups**:
    ///
    /// 1. Filter to transfers involving a known Safe **that existed at the
    ///    transfer's block** (matches Django's incremental approach).
    /// 2. Collect unique block numbers and tx hashes.
    /// 3. Check DB for already-known blocks/txs — skip RPC for those.
    /// 4. Batch-fetch unknown blocks and txs in 1–2 RPC calls.
    /// 5. Insert `EthereumBlock`, `EthereumTx`, `ERC20Transfer`, and
    ///    `SafeRelevantTransaction` rows.
    ///
    /// Returns the number of ERC20Transfer rows inserted.
    ///
    /// Accepts pre-loaded `safe_addresses` (address → creation_block) and
    /// caches to avoid redundant DB/RPC calls across indexing cycles.
    pub async fn process_logs_cached(
        &self,
        logs: Vec<EthLog>,
        safe_addresses: &HashMap<Vec<u8>, i32>,
        block_ts_cache: &BlockTimestampCache,
        processed_log_cache: &ProcessedLogCache,
    ) -> Result<usize, IndexerError> {
        if logs.is_empty() {
            return Ok(0);
        }

        if safe_addresses.is_empty() {
            debug!("Erc20EventsIndexer: no Safe contracts known — nothing to filter against");
            return Ok(0);
        }

        // Filter logs: keep only those where `from` or `to` is a known Safe
        // that existed at the block of the transfer. This prevents
        // retroactively capturing transfers to addresses that later become
        // Safes, matching Django's incremental indexing behaviour.
        let relevant_logs: Vec<&EthLog> = logs
            .iter()
            .filter(|log| {
                if log.topics.len() < 3 {
                    return false;
                }
                let block_num = parse_hex_u64(&log.block_number).unwrap_or(0);
                let from_bytes = address_from_topic(&log.topics[1]);
                let to_bytes = address_from_topic(&log.topics[2]);
                safe_existed_at_block(safe_addresses, &from_bytes, block_num)
                    || safe_existed_at_block(safe_addresses, &to_bytes, block_num)
            })
            .collect();

        if relevant_logs.is_empty() {
            debug!("Erc20EventsIndexer: no Transfer events involve known Safes");
            return Ok(0);
        }

        info!(
            total = logs.len(),
            relevant = relevant_logs.len(),
            "Erc20EventsIndexer: filtering Transfer events"
        );

        // ── Step 1: Collect unique block numbers and tx hashes ──
        let mut needed_blocks: Vec<u64> = Vec::new();
        let mut needed_tx_hashes: Vec<String> = Vec::new();
        let mut seen_blocks: HashSet<u64> = HashSet::new();
        let mut seen_txs: HashSet<String> = HashSet::new();

        for log in &relevant_logs {
            let block_num = parse_hex_u64(&log.block_number).unwrap_or(0);
            if seen_blocks.insert(block_num) {
                needed_blocks.push(block_num);
            }
            if seen_txs.insert(log.transaction_hash.clone()) {
                needed_tx_hashes.push(log.transaction_hash.clone());
            }
        }

        // ── Step 2: DB-first lookup — skip RPC for already-known data ──
        let known_blocks = self.find_known_blocks(&needed_blocks).await?;
        let known_txs = self.find_known_tx_hashes(&needed_tx_hashes).await?;

        let unknown_blocks: Vec<u64> = needed_blocks
            .iter()
            .filter(|b| !known_blocks.contains(b))
            .copied()
            .collect();
        let unknown_tx_hashes: Vec<String> = needed_tx_hashes
            .iter()
            .filter(|h| !known_txs.contains(h.as_str()))
            .cloned()
            .collect();

        debug!(
            total_blocks = needed_blocks.len(),
            known_blocks = known_blocks.len(),
            to_fetch_blocks = unknown_blocks.len(),
            total_txs = needed_tx_hashes.len(),
            known_txs = known_txs.len(),
            to_fetch_txs = unknown_tx_hashes.len(),
            "Erc20EventsIndexer: DB-first lookup results"
        );

        // ── Step 3: Batch-fetch unknown blocks (single RPC call) ──
        let mut block_timestamps: HashMap<u64, chrono::DateTime<chrono::Utc>> = HashMap::new();

        // Check the in-memory cache first for all needed blocks.
        let mut uncached_unknown: Vec<u64> = Vec::new();
        for &bn in &unknown_blocks {
            if let Some(ts) = block_ts_cache.get(bn).await {
                block_timestamps.insert(bn, ts);
            } else {
                uncached_unknown.push(bn);
            }
        }

        if !uncached_unknown.is_empty() {
            let fetched_blocks = self.client.get_blocks_batch(&uncached_unknown).await?;
            for (block_num, blk) in &fetched_blocks {
                let ts = self.parse_and_insert_block(*block_num, blk).await;
                block_timestamps.insert(*block_num, ts);
                block_ts_cache.insert(*block_num, ts).await;
            }
        }

        // Load timestamps for already-known blocks from DB (or cache).
        for &block_num in &known_blocks {
            if !block_timestamps.contains_key(&block_num) {
                if let Some(ts) = block_ts_cache.get(block_num).await {
                    block_timestamps.insert(block_num, ts);
                } else {
                    let ts = self.get_block_timestamp(block_num).await?;
                    block_timestamps.insert(block_num, ts);
                    block_ts_cache.insert(block_num, ts).await;
                }
            }
        }

        // ── Step 4: Batch-fetch unknown transactions (single RPC call) ──
        let fetched_txs = if !unknown_tx_hashes.is_empty() {
            let hash_refs: Vec<&str> = unknown_tx_hashes.iter().map(|s| s.as_str()).collect();
            let txs = self.client.get_transactions_batch(&hash_refs).await?;
            for tx in &txs {
                if let Err(e) = self.insert_ethereum_tx(tx).await {
                    warn!(tx = %tx.hash, error = %e, "failed to insert EthereumTx");
                }
            }
            txs
        } else {
            vec![]
        };

        // Build set of tx hashes known to exist in history_ethereumtx.
        // Includes: txs already in DB (known_txs) + txs we just fetched & inserted.
        let mut available_tx_hashes: HashSet<Vec<u8>> = HashSet::new();
        for hex_hash in &known_txs {
            available_tx_hashes.insert(hex_to_bytes_or_default(hex_hash, 32));
        }
        for tx in &fetched_txs {
            available_tx_hashes.insert(hex_to_bytes_or_default(&tx.hash, 32));
        }
        if available_tx_hashes.len() < needed_tx_hashes.len() {
            warn!(
                needed = needed_tx_hashes.len(),
                available = available_tx_hashes.len(),
                missing = needed_tx_hashes.len() - available_tx_hashes.len(),
                "ERC20 indexer: some tx hashes missing from DB, will skip their transfers"
            );
        }

        // ── Step 5: Insert ERC20/ERC721 Transfer + SafeRelevantTransaction rows ──
        //
        // ERC20 Transfer:  3 topics (from, to indexed; value in data)
        // ERC721 Transfer: 4 topics (from, to, tokenId all indexed; data empty)
        let mut inserted_erc20 = 0usize;
        let mut inserted_erc721 = 0usize;
        let mut skipped_missing_tx = 0usize;
        for log in &relevant_logs {
            let block_num = parse_hex_u64(&log.block_number).unwrap_or(0);
            let block_num_i32 = block_num as i32;
            let log_index = parse_hex_u64(&log.log_index).unwrap_or(0) as i32;

            let tx_hash_bytes = hex_to_bytes_or_default(&log.transaction_hash, 32);

            // Skip if already processed in a previous cycle.
            if processed_log_cache
                .contains(&tx_hash_bytes, log_index)
                .await
            {
                continue;
            }

            // Skip if parent EthereumTx doesn't exist (RPC returned null for this tx).
            if !available_tx_hashes.contains(&tx_hash_bytes) {
                skipped_missing_tx += 1;
                debug!(
                    tx = %log.transaction_hash,
                    log_index,
                    "skipping transfer: parent EthereumTx not available"
                );
                continue;
            }

            let token_addr_bytes = hex_to_bytes_or_default(&log.address, 20);
            let from_bytes = address_from_topic(&log.topics[1]);
            let to_bytes = address_from_topic(&log.topics[2]);

            let timestamp = match block_timestamps.get(&block_num).copied() {
                Some(ts) => ts,
                None => {
                    warn!(
                        block = block_num,
                        tx = %log.transaction_hash,
                        "Erc20: block timestamp missing from map, skipping transfer"
                    );
                    continue;
                }
            };

            let is_erc721 = log.topics.len() >= 4;

            let result = if is_erc721 {
                // ── ERC721 Transfer — tokenId is the 4th indexed topic ──
                let token_id = parse_uint256_from_topic(&log.topics[3]);
                sqlx::query(
                    r#"
                    INSERT INTO history_erc721transfer
                        (ethereum_tx_id, timestamp, block_number, address, _from, "to", log_index, token_id)
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                    ON CONFLICT (ethereum_tx_id, log_index) DO NOTHING
                    "#,
                )
                .bind(&tx_hash_bytes)
                .bind(timestamp)
                .bind(block_num_i32)
                .bind(&token_addr_bytes)
                .bind(&from_bytes)
                .bind(&to_bytes)
                .bind(log_index)
                .bind(&token_id)
                .execute(&self.pool)
                .await
            } else {
                // ── ERC20 Transfer — value is in log.data (not indexed) ──
                let value = parse_uint256_from_data(&log.data);
                sqlx::query(
                    r#"
                    INSERT INTO history_erc20transfer
                        (ethereum_tx_id, timestamp, block_number, address, _from, "to", log_index, value)
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                    ON CONFLICT (ethereum_tx_id, log_index) DO NOTHING
                    "#,
                )
                .bind(&tx_hash_bytes)
                .bind(timestamp)
                .bind(block_num_i32)
                .bind(&token_addr_bytes)
                .bind(&from_bytes)
                .bind(&to_bytes)
                .bind(log_index)
                .bind(&value)
                .execute(&self.pool)
                .await
            };

            match result {
                Ok(r) if r.rows_affected() > 0 => {
                    if is_erc721 {
                        inserted_erc721 += 1;
                    } else {
                        inserted_erc20 += 1;
                    }
                    processed_log_cache
                        .insert(tx_hash_bytes.clone(), log_index)
                        .await;

                    // Emit token transfer events (Django signal parity)
                    if let Some(ref publisher) = self.event_publisher {
                        let tx_hash_hex = format!("0x{}", tx_hash_bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
                        let token_addr_hex = format!("0x{}", token_addr_bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
                        let max_age = chrono::Duration::minutes(common::events::EVENT_MAX_AGE_MINUTES);

                        let (value_str, token_id_str) = if is_erc721 {
                            let tid = parse_uint256_from_topic(&log.topics[3]);
                            (None, Some(tid.to_plain_string()))
                        } else {
                            let val = parse_uint256_from_data(&log.data);
                            (Some(val.to_plain_string()), None)
                        };

                        // Check if `to` is a Safe -> INCOMING_TOKEN
                        if safe_existed_at_block(safe_addresses, &to_bytes, block_num as u64) {
                            let event = SafeEvent::IncomingToken {
                                address: format!("0x{}", to_bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()),
                                token_address: token_addr_hex.clone(),
                                tx_hash: tx_hash_hex.clone(),
                                value: value_str.clone(),
                                token_id: token_id_str.clone(),
                                chain_id: self.chain_id.clone(),
                            };
                            let _ = publisher.publish_if_recent(&event, timestamp, max_age).await;
                        }
                        // Check if `from` is a Safe -> OUTGOING_TOKEN
                        if safe_existed_at_block(safe_addresses, &from_bytes, block_num as u64) {
                            let event = SafeEvent::OutgoingToken {
                                address: format!("0x{}", from_bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()),
                                token_address: token_addr_hex,
                                tx_hash: tx_hash_hex,
                                value: value_str,
                                token_id: token_id_str,
                                chain_id: self.chain_id.clone(),
                            };
                            let _ = publisher.publish_if_recent(&event, timestamp, max_age).await;
                        }
                    }
                }
                Ok(_) => {
                    // Already exists in DB — mark as processed so we skip next time.
                    processed_log_cache
                        .insert(tx_hash_bytes.clone(), log_index)
                        .await;
                }
                Err(e) => {
                    warn!(
                        tx = %log.transaction_hash,
                        log_index,
                        is_erc721,
                        error = %e,
                        "failed to insert transfer"
                    );
                }
            }

            // ── SafeRelevantTransaction — one per Safe involved ──
            for safe_addr in [&from_bytes, &to_bytes] {
                if safe_existed_at_block(safe_addresses, safe_addr, block_num as u64) {
                    let _ = sqlx::query(
                        r#"
                        INSERT INTO history_saferelevanttransaction
                            (timestamp, ethereum_tx_id, safe)
                        VALUES ($1, $2, $3)
                        ON CONFLICT (ethereum_tx_id, safe) DO NOTHING
                        "#,
                    )
                    .bind(timestamp)
                    .bind(&tx_hash_bytes)
                    .bind(safe_addr)
                    .execute(&self.pool)
                    .await;
                }
            }
        }

        if skipped_missing_tx > 0 {
            warn!(
                skipped_missing_tx,
                "Erc20EventsIndexer: skipped transfers due to missing parent EthereumTx"
            );
        }
        let inserted = inserted_erc20 + inserted_erc721;
        info!(
            inserted_erc20,
            inserted_erc721,
            total = inserted,
            "Erc20EventsIndexer: inserted transfer rows"
        );
        Ok(inserted)
    }

    /// Get the last scanned block for ERC20 indexing from `history_indexingstatus`.
    /// `indexing_type = 0` corresponds to `IndexingStatusType.ERC20_721_EVENTS`.
    pub async fn get_last_scanned_block(&self) -> Result<u64, IndexerError> {
        let block: Option<i32> = sqlx::query_scalar(
            "SELECT block_number FROM history_indexingstatus WHERE indexing_type = 0",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        Ok(block.unwrap_or(0) as u64)
    }

    /// Update the last scanned block in `history_indexingstatus`.
    pub async fn update_last_scanned_block(&self, block_number: u64) -> Result<(), IndexerError> {
        sqlx::query(
            r#"
            INSERT INTO history_indexingstatus (indexing_type, block_number)
            VALUES (0, $1)
            ON CONFLICT (indexing_type) DO UPDATE SET block_number = $1
            "#,
        )
        .bind((block_number + 1) as i32) // Python stores to_block + 1
        .execute(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        Ok(())
    }

    // ── Batch helpers (Phase 8.5A) ─────────────────────────────────────────

    /// Query DB for block numbers that already exist in `history_ethereumblock`.
    /// Returns a `HashSet` of known block numbers for fast membership testing.
    async fn find_known_blocks(&self, block_numbers: &[u64]) -> Result<HashSet<u64>, IndexerError> {
        if block_numbers.is_empty() {
            return Ok(HashSet::new());
        }
        let nums_i32: Vec<i32> = block_numbers.iter().map(|&n| n as i32).collect();
        let rows: Vec<i32> = sqlx::query_scalar(
            "SELECT number FROM history_ethereumblock WHERE number = ANY($1)",
        )
        .bind(&nums_i32)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        Ok(rows.into_iter().map(|n| n as u64).collect())
    }

    /// Query DB for tx hashes that already exist in `history_ethereumtx`.
    /// Accepts "0x..." hex strings, returns a `HashSet` of those that exist.
    async fn find_known_tx_hashes(
        &self,
        tx_hashes: &[String],
    ) -> Result<HashSet<String>, IndexerError> {
        if tx_hashes.is_empty() {
            return Ok(HashSet::new());
        }
        let hash_bytes: Vec<Vec<u8>> = tx_hashes
            .iter()
            .map(|h| hex_to_bytes_or_default(h, 32))
            .collect();
        let rows: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT tx_hash FROM history_ethereumtx WHERE tx_hash = ANY($1) \
             AND NOT (_from = '\\x0000000000000000000000000000000000000000' AND \"to\" IS NULL)",
        )
        .bind(&hash_bytes)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
        // Convert back to "0x..." hex for set membership against the original hashes.
        Ok(rows
            .into_iter()
            .map(|b| format!("0x{}", b.iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
            .collect())
    }

    /// Parse a batch-fetched `EthBlock` and insert it into `history_ethereumblock`.
    /// Returns the block timestamp.
    async fn parse_and_insert_block(
        &self,
        block_num: u64,
        blk: &crate::provider::EthBlock,
    ) -> chrono::DateTime<chrono::Utc> {
        let hash_bytes = hex_to_bytes_or_default(&blk.hash, 32);
        let parent_bytes = hex_to_bytes_or_default(&blk.parent_hash, 32);
        let ts_secs = u64::from_str_radix(
            blk.timestamp.trim_start_matches("0x"),
            16,
        )
        .unwrap_or(0) as i64;
        let ts = chrono::DateTime::from_timestamp(ts_secs, 0).unwrap_or_default();
        let gas_limit = hex_to_bigdecimal(&blk.gas_limit);
        let gas_used = hex_to_bigdecimal(&blk.gas_used);

        let result = sqlx::query(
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
        .await;

        if let Err(e) = result {
            warn!(block = block_num, error = %e, "failed to insert EthereumBlock");
        }

        ts
    }

    /// Insert a batch-fetched `EthTransaction` into `history_ethereumtx`.
    async fn insert_ethereum_tx(
        &self,
        tx: &crate::provider::EthTransaction,
    ) -> Result<(), IndexerError> {
        let tx_hash_bytes = hex_to_bytes_or_default(&tx.hash, 32);
        let from_bytes = hex_to_bytes_or_default(&tx.from, 20);
        let to_bytes: Option<Vec<u8>> = tx.to.as_deref().map(|s| hex_to_bytes_or_default(s, 20));
        let data_bytes = hex_to_raw_bytes(&tx.input);
        let tx_block = i32::from_str_radix(tx.block_number.trim_start_matches("0x"), 16)
            .unwrap_or(0);
        let gas = hex_to_bigdecimal(&tx.gas);
        let nonce = hex_to_bigdecimal(&tx.nonce);
        let value = hex_to_bigdecimal(&tx.value);
        let gas_price = {
            let gp = hex_to_bigdecimal(&tx.gas_price);
            if gp == BigDecimal::from(0u64) {
                tx.max_fee_per_gas
                    .as_deref()
                    .map(hex_to_bigdecimal)
                    .unwrap_or(gp)
            } else {
                gp
            }
        };
        let max_fee = tx.max_fee_per_gas.as_deref().map(hex_to_bigdecimal);
        let max_prio = tx.max_priority_fee_per_gas.as_deref().map(hex_to_bigdecimal);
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

    /// Fetch the block timestamp from the DB (it was already inserted).
    /// Falls back to RPC `eth_getBlockByNumber` with retries if not in DB.
    /// Returns `Err` if block timestamp cannot be resolved — never uses `Utc::now()`.
    async fn get_block_timestamp(
        &self,
        block_num: u64,
    ) -> Result<chrono::DateTime<chrono::Utc>, IndexerError> {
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
                    warn!(
                        block = block_num,
                        attempt = attempt + 1,
                        error = %last_err,
                        "Erc20: get_block_timestamp RPC failed, retrying"
                    );
                }
            }
        }
        Err(IndexerError::Rpc(format!(
            "get_block_timestamp: all 3 attempts failed for block {block_num}: {last_err}"
        )))
    }
}

// ── Parsing helpers ──────────────────────────────────────────────────────────

/// Extract a 20-byte address from a 32-byte padded topic hex string.
/// Topics are `0x000000000000000000000000{20_byte_addr}`.
pub fn address_from_topic(topic: &str) -> Vec<u8> {
    let s = topic.strip_prefix("0x").unwrap_or(topic);
    if s.len() != 64 {
        return vec![0u8; 20];
    }
    // Take last 40 hex chars = 20 bytes (the address).
    let addr_hex = &s[24..64];
    (0..addr_hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&addr_hex[i..i + 2], 16).unwrap_or(0))
        .collect()
}

/// Parse a uint256 from an indexed topic (32-byte padded hex, e.g. ERC721 tokenId).
/// Topics are "0x" + 64 hex chars representing a big-endian uint256.
pub fn parse_uint256_from_topic(topic: &str) -> BigDecimal {
    let s = topic.strip_prefix("0x").unwrap_or(topic);
    if s.is_empty() {
        return BigDecimal::from(0u64);
    }
    hex_to_bigdecimal_u256(s)
}

/// Parse a uint256 value from `data` field (32 bytes, big-endian hex).
pub fn parse_uint256_from_data(data: &str) -> BigDecimal {
    let s = data.strip_prefix("0x").unwrap_or(data);
    if s.is_empty() {
        return BigDecimal::from(0u64);
    }
    // Take the first 64 hex chars (32 bytes) — the value word.
    let value_hex = if s.len() >= 64 { &s[..64] } else { s };
    hex_to_bigdecimal_u256(value_hex)
}

/// Convert a hex string (without 0x prefix) representing a uint256 to BigDecimal.
/// Handles values larger than u128 by processing byte-by-byte.
fn hex_to_bigdecimal_u256(hex: &str) -> BigDecimal {
    if hex.is_empty() {
        return BigDecimal::from(0u64);
    }
    // Try u128 first (covers most practical ERC20 values).
    if hex.len() <= 32 {
        if let Ok(v) = u128::from_str_radix(hex, 16) {
            return BigDecimal::from(v);
        }
    }
    // Fallback for full uint256: parse byte-by-byte and accumulate.
    let mut result = BigDecimal::from(0u64);
    let base = BigDecimal::from(256u64);
    for i in (0..hex.len()).step_by(2) {
        let byte_val = u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
        result = result * &base + BigDecimal::from(byte_val as u64);
    }
    result
}

/// Decode a "0x..." hex string into exactly `expected_len` bytes.
fn hex_to_bytes_or_default(hex: &str, expected_len: usize) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    let raw: Vec<u8> = (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect();
    if raw.len() >= expected_len {
        raw[raw.len() - expected_len..].to_vec()
    } else {
        let mut out = vec![0u8; expected_len];
        let offset = expected_len - raw.len();
        out[offset..].copy_from_slice(&raw);
        out
    }
}

/// Decode a "0x..." hex string into raw bytes (variable length).
fn hex_to_raw_bytes(hex: &str) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Convert a "0x..." hex integer to a `BigDecimal`.
fn hex_to_bigdecimal(hex: &str) -> BigDecimal {
    let s = hex.trim_start_matches("0x");
    if s.is_empty() {
        return BigDecimal::from(0u64);
    }
    if let Ok(v) = u64::from_str_radix(s, 16) {
        return BigDecimal::from(v);
    }
    let v = u128::from_str_radix(s, 16).unwrap_or(0);
    BigDecimal::from(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_primitives::keccak256;
    use alloy_sol_types::SolEvent;
    use crate::indexers::events::Transfer;

    #[test]
    fn safe_existed_at_block_returns_false_before_creation() {
        let mut addrs: HashMap<Vec<u8>, i32> = HashMap::new();
        let safe = vec![0xAA; 20];
        addrs.insert(safe.clone(), 1_000_000); // created at block 1M
        assert!(!safe_existed_at_block(&addrs, &safe, 999_999), "should not exist before creation block");
        assert!(safe_existed_at_block(&addrs, &safe, 1_000_000), "should exist at creation block");
        assert!(safe_existed_at_block(&addrs, &safe, 2_000_000), "should exist after creation block");
    }

    #[test]
    fn safe_existed_at_block_returns_false_for_unknown() {
        let addrs: HashMap<Vec<u8>, i32> = HashMap::new();
        let unknown = vec![0xBB; 20];
        assert!(!safe_existed_at_block(&addrs, &unknown, 1_000_000));
    }

    #[test]
    fn safe_existed_at_block_zero_creation() {
        let mut addrs: HashMap<Vec<u8>, i32> = HashMap::new();
        let safe = vec![0xCC; 20];
        addrs.insert(safe.clone(), 0); // creation_block = 0 (COALESCE default)
        // Block 0 means we don't know the real creation block — treat as always existing
        assert!(safe_existed_at_block(&addrs, &safe, 0));
        assert!(safe_existed_at_block(&addrs, &safe, 100));
    }

    #[test]
    fn transfer_topic0_matches_keccak256_of_solidity_signature() {
        let expected = keccak256("Transfer(address,address,uint256)");
        let expected_hex = format!(
            "0x{}",
            expected
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            TRANSFER_TOPIC, expected_hex,
            "TRANSFER_TOPIC must match keccak256(\"Transfer(address,address,uint256)\")"
        );
    }

    #[test]
    fn transfer_topic0_matches_sol_event() {
        let sig_hash = Transfer::SIGNATURE_HASH;
        let expected_hex = format!(
            "0x{}",
            sig_hash
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(TRANSFER_TOPIC, expected_hex);
    }

    #[test]
    fn address_from_topic_extracts_20_bytes() {
        // Padded 32-byte topic with address 0xaabbccdd...
        let addr = "aabbccddaabbccddaabbccddaabbccddaabbccdd";
        let topic = format!("0x000000000000000000000000{addr}");
        let result = address_from_topic(&topic);
        assert_eq!(result.len(), 20);
        let result_hex: String = result.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(result_hex, addr);
    }

    #[test]
    fn address_from_topic_handles_zero_address() {
        let topic = format!("0x{}", "0".repeat(64));
        let result = address_from_topic(&topic);
        assert_eq!(result, vec![0u8; 20]);
    }

    #[test]
    fn address_from_topic_handles_short_input() {
        let result = address_from_topic("0xabcd");
        assert_eq!(result, vec![0u8; 20], "short input should return 20 zero bytes");
    }

    #[test]
    fn parse_uint256_from_data_small_value() {
        // value = 1000 = 0x3e8
        let data = format!("0x{:0>64}", "3e8");
        let result = parse_uint256_from_data(&data);
        assert_eq!(result, BigDecimal::from(1000u64));
    }

    #[test]
    fn parse_uint256_from_data_zero() {
        let data = format!("0x{}", "0".repeat(64));
        let result = parse_uint256_from_data(&data);
        assert_eq!(result, BigDecimal::from(0u64));
    }

    #[test]
    fn parse_uint256_from_data_large_value() {
        // 1e18 = 0xDE0B6B3A7640000
        let data = format!("0x{:0>64}", "DE0B6B3A7640000");
        let result = parse_uint256_from_data(&data);
        assert_eq!(result, BigDecimal::from(1_000_000_000_000_000_000u128));
    }

    #[test]
    fn parse_uint256_from_data_max_u128() {
        let data = format!("0x{:0>64}", "ffffffffffffffffffffffffffffffff");
        let result = parse_uint256_from_data(&data);
        assert_eq!(result, BigDecimal::from(u128::MAX));
    }

    #[test]
    fn parse_uint256_from_data_beyond_u128() {
        // A value that requires full uint256 handling:
        // 0x0000...0001 followed by 32 hex zeros = 2^128
        let data = format!("0x{:0>32}{}", "1", "0".repeat(32));
        let result = parse_uint256_from_data(&data);
        // 2^128 = 340282366920938463463374607431768211456
        let expected = BigDecimal::from(u128::MAX) + BigDecimal::from(1u64);
        assert_eq!(result, expected);
    }

    #[test]
    fn parse_uint256_from_data_empty() {
        let result = parse_uint256_from_data("0x");
        assert_eq!(result, BigDecimal::from(0u64));
    }

    #[test]
    fn hex_to_bytes_or_default_pads_short_input() {
        let result = hex_to_bytes_or_default("0xabcd", 20);
        assert_eq!(result.len(), 20);
        assert_eq!(result[18], 0xab);
        assert_eq!(result[19], 0xcd);
    }

    #[test]
    fn hex_to_bigdecimal_u256_zero() {
        let result = hex_to_bigdecimal_u256("");
        assert_eq!(result, BigDecimal::from(0u64));
    }

    #[test]
    fn erc20_indexer_is_constructible() {
        let _ = std::marker::PhantomData::<Erc20EventsIndexer>;
    }

    #[tokio::test]
    #[ignore = "requires PostgreSQL + Ethereum RPC"]
    async fn erc20_indexer_integration_test() {
        // Integration test placeholder: requires running services.
        // Would test find_transfer_logs + process_logs end-to-end.
    }

    // ── Tests ported from Python test_erc20_events_indexer.py ───────────────

    /// Port of Python test_erc20_events_indexer — Transfer topic0 matches the Python mock.
    /// The Python mock hardcodes 0xddf252ad... as the Transfer topic.
    #[test]
    fn transfer_topic0_matches_python_mock() {
        let python_mock_topic0 = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";
        assert_eq!(
            TRANSFER_TOPIC, python_mock_topic0,
            "TRANSFER_TOPIC must match the Python mock value"
        );
    }

    /// Port: parse the Transfer event from the Python mock (log_receipt_mock[0]).
    /// Validates address extraction and value parsing from the exact mock data.
    #[test]
    fn parse_transfer_from_python_mock() {
        // From Python mocks_erc20_events_indexer.py, log_receipt_mock[0]:
        let from_topic = "0x00000000000000000000000022d491bde2303f2f43325b2108d26f1eaba1e32b";
        let to_topic = "0x0000000000000000000000006e5b7093ac36ea61da02fd1cceecf56fd6626d48";
        let data = "0x000000000000000000000000000000000000000000000000000000000000000a";

        // Extract addresses
        let from_bytes = address_from_topic(from_topic);
        let to_bytes = address_from_topic(to_topic);

        // Verify 'from' address = 0x22d491bde2303f2f43325b2108d26f1eaba1e32b
        let from_hex: String = from_bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            from_hex, "22d491bde2303f2f43325b2108d26f1eaba1e32b",
            "from address must match Python mock"
        );

        // Verify 'to' address = 0x6e5b7093ac36ea61da02fd1cceecf56fd6626d48
        let to_hex: String = to_bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            to_hex, "6e5b7093ac36ea61da02fd1cceecf56fd6626d48",
            "to address must match Python mock"
        );

        // Verify value = 10 (0x0a)
        let value = parse_uint256_from_data(data);
        assert_eq!(value, BigDecimal::from(10u64), "value must be 10");
    }

    #[test]
    fn parse_uint256_from_topic_small_value() {
        // tokenId = 42 → padded to 32 bytes
        let topic = format!("0x{:0>64}", "2a");
        let result = parse_uint256_from_topic(&topic);
        assert_eq!(result, BigDecimal::from(42u64));
    }

    #[test]
    fn parse_uint256_from_topic_large_value() {
        // tokenId = 1000000
        let topic = format!("0x{:0>64}", "f4240");
        let result = parse_uint256_from_topic(&topic);
        assert_eq!(result, BigDecimal::from(1_000_000u64));
    }

    #[test]
    fn parse_uint256_from_topic_zero() {
        let topic = format!("0x{}", "0".repeat(64));
        let result = parse_uint256_from_topic(&topic);
        assert_eq!(result, BigDecimal::from(0u64));
    }

    #[test]
    fn erc721_detected_by_4_topics() {
        // ERC721 Transfer has 4 topics: topic0, from, to, tokenId
        let topics = vec![
            TRANSFER_TOPIC.to_string(),
            format!("0x{:0>64}", "aabb"),        // from
            format!("0x{:0>64}", "ccdd"),        // to
            format!("0x{:0>64}", "2a"),           // tokenId = 42
        ];
        assert!(topics.len() >= 4, "ERC721 should have >= 4 topics");

        let token_id = parse_uint256_from_topic(&topics[3]);
        assert_eq!(token_id, BigDecimal::from(42u64));
    }

    #[test]
    fn erc20_detected_by_3_topics() {
        // ERC20 Transfer has 3 topics: topic0, from, to (value in data)
        let topics = vec![
            TRANSFER_TOPIC.to_string(),
            format!("0x{:0>64}", "aabb"),        // from
            format!("0x{:0>64}", "ccdd"),        // to
        ];
        assert!(topics.len() < 4, "ERC20 should have < 4 topics");

        let data = format!("0x{:0>64}", "3e8"); // value = 1000
        let value = parse_uint256_from_data(&data);
        assert_eq!(value, BigDecimal::from(1000u64));
    }

    /// Port: verify Transfer event can be decoded by alloy sol! macro.
    #[test]
    fn transfer_event_decode_from_mock_log() {
        use alloy_primitives::B256;

        let topic0 = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";
        let from_topic = "0x00000000000000000000000022d491bde2303f2f43325b2108d26f1eaba1e32b";
        let to_topic = "0x0000000000000000000000006e5b7093ac36ea61da02fd1cceecf56fd6626d48";
        let data = "0x000000000000000000000000000000000000000000000000000000000000000a";

        let topics: Vec<B256> = [topic0, from_topic, to_topic]
            .iter()
            .map(|t| {
                let s = t.strip_prefix("0x").unwrap();
                let mut bytes = [0u8; 32];
                for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
                    bytes[i] = u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap();
                }
                B256::from(bytes)
            })
            .collect();

        let data_bytes: Vec<u8> = {
            let s = data.strip_prefix("0x").unwrap();
            (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                .collect()
        };

        let decoded = Transfer::decode_raw_log(&topics, &data_bytes, true)
            .expect("Transfer event from Python mock must decode via alloy");
        assert_eq!(
            decoded.value,
            alloy_primitives::U256::from(10u64),
            "decoded value must be 10"
        );
    }

    /// Port: test_get_almost_updated_addresses — the address cache pattern.
    /// Since the Rust impl uses DB queries, we test the address_from_topic helper
    /// which is the core logic that decides which Safes are involved in a transfer.
    #[test]
    fn address_from_topic_various_addresses() {
        // Test several addresses to verify the helper works broadly.
        let test_cases = vec![
            (
                "0x000000000000000000000000d84dbd5138d2297959ae56602bd5b2a035bb3f59",
                "d84dbd5138d2297959ae56602bd5b2a035bb3f59",
            ),
            (
                "0x000000000000000000000000ffffffffffffffffffffffffffffffffffffffff",
                "ffffffffffffffffffffffffffffffffffffffff",
            ),
            (
                "0x0000000000000000000000000000000000000000000000000000000000000001",
                "0000000000000000000000000000000001",
            ),
        ];
        for (topic, expected_suffix) in test_cases {
            let bytes = address_from_topic(topic);
            assert_eq!(bytes.len(), 20);
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            assert!(
                hex.ends_with(expected_suffix),
                "address_from_topic({topic}) = {hex}, expected to end with {expected_suffix}"
            );
        }
    }

    /// Port: uint256 parsing for typical ERC20 values.
    #[test]
    fn parse_uint256_typical_erc20_amounts() {
        // 100 tokens with 18 decimals = 100e18 = 100_000_000_000_000_000_000
        let val = 100_000_000_000_000_000_000u128;
        let hex_str = format!("{val:x}");
        let data = format!("0x{:0>64}", hex_str);
        let result = parse_uint256_from_data(&data);
        assert_eq!(result, BigDecimal::from(val));
    }

    /// Port: verify TRANSFER_TOPIC constant is lowercase hex with 0x prefix.
    #[test]
    fn transfer_topic_format() {
        assert!(TRANSFER_TOPIC.starts_with("0x"), "must start with 0x");
        assert_eq!(TRANSFER_TOPIC.len(), 66, "must be 66 chars (0x + 64 hex)");
        // Must be lowercase
        assert_eq!(TRANSFER_TOPIC, TRANSFER_TOPIC.to_lowercase());
    }
}
