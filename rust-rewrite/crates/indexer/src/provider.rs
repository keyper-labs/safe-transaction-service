use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::Semaphore;

use crate::errors::IndexerError;

/// Mirrors the `eth_getLogs` filter parameter.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LogFilter {
    #[serde(rename = "fromBlock")]
    pub from_block: String,
    #[serde(rename = "toBlock")]
    pub to_block: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub address: Vec<String>,
    pub topics: Vec<serde_json::Value>,
}

/// Minimal Ethereum log from `eth_getLogs`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct EthLog {
    /// "0x..." Safe / contract address
    pub address: String,
    #[serde(rename = "transactionHash")]
    pub transaction_hash: String,
    #[serde(rename = "blockNumber")]
    pub block_number: String,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "logIndex")]
    pub log_index: String,
    #[serde(rename = "transactionIndex", default)]
    pub transaction_index: String,
    /// topic0 first, then indexed params
    pub topics: Vec<String>,
    /// ABI-encoded non-indexed params, "0x..."
    pub data: String,
}

/// Block header data from `eth_getBlockByNumber`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct EthBlock {
    pub number: String,
    pub hash: String,
    #[serde(rename = "parentHash")]
    pub parent_hash: String,
    #[serde(rename = "gasLimit")]
    pub gas_limit: String,
    #[serde(rename = "gasUsed")]
    pub gas_used: String,
    /// Unix timestamp (hex).
    pub timestamp: String,
}

/// Transaction data from `eth_getTransactionByHash`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct EthTransaction {
    pub hash: String,
    #[serde(rename = "blockNumber")]
    pub block_number: String,
    pub from: String,
    pub gas: String,
    /// `0x0` for EIP-1559 txs; use `max_fee_per_gas` there.
    #[serde(rename = "gasPrice", default)]
    pub gas_price: String,
    #[serde(rename = "maxFeePerGas")]
    pub max_fee_per_gas: Option<String>,
    #[serde(rename = "maxPriorityFeePerGas")]
    pub max_priority_fee_per_gas: Option<String>,
    pub nonce: String,
    /// `None` for contract-creation txs.
    pub to: Option<String>,
    pub value: String,
    pub input: String,
    #[serde(rename = "type", default)]
    pub tx_type: String,
    #[serde(rename = "transactionIndex", default)]
    pub transaction_index: String,
}

/// Transaction receipt from `eth_getTransactionReceipt`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct EthTransactionReceipt {
    #[serde(rename = "transactionHash")]
    pub transaction_hash: String,
    #[serde(rename = "transactionIndex", default)]
    pub transaction_index: String,
    #[serde(rename = "blockNumber")]
    pub block_number: String,
    #[serde(rename = "gasUsed")]
    pub gas_used: String,
    /// EIP-1559 effective gas price; may be absent on pre-EIP-1559 chains.
    #[serde(rename = "effectiveGasPrice", default)]
    pub effective_gas_price: Option<String>,
    /// `"0x1"` for success, `"0x0"` for revert. `None` for pre-Byzantium.
    #[serde(default)]
    pub status: Option<String>,
    /// Full receipt logs array.
    #[serde(default)]
    pub logs: Vec<serde_json::Value>,
}

/// Filter parameters for `trace_filter` RPC method.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TraceFilter {
    #[serde(rename = "fromBlock")]
    pub from_block: String,
    #[serde(rename = "toBlock")]
    pub to_block: String,
    #[serde(rename = "toAddress", skip_serializing_if = "Vec::is_empty")]
    pub to_address: Vec<String>,
}

/// A single trace from `trace_filter` or `trace_transaction` response.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct FilterTrace {
    /// The action object containing from/to/value/gas/input/callType etc.
    pub action: serde_json::Value,
    /// The result object (gasUsed, output, address, code).
    pub result: Option<serde_json::Value>,
    #[serde(rename = "blockNumber")]
    pub block_number: Option<u64>,
    #[serde(rename = "blockHash")]
    pub block_hash: Option<String>,
    #[serde(rename = "transactionHash")]
    pub transaction_hash: Option<String>,
    #[serde(rename = "transactionPosition")]
    pub transaction_position: Option<u64>,
    #[serde(rename = "traceAddress")]
    pub trace_address: Vec<u64>,
    #[serde(rename = "type")]
    pub trace_type: String,
    pub error: Option<String>,
    #[serde(rename = "subtraces", default)]
    pub subtraces: u64,
}

