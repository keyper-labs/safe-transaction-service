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
    /// topic0 first, then indexed params
    pub topics: Vec<String>,
    /// ABI-encoded non-indexed params, "0x..."
    pub data: String,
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
    async fn call(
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
        let result = self.call("eth_blockNumber", serde_json::json!([])).await?;
        let hex = result
            .as_str()
            .ok_or_else(|| IndexerError::Decode("eth_blockNumber: expected string".into()))?;
        parse_hex_u64(hex)
    }

    /// Fetches matching logs via `eth_getLogs`.
    pub async fn get_logs(&self, filter: &LogFilter) -> Result<Vec<EthLog>, IndexerError> {
        let result = self
            .call("eth_getLogs", serde_json::json!([filter]))
            .await?;
        let logs: Vec<EthLog> = serde_json::from_value(result)?;
        Ok(logs)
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
