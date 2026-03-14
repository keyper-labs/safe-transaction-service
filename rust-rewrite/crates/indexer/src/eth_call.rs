use std::sync::Arc;

use bigdecimal::BigDecimal;

use crate::errors::IndexerError;
use crate::provider::RpcClient;

/// ERC-20 function selectors (first 4 bytes of keccak256 of the signature).
const SELECTOR_NAME: &[u8; 4] = b"\x06\xfd\xde\x03";
const SELECTOR_SYMBOL: &[u8; 4] = b"\x95\xd8\x9b\x41";
const SELECTOR_DECIMALS: &[u8; 4] = b"\x31\x3c\xe5\x67";
const SELECTOR_BALANCE_OF: &[u8; 4] = b"\x70\xa0\x82\x31";

/// Simple client for making `eth_call` requests to ERC-20 contracts.
pub struct EthCallClient {
    rpc: Arc<RpcClient>,
}

impl EthCallClient {
    pub fn new(rpc: Arc<RpcClient>) -> Self {
        Self { rpc }
    }

    /// Calls `name()` on an ERC-20 contract.
    pub async fn token_name(&self, address: &str) -> Option<String> {
        let data = format!("0x{}", hex::encode(SELECTOR_NAME));
        let result = self.eth_call(address, &data).await.ok()?;
        decode_string(&result)
    }

    /// Calls `symbol()` on an ERC-20 contract.
    pub async fn token_symbol(&self, address: &str) -> Option<String> {
        let data = format!("0x{}", hex::encode(SELECTOR_SYMBOL));
        let result = self.eth_call(address, &data).await.ok()?;
        decode_string(&result)
    }

    /// Calls `decimals()` on an ERC-20 contract.
    pub async fn token_decimals(&self, address: &str) -> Option<i32> {
        let data = format!("0x{}", hex::encode(SELECTOR_DECIMALS));
        let result = self.eth_call(address, &data).await.ok()?;
        decode_uint256_as_i32(&result)
    }

    /// Calls `balanceOf(address)` on an ERC-20 contract.
    pub async fn balance_of(&self, token: &str, owner: &str) -> Option<BigDecimal> {
        let owner_hex = owner.strip_prefix("0x").unwrap_or(owner);
        // Pad address to 32 bytes (64 hex chars)
        let padded = format!("{:0>64}", owner_hex);
        let data = format!("0x{}{}", hex::encode(SELECTOR_BALANCE_OF), padded);
        let result = self.eth_call(token, &data).await.ok()?;
        decode_uint256_as_bigdecimal(&result)
    }

    /// Fetches the native ETH balance of an address via `eth_getBalance`.
    pub async fn eth_balance(&self, address: &str) -> Option<BigDecimal> {
        let result = self
            .rpc
            .call_raw("eth_getBalance", serde_json::json!([address, "latest"]))
            .await
            .ok()?;
        let hex_str = result.as_str()?;
        let hex = hex_str.strip_prefix("0x").unwrap_or(hex_str);
        let value = num_bigint::BigUint::parse_bytes(hex.as_bytes(), 16)?;
        Some(BigDecimal::new(num_bigint::BigInt::from(value), 0))
    }

    /// Batch-fetch native ETH balance + ERC20 `balanceOf()` for multiple tokens
    /// in a single JSON-RPC batch request. Mirrors Django's
    /// `ethereum_client.erc20.get_balances(safe_address, token_addresses)`.
    ///
    /// Returns a Vec where:
    /// - `results[0]` = `(None, native_balance)` (ETH/native token)
    /// - `results[1..]` = `(Some(token_address), balance)` for each token
    ///
    /// Tokens with RPC errors return balance = 0.
    pub async fn get_balances(
        &self,
        owner: &str,
        token_addresses: &[String],
    ) -> Vec<(Option<String>, BigDecimal)> {
        // Build batch: eth_getBalance(owner) + balanceOf(owner) for each token
        let owner_hex = owner.strip_prefix("0x").unwrap_or(owner);
        let padded_owner = format!("{:0>64}", owner_hex);
        let balance_of_data = format!(
            "0x{}{}",
            hex::encode(SELECTOR_BALANCE_OF),
            padded_owner
        );

        let mut calls: Vec<(&str, serde_json::Value)> = Vec::with_capacity(token_addresses.len() + 1);

        // First call: eth_getBalance for native balance
        let eth_balance_params = serde_json::json!([owner, "latest"]);
        calls.push(("eth_getBalance", eth_balance_params));

        // Remaining calls: eth_call balanceOf(owner) for each token
        let token_params: Vec<serde_json::Value> = token_addresses
            .iter()
            .map(|token| serde_json::json!([{"to": token, "data": &balance_of_data}, "latest"]))
            .collect();
        for params in &token_params {
            calls.push(("eth_call", params.clone()));
        }

        let rpc_results = match self.rpc.call_raw_batch(&calls).await {
            Ok(results) => results,
            Err(e) => {
                tracing::warn!(error = %e, "get_balances batch RPC failed");
                return vec![(None, BigDecimal::from(0))];
            }
        };

        let mut balances = Vec::with_capacity(rpc_results.len());

        // Parse native balance (first result)
        let native_balance = rpc_results
            .first()
            .and_then(|v| v.as_str())
            .and_then(|hex_str| {
                let hex = hex_str.strip_prefix("0x").unwrap_or(hex_str);
                let value = num_bigint::BigUint::parse_bytes(hex.as_bytes(), 16)?;
                Some(BigDecimal::new(num_bigint::BigInt::from(value), 0))
            })
            .unwrap_or_else(|| BigDecimal::from(0));
        balances.push((None, native_balance));

        // Parse ERC20 balances (remaining results)
        for (i, result) in rpc_results.iter().skip(1).enumerate() {
            let balance = result
                .as_str()
                .and_then(|s| decode_uint256_as_bigdecimal(s))
                .unwrap_or_else(|| BigDecimal::from(0));
            let token_addr = token_addresses.get(i).cloned();
            balances.push((token_addr, balance));
        }

        balances
    }