/// Raw JSON-RPC client backed by reqwest with optional multi-endpoint
/// round-robin for load balancing across RPC providers.
///
/// When constructed with [`RpcClient::new`], uses a single endpoint.
/// When constructed with [`RpcClient::new_multi`], round-robins requests
/// across multiple endpoints for higher aggregate throughput.
pub struct RpcClient {
    http: reqwest::Client,
    /// One or more RPC endpoint URLs. Requests are distributed round-robin.
    urls: Vec<String>,
    id: AtomicU64,
}

impl Clone for RpcClient {
    fn clone(&self) -> Self {
        Self {
            http: self.http.clone(),
            urls: self.urls.clone(),
            id: AtomicU64::new(self.id.load(Ordering::Relaxed)),
        }
    }
}

impl RpcClient {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            urls: vec![url.into()],
            id: AtomicU64::new(1),
        }
    }

    /// Create a client with multiple RPC endpoints for round-robin load balancing.
    ///
    /// Each `call_raw` picks the next URL in rotation using an atomic counter.
    /// This distributes `eth_getLogs` and other heavy calls across providers,
    /// effectively multiplying available RPC throughput for sharded indexing.
    pub fn new_multi(urls: Vec<String>) -> Self {
        assert!(!urls.is_empty(), "at least one RPC URL is required");
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            urls,
            id: AtomicU64::new(1),
        }
    }

    /// Returns the number of RPC endpoints configured.
    pub fn endpoint_count(&self) -> usize {
        self.urls.len()
    }

    /// Pick the next URL via round-robin.
    #[cfg(test)]
    fn next_url(&self) -> &str {
        let idx = self.id.load(Ordering::Relaxed) as usize % self.urls.len();
        &self.urls[idx]
    }

    /// Send a JSON-RPC request and return the `result` field.
    pub async fn call_raw(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, IndexerError> {
        let id = self.id.fetch_add(1, Ordering::Relaxed);
        let url = &self.urls[id as usize % self.urls.len()];
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
            "id": id,
        });

        let resp: serde_json::Value = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await?
            .json()
            .await?;

        if let Some(err) = resp.get("error") {
            return Err(IndexerError::Rpc(err.to_string()));
        }

        Ok(resp["result"].clone())
    }

    /// Returns the current head block number via `eth_blockNumber`.
    pub async fn block_number(&self) -> Result<u64, IndexerError> {
        let result = self.call_raw("eth_blockNumber", serde_json::json!([])).await?;
        let hex = result
            .as_str()
            .ok_or_else(|| IndexerError::Decode("eth_blockNumber: expected string".into()))?;
        parse_hex_u64(hex)
    }

    /// Fetches matching logs via `eth_getLogs`.
    pub async fn get_logs(&self, filter: &LogFilter) -> Result<Vec<EthLog>, IndexerError> {
        let result = self
            .call_raw("eth_getLogs", serde_json::json!([filter]))
            .await?;
        let logs: Vec<EthLog> = serde_json::from_value(result)?;
        Ok(logs)
    }

    /// Fetch logs for a large address set by splitting into chunks and making
    /// concurrent requests with bounded parallelism.
    ///
    /// When `addresses.len() <= chunk_size`, makes a single request.
    /// Otherwise splits into chunks and runs up to `max_concurrent` requests in parallel.
    pub async fn get_logs_chunked(
        &self,
        from_block: &str,
        to_block: &str,
        topics: &[serde_json::Value],
        addresses: &[String],
        chunk_size: usize,
        max_concurrent: usize,
    ) -> Result<Vec<EthLog>, IndexerError> {
        // Single chunk — no concurrency needed
        if addresses.len() <= chunk_size {
            let filter = LogFilter {
                from_block: from_block.to_string(),
                to_block: to_block.to_string(),
                address: addresses.to_vec(),
                topics: topics.to_vec(),
            };
            return self.get_logs(&filter).await;
        }

        // Multiple chunks — concurrent requests
        let semaphore = Arc::new(Semaphore::new(max_concurrent));
        let mut join_set = tokio::task::JoinSet::new();

        for chunk in addresses.chunks(chunk_size) {
            let client = self.clone();
            let sem = Arc::clone(&semaphore);
            let filter = LogFilter {
                from_block: from_block.to_string(),
                to_block: to_block.to_string(),
                address: chunk.to_vec(),
                topics: topics.to_vec(),
            };

            join_set.spawn(async move {
                let _permit = sem.acquire().await.unwrap();
                client.get_logs(&filter).await
            });
        }

        let mut all_logs = Vec::new();
        while let Some(result) = join_set.join_next().await {
            match result {
                Ok(Ok(logs)) => all_logs.extend(logs),
                Ok(Err(e)) => return Err(e),
                Err(e) => return Err(IndexerError::Rpc(format!("task join error: {e}"))),
            }
        }

        Ok(all_logs)
    }

    /// Fetches a block by number via `eth_getBlockByNumber` (header only, no txs).
    pub async fn get_block_by_number(&self, block_number: u64) -> Result<EthBlock, IndexerError> {
        let result = self
            .call_raw(
                "eth_getBlockByNumber",
                serde_json::json!([block_to_hex(block_number), false]),
            )
            .await?;
        if result.is_null() {
            return Err(IndexerError::Decode(format!(
                "block {block_number} not found"
            )));
        }
        serde_json::from_value(result).map_err(|e| IndexerError::Decode(e.to_string()))
    }

    /// Fetches a transaction by hash via `eth_getTransactionByHash`.
    pub async fn get_transaction_by_hash(
        &self,
        tx_hash: &str,
    ) -> Result<EthTransaction, IndexerError> {
        let result = self
            .call_raw(
                "eth_getTransactionByHash",
                serde_json::json!([tx_hash]),
            )
            .await?;
        if result.is_null() {
            return Err(IndexerError::Decode(format!(
                "transaction {tx_hash} not found"
            )));
        }
        serde_json::from_value(result).map_err(|e| IndexerError::Decode(e.to_string()))
    }

    /// Fetches a transaction receipt by hash via `eth_getTransactionReceipt`.
    pub async fn get_transaction_receipt(
        &self,
        tx_hash: &str,
    ) -> Result<EthTransactionReceipt, IndexerError> {
        let result = self
            .call_raw(
                "eth_getTransactionReceipt",
                serde_json::json!([tx_hash]),
            )
            .await?;
        if result.is_null() {
            return Err(IndexerError::Decode(format!(
                "receipt for {tx_hash} not found"
            )));
        }
        serde_json::from_value(result).map_err(|e| IndexerError::Decode(e.to_string()))
    }

    /// Fetches traces matching a filter via `trace_filter`.
    /// Used for L1/tracing mode to find internal transactions to monitored addresses.
    pub async fn trace_filter(
        &self,
        from_block: u64,
        to_block: u64,
        to_address: &[String],
    ) -> Result<Vec<FilterTrace>, IndexerError> {
        let filter = TraceFilter {
            from_block: block_to_hex(from_block),
            to_block: block_to_hex(to_block),
            to_address: to_address.to_vec(),
        };
        let result = self
            .call_raw("trace_filter", serde_json::json!([filter]))
            .await?;
        if result.is_null() {
            return Ok(vec![]);
        }
        let traces: Vec<FilterTrace> = serde_json::from_value(result)?;
        Ok(traces)
    }

    /// Fetches all traces for a single transaction via `trace_transaction`.
    pub async fn trace_transaction(
        &self,
        tx_hash: &str,
    ) -> Result<Vec<FilterTrace>, IndexerError> {
        let result = self
            .call_raw("trace_transaction", serde_json::json!([tx_hash]))
            .await?;
        if result.is_null() {
            return Ok(vec![]);
        }
        let traces: Vec<FilterTrace> = serde_json::from_value(result)?;
        Ok(traces)
    }

    /// Maximum items per sub-batch sent to a single RPC endpoint.
    ///
    /// QuickNode enforces 50 req/sec. Each item inside a JSON-RPC batch counts
    /// as a separate request against the rate limit. Keeping sub-batches at 40
    /// leaves headroom for eth_getLogs and other concurrent calls.
    const MAX_SUB_BATCH: usize = 40;

    /// Delay between sub-batches to avoid rate-limit bursts (ms).
    const SUB_BATCH_DELAY_MS: u64 = 100;

    /// Send a JSON-RPC **batch** request (multiple calls in a single HTTP POST).
    ///
    /// Large batches are automatically split into sub-batches of
    /// [`MAX_SUB_BATCH`] items, each sent to a different endpoint via
    /// round-robin, with a small delay between sub-batches to stay under
    /// RPC provider rate limits.
    ///
    /// Returns results in the same order as the input calls.
    /// Individual call errors are returned as `serde_json::Value::Null` in the
    /// results vector rather than failing the entire batch.
    pub async fn call_raw_batch(
        &self,
        calls: &[(&str, serde_json::Value)],
    ) -> Result<Vec<serde_json::Value>, IndexerError> {
        if calls.is_empty() {
            return Ok(vec![]);
        }

        // Build array of JSON-RPC request objects.
        let batch: Vec<serde_json::Value> = calls
            .iter()
            .map(|(method, params)| {
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": method,
                    "params": params,
                    "id": self.id.fetch_add(1, Ordering::Relaxed),
                })
            })
            .collect();

        // Split into sub-batches to respect per-endpoint rate limits.
        let mut by_id: std::collections::HashMap<u64, serde_json::Value> =
            std::collections::HashMap::with_capacity(batch.len());

        for (chunk_idx, chunk) in batch.chunks(Self::MAX_SUB_BATCH).enumerate() {
            // Small delay between sub-batches (skip for the first one).
            if chunk_idx > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(Self::SUB_BATCH_DELAY_MS))
                    .await;
            }

            // Round-robin: each sub-batch goes to a different endpoint.
            let url_idx = self.id.fetch_add(0, Ordering::Relaxed) as usize + chunk_idx;
            let url = &self.urls[url_idx % self.urls.len()];

            let resp: serde_json::Value = self
                .http
                .post(url)
                .json(&chunk)
                .send()
                .await?
                .json()
                .await?;

            let arr = match resp.as_array() {
                Some(a) => a,
                None => {
                    // Entire sub-batch failed (rate limited so hard the response
                    // isn't even valid JSON-RPC). Treat all items as null.
                    tracing::warn!(
                        chunk_idx,
                        chunk_size = chunk.len(),
                        url,
                        "batch RPC: sub-batch response is not an array, treating all as null"
                    );
                    for item in chunk {
                        if let Some(id) = item.get("id").and_then(|v| v.as_u64()) {
                            by_id.insert(id, serde_json::Value::Null);
                        }
                    }
                    continue;
                }
            };

            for item in arr {
                if let Some(id) = item.get("id").and_then(|v| v.as_u64()) {
                    if item.get("error").is_some() {
                        let error_msg = item
                            .get("error")
                            .and_then(|e| e.get("message"))
                            .and_then(|m| m.as_str())
                            .unwrap_or("unknown");
                        tracing::debug!(
                            id,
                            error = error_msg,
                            "batch RPC: individual call returned error, treating as null"
                        );
                        by_id.insert(id, serde_json::Value::Null);
                    } else {
                        by_id.insert(id, item["result"].clone());
                    }
                }
            }
        }

        // Reconstruct the original order using the batch request IDs.
        let results: Vec<serde_json::Value> = batch
            .iter()
            .map(|req| {
                let id = req["id"].as_u64().unwrap_or(0);
                by_id.remove(&id).unwrap_or(serde_json::Value::Null)
            })
            .collect();

        Ok(results)
    }

    /// Fetch multiple blocks in a single batch RPC call.
    ///
    /// Returns results in the same order as `block_numbers`.
    /// Missing/errored blocks are silently skipped (returned as `None`).
    pub async fn get_blocks_batch(
        &self,
        block_numbers: &[u64],
    ) -> Result<Vec<(u64, EthBlock)>, IndexerError> {
        if block_numbers.is_empty() {
            return Ok(vec![]);
        }

        let calls: Vec<(&str, serde_json::Value)> = block_numbers
            .iter()
            .map(|&n| {
                (
                    "eth_getBlockByNumber",
                    serde_json::json!([block_to_hex(n), false]),
                )
            })
            .collect();

        let results = self.call_raw_batch(&calls).await?;

        let mut blocks = Vec::with_capacity(results.len());
        for (i, result) in results.into_iter().enumerate() {
            if result.is_null() {
                continue;
            }
            match serde_json::from_value::<EthBlock>(result) {
                Ok(block) => blocks.push((block_numbers[i], block)),
                Err(e) => {
                    tracing::warn!(
                        block = block_numbers[i],
                        error = %e,
                        "batch: failed to parse block"
                    );
                }
            }
        }

        Ok(blocks)
    }

    /// Fetch multiple transactions in a single batch RPC call.
    ///
    /// Returns successfully parsed transactions. Missing/errored txs are skipped.
    pub async fn get_transactions_batch(
        &self,
        tx_hashes: &[&str],
    ) -> Result<Vec<EthTransaction>, IndexerError> {
        if tx_hashes.is_empty() {
            return Ok(vec![]);
        }

        let calls: Vec<(&str, serde_json::Value)> = tx_hashes
            .iter()
            .map(|hash| {
                (
                    "eth_getTransactionByHash",
                    serde_json::json!([hash]),
                )
            })
            .collect();

        let results = self.call_raw_batch(&calls).await?;

        let mut txs = Vec::with_capacity(results.len());
        let mut skipped = 0usize;
        for (i, result) in results.into_iter().enumerate() {
            if result.is_null() {
                skipped += 1;
                tracing::debug!(tx = tx_hashes[i], "batch: tx returned null, skipping");
                continue;
            }
            match serde_json::from_value::<EthTransaction>(result) {
                Ok(tx) => txs.push(tx),
                Err(e) => {
                    skipped += 1;
                    tracing::warn!(
                        tx = tx_hashes[i],
                        error = %e,
                        "batch: failed to parse transaction"
                    );
                }
            }
        }

        if skipped > 0 {
            tracing::warn!(
                requested = tx_hashes.len(),
                fetched = txs.len(),
                skipped,
                "get_transactions_batch: some txs returned null from RPC"
            );
        }

        Ok(txs)
    }

    /// Fetch multiple transaction receipts in a single batch RPC call.
    ///
    /// Returns successfully parsed receipts. Missing/errored receipts are skipped.
    pub async fn get_transaction_receipts_batch(
        &self,
        tx_hashes: &[&str],
    ) -> Result<Vec<EthTransactionReceipt>, IndexerError> {
        if tx_hashes.is_empty() {
            return Ok(vec![]);
        }

        let calls: Vec<(&str, serde_json::Value)> = tx_hashes
            .iter()
            .map(|hash| {
                (
                    "eth_getTransactionReceipt",
                    serde_json::json!([hash]),
                )
            })
            .collect();

        let results = self.call_raw_batch(&calls).await?;

        let mut receipts = Vec::with_capacity(results.len());
        let mut skipped = 0usize;
        for (i, result) in results.into_iter().enumerate() {
            if result.is_null() {
                skipped += 1;
                tracing::debug!(tx = tx_hashes[i], "batch: receipt returned null, skipping");
                continue;
            }
            match serde_json::from_value::<EthTransactionReceipt>(result) {
                Ok(receipt) => receipts.push(receipt),
                Err(e) => {
                    skipped += 1;
                    tracing::warn!(
                        tx = tx_hashes[i],
                        error = %e,
                        "batch: failed to parse transaction receipt"
                    );
                }
            }
        }

        if skipped > 0 {
            tracing::warn!(
                requested = tx_hashes.len(),
                fetched = receipts.len(),
                skipped,
                "get_transaction_receipts_batch: some receipts returned null from RPC"
            );
        }

        Ok(receipts)
    }

    /// Returns the client version string via `web3_clientVersion`.
    pub async fn client_version(&self) -> Result<String, IndexerError> {
        let result = self.call_raw("web3_clientVersion", serde_json::json!([])).await?;
        result
            .as_str()
            .map(String::from)
            .ok_or_else(|| IndexerError::Decode("web3_clientVersion: expected string".into()))
    }

    /// Returns the syncing status via `eth_syncing`.
    ///
    /// Returns `false` if the node is not syncing, or the syncing progress
    /// object as a JSON value if it is.
    pub async fn syncing(&self) -> Result<serde_json::Value, IndexerError> {
        self.call_raw("eth_syncing", serde_json::json!([])).await
    }

    /// Returns the chain ID via `eth_chainId`.
    pub async fn chain_id(&self) -> Result<u64, IndexerError> {
        let result = self.call_raw("eth_chainId", serde_json::json!([])).await?;
        let hex = result
            .as_str()
            .ok_or_else(|| IndexerError::Decode("eth_chainId: expected string".into()))?;
        parse_hex_u64(hex)
    }

    /// Read a storage slot from a contract.
    /// Returns the 32-byte hex value, e.g. "0x0000...0000abcdef...".
    pub async fn get_storage_at(
        &self,
        address: &str,
        slot: &str,
    ) -> Result<String, IndexerError> {
        let result = self
            .call_raw(
                "eth_getStorageAt",
                serde_json::json!([address, slot, "latest"]),
            )
            .await?;
        result
            .as_str()
            .map(String::from)
            .ok_or_else(|| IndexerError::Decode("eth_getStorageAt returned non-string".into()))
    }
}

