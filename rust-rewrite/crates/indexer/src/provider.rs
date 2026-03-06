use std::sync::atomic::{AtomicU64, Ordering};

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

/// Raw JSON-RPC client backed by reqwest.
pub struct RpcClient {
    http: reqwest::Client,
    url: String,
    id: AtomicU64,
}

impl RpcClient {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            url: url.into(),
            id: AtomicU64::new(1),
        }
    }

    /// Send a JSON-RPC request and return the `result` field.
    pub async fn call_raw(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, IndexerError> {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
            "id": self.id.fetch_add(1, Ordering::Relaxed),
        });

        let resp: serde_json::Value = self
            .http
            .post(&self.url)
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
pub fn block_to_hex(n: u64) -> String {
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
}