    async fn eth_call(&self, to: &str, data: &str) -> Result<String, IndexerError> {
        let result = self
            .rpc
            .call_raw(
                "eth_call",
                serde_json::json!([{"to": to, "data": data}, "latest"]),
            )
            .await?;
        result
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| IndexerError::Decode("eth_call did not return a string".into()))
    }
}

/// Decode an ABI-encoded string from hex (0x-prefixed).
/// Standard ABI: offset (32 bytes) + length (32 bytes) + data.
fn decode_string(hex_data: &str) -> Option<String> {
    let hex = hex_data.strip_prefix("0x").unwrap_or(hex_data);
    if hex.len() < 128 {
        // Too short to contain offset + length
        return None;
    }
    // Bytes 32..64 contain the length
    let len_hex = &hex[64..128];
    let len = usize::from_str_radix(len_hex, 16).ok()?;
    if len == 0 {
        return Some(String::new());
    }
    let data_start = 128; // bytes after offset + length in hex chars
    let data_end = data_start + len * 2;
    if hex.len() < data_end {
        return None;
    }
    let data_hex = &hex[data_start..data_end];
    let bytes: Vec<u8> = (0..data_hex.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&data_hex[i..i + 2], 16).ok())
        .collect();
    String::from_utf8(bytes).ok()
}

/// Decode a uint256 ABI-encoded value to i32 (for decimals).
fn decode_uint256_as_i32(hex_data: &str) -> Option<i32> {
    let hex = hex_data.strip_prefix("0x").unwrap_or(hex_data);
    if hex.len() < 64 {
        return None;
    }
    // Take last 8 hex chars (4 bytes) since decimals fits in i32
    let relevant = &hex[hex.len().saturating_sub(8)..];
    i32::from_str_radix(relevant, 16).ok()
}

/// Decode a uint256 ABI-encoded value to BigDecimal (for balanceOf).
/// Uses BigUint to ensure the result is always non-negative (uint256 is unsigned).
fn decode_uint256_as_bigdecimal(hex_data: &str) -> Option<BigDecimal> {
    let hex = hex_data.strip_prefix("0x").unwrap_or(hex_data);
    if hex.is_empty() || hex == "0" {
        return Some(BigDecimal::from(0));
    }
    let value = num_bigint::BigUint::parse_bytes(hex.as_bytes(), 16)?;
    Some(BigDecimal::new(num_bigint::BigInt::from(value), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eth_call_selector_name_is_correct() {
        assert_eq!(SELECTOR_NAME, b"\x06\xfd\xde\x03");
        assert_eq!(hex::encode(SELECTOR_NAME), "06fdde03");
    }

    #[test]
    fn eth_call_selector_symbol_is_correct() {
        assert_eq!(hex::encode(SELECTOR_SYMBOL), "95d89b41");
    }

    #[test]
    fn eth_call_selector_decimals_is_correct() {
        assert_eq!(hex::encode(SELECTOR_DECIMALS), "313ce567");
    }

    #[test]
    fn eth_call_selector_balance_of_is_correct() {
        assert_eq!(hex::encode(SELECTOR_BALANCE_OF), "70a08231");
    }

    #[test]
    fn decode_string_works() {
        // ABI-encoded "Hello"
        // offset = 0x20, length = 5, data = "Hello"
        let hex = "0x\
            0000000000000000000000000000000000000000000000000000000000000020\
            0000000000000000000000000000000000000000000000000000000000000005\
            48656c6c6f000000000000000000000000000000000000000000000000000000";
        let result = decode_string(hex);
        assert_eq!(result, Some("Hello".to_string()));
    }

    #[test]
    fn decode_string_empty() {
        let hex = "0x\
            0000000000000000000000000000000000000000000000000000000000000020\
            0000000000000000000000000000000000000000000000000000000000000000";
        let result = decode_string(hex);
        assert_eq!(result, Some(String::new()));
    }

    #[test]
    fn decode_uint256_as_i32_works() {
        // 18 in uint256
        let hex = "0x0000000000000000000000000000000000000000000000000000000000000012";
        let result = decode_uint256_as_i32(hex);
        assert_eq!(result, Some(18));
    }

    #[test]
    fn decode_uint256_as_bigdecimal_works() {
        // 1000000 in uint256
        let hex = "0x00000000000000000000000000000000000000000000000000000000000f4240";
        let result = decode_uint256_as_bigdecimal(hex);
        assert!(result.is_some());
        assert_eq!(result.unwrap().to_plain_string(), "1000000");
    }

    #[test]
    fn decode_uint256_as_bigdecimal_high_bit_is_unsigned() {
        // Value with high bit set — must NOT go negative (uint256 is unsigned)
        // 0xff...ff = 2^256 - 1 (max uint256)
        let hex = "0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
        let result = decode_uint256_as_bigdecimal(hex);
        assert!(result.is_some());
        let val = result.unwrap();
        assert!(val > BigDecimal::from(0), "uint256 with high bit must be positive, got {}", val);
    }

    #[test]
    fn decode_uint256_as_bigdecimal_mid_range_unsigned() {
        // 0x80...00 = 2^255 — first value that would go negative with signed parsing
        let hex = "0x8000000000000000000000000000000000000000000000000000000000000000";
        let result = decode_uint256_as_bigdecimal(hex);
        assert!(result.is_some());
        let val = result.unwrap();
        assert!(val > BigDecimal::from(0), "2^255 must be positive, got {}", val);
    }
}