/// Parse a hex string like "0x1a" into a u64.
pub fn parse_hex_u64(s: &str) -> Result<u64, IndexerError> {
    u64::from_str_radix(s.trim_start_matches("0x"), 16)
        .map_err(|e| IndexerError::Decode(e.to_string()))
}

/// Format a u64 block number as a "0x..." hex string for JSON-RPC filters.
pub(crate) fn block_to_hex(n: u64) -> String {
    format!("0x{n:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_u64_works() {
        assert_eq!(parse_hex_u64("0x1a").unwrap(), 26);
        assert_eq!(parse_hex_u64("0x0").unwrap(), 0);
        assert_eq!(parse_hex_u64("0xffffffffffffffff").unwrap(), u64::MAX);
    }

    #[test]
    fn block_to_hex_works() {
        assert_eq!(block_to_hex(0), "0x0");
        assert_eq!(block_to_hex(255), "0xff");
        assert_eq!(block_to_hex(256), "0x100");
    }

    #[test]
    fn log_filter_serializes_without_empty_address() {
        let f = LogFilter {
            from_block: "0x0".into(),
            to_block: "0xff".into(),
            address: vec![],
            topics: vec![],
        };
        let s = serde_json::to_string(&f).unwrap();
        assert!(!s.contains("\"address\""));
    }

    #[test]
    fn log_filter_serializes_with_address() {
        let f = LogFilter {
            from_block: "0x0".into(),
            to_block: "0xff".into(),
            address: vec!["0xabc".into()],
            topics: vec![],
        };
        let s = serde_json::to_string(&f).unwrap();
        assert!(s.contains("\"address\""));
    }

    #[test]
    fn trace_filter_serializes_correctly() {
        let f = TraceFilter {
            from_block: "0x100".into(),
            to_block: "0x200".into(),
            to_address: vec!["0xabc".into(), "0xdef".into()],
        };
        let s = serde_json::to_string(&f).unwrap();
        assert!(s.contains("\"fromBlock\""));
        assert!(s.contains("\"toBlock\""));
        assert!(s.contains("\"toAddress\""));
    }

    #[test]
    fn trace_filter_omits_empty_to_address() {
        let f = TraceFilter {
            from_block: "0x0".into(),
            to_block: "0xff".into(),
            to_address: vec![],
        };
        let s = serde_json::to_string(&f).unwrap();
        assert!(!s.contains("\"toAddress\""));
    }

    #[test]
    fn filter_trace_deserializes() {
        let json = serde_json::json!({
            "action": {
                "callType": "call",
                "from": "0x1111111111111111111111111111111111111111",
                "to": "0x2222222222222222222222222222222222222222",
                "gas": "0x5208",
                "input": "0x6a761202",
                "value": "0x0"
            },
            "result": {
                "gasUsed": "0x1000",
                "output": "0x"
            },
            "blockNumber": 12345,
            "blockHash": "0xaaaa",
            "transactionHash": "0xbbbb",
            "transactionPosition": 3,
            "traceAddress": [0, 1],
            "type": "call",
            "subtraces": 2
        });
        let trace: FilterTrace = serde_json::from_value(json).unwrap();
        assert_eq!(trace.block_number, Some(12345));
        assert_eq!(trace.trace_type, "call");
        assert_eq!(trace.trace_address, vec![0, 1]);
        assert!(trace.error.is_none());
        assert_eq!(trace.subtraces, 2);
    }

    #[test]
    fn rpc_client_is_clone() {
        let client = RpcClient::new("http://localhost:8545");
        let cloned = client.clone();
        assert_eq!(cloned.urls, vec!["http://localhost:8545".to_string()]);
    }

    #[test]
    fn rpc_client_multi_endpoint() {
        let client = RpcClient::new_multi(vec![
            "http://rpc1.example.com".to_string(),
            "http://rpc2.example.com".to_string(),
        ]);
        assert_eq!(client.endpoint_count(), 2);
        // Round-robin: consecutive calls go to different endpoints
        let url1 = client.next_url().to_string();
        client.id.fetch_add(1, Ordering::Relaxed);
        let url2 = client.next_url().to_string();
        assert_ne!(url1, url2);
    }

    #[test]
    fn eth_transaction_receipt_deserializes() {
        let json = serde_json::json!({
            "transactionHash": "0xabcd",
            "transactionIndex": "0x0",
            "blockNumber": "0x10",
            "gasUsed": "0x5208",
            "effectiveGasPrice": "0x3b9aca00",
            "status": "0x1",
            "logs": [
                {"logIndex": "0x0", "data": "0x"}
            ]
        });
        let receipt: EthTransactionReceipt = serde_json::from_value(json).unwrap();
        assert_eq!(receipt.transaction_hash, "0xabcd");
        assert_eq!(receipt.block_number, "0x10");
        assert_eq!(receipt.gas_used, "0x5208");
        assert_eq!(receipt.effective_gas_price, Some("0x3b9aca00".to_string()));
        assert_eq!(receipt.status, Some("0x1".to_string()));
        assert_eq!(receipt.logs.len(), 1);
    }

    #[test]
    fn eth_transaction_receipt_deserializes_minimal() {
        // Pre-EIP-1559 receipt without effectiveGasPrice or status
        let json = serde_json::json!({
            "transactionHash": "0x1234",
            "blockNumber": "0xff",
            "gasUsed": "0x100"
        });
        let receipt: EthTransactionReceipt = serde_json::from_value(json).unwrap();
        assert_eq!(receipt.transaction_hash, "0x1234");
        assert_eq!(receipt.transaction_index, ""); // default
        assert!(receipt.effective_gas_price.is_none());
        assert!(receipt.status.is_none());
        assert!(receipt.logs.is_empty());
    }

    #[test]
    fn filter_trace_deserializes_with_error() {
        let json = serde_json::json!({
            "action": {
                "callType": "call",
                "from": "0x1111111111111111111111111111111111111111",
                "to": "0x2222222222222222222222222222222222222222",
                "gas": "0x5208",
                "input": "0x",
                "value": "0x0"
            },
            "result": null,
            "blockNumber": 100,
            "transactionHash": "0xcccc",
            "traceAddress": [],
            "type": "call",
            "error": "Reverted",
            "subtraces": 0
        });
        let trace: FilterTrace = serde_json::from_value(json).unwrap();
        assert_eq!(trace.error, Some("Reverted".to_string()));
        assert!(trace.result.is_none());
    }
}
