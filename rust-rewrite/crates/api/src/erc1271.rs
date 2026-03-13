//! ERC-1271 contract signature validation.
//!
//! Calls `isValidSignature(bytes32, bytes)` on the contract (owner) address
//! and checks for the magic return value `0x1626ba7e`.

use std::sync::Arc;

use indexer::provider::RpcClient;

/// ERC-1271 magic value returned by `isValidSignature(bytes32, bytes)`.
const MAGIC_VALUE_BYTES32: [u8; 4] = [0x16, 0x26, 0xba, 0x7e];

/// Legacy magic value from older Safe versions using `isValidSignature(bytes, bytes)`.
const MAGIC_VALUE_BYTES: [u8; 4] = [0x20, 0xc1, 0x3b, 0x0b];

/// Selector for `isValidSignature(bytes32,bytes)` = keccak256("isValidSignature(bytes32,bytes)")[..4].
const SELECTOR_BYTES32: [u8; 4] = [0x16, 0x26, 0xba, 0x7e];

/// Selector for `isValidSignature(bytes,bytes)` = keccak256("isValidSignature(bytes,bytes)")[..4].
const SELECTOR_BYTES: [u8; 4] = [0x20, 0xc1, 0x3b, 0x0b];

/// Validate a contract signature via ERC-1271.
///
/// Tries the modern `isValidSignature(bytes32, bytes)` first, then falls back
/// to the legacy `isValidSignature(bytes, bytes)` variant.
///
/// Returns `Ok(true)` if validation passes, `Ok(false)` if the contract rejects
/// the signature, and `Err` only on transport-level failures.
pub async fn validate_contract_signature(
    rpc: &Arc<RpcClient>,
    owner: &[u8; 20],
    hash: &[u8; 32],
    contract_signature: &[u8],
) -> Result<bool, String> {
    let owner_hex = format!("0x{}", hex::encode(owner));

    // Try modern variant: isValidSignature(bytes32, bytes)
    let calldata = encode_is_valid_signature_bytes32(hash, contract_signature);
    let data_hex = format!("0x{}", hex::encode(&calldata));
    match eth_call(rpc, &owner_hex, &data_hex).await {
        Ok(result) => {
            if check_magic_value(&result, &MAGIC_VALUE_BYTES32) {
                return Ok(true);
            }
        }
        Err(e) => {
            tracing::debug!(
                owner = %owner_hex,
                error = %e,
                "ERC-1271 isValidSignature(bytes32,bytes) failed, trying legacy"
            );
        }
    }

    // Try legacy variant: isValidSignature(bytes, bytes)
    let calldata = encode_is_valid_signature_bytes(hash, contract_signature);
    let data_hex = format!("0x{}", hex::encode(&calldata));
    match eth_call(rpc, &owner_hex, &data_hex).await {
        Ok(result) => Ok(check_magic_value(&result, &MAGIC_VALUE_BYTES)),
        Err(e) => {
            tracing::warn!(
                owner = %owner_hex,
                error = %e,
                "ERC-1271 both variants failed"
            );
            Ok(false)
        }
    }
}

/// ABI-encode `isValidSignature(bytes32 _data, bytes _signature)`.
///
/// Layout:
/// - 4 bytes: selector
/// - 32 bytes: _data (the hash)
/// - 32 bytes: offset to _signature (= 0x40 = 64)
/// - 32 bytes: length of _signature
/// - N bytes: _signature (padded to 32-byte boundary)
fn encode_is_valid_signature_bytes32(hash: &[u8; 32], signature: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(4 + 32 + 32 + 32 + pad32(signature.len()));
    data.extend_from_slice(&SELECTOR_BYTES32);
    data.extend_from_slice(hash); // _data
    data.extend_from_slice(&to_u256_be(64)); // offset to _signature
    data.extend_from_slice(&to_u256_be(signature.len())); // length
    data.extend_from_slice(signature);
    // Pad to 32-byte boundary
    let padding = pad32(signature.len()) - signature.len();
    data.extend(std::iter::repeat(0u8).take(padding));
    data
}

/// ABI-encode `isValidSignature(bytes _data, bytes _signature)`.
///
/// Layout:
/// - 4 bytes: selector
/// - 32 bytes: offset to _data (= 0x40 = 64)
/// - 32 bytes: offset to _signature
/// - 32 bytes: length of _data
/// - N bytes: _data (padded)
/// - 32 bytes: length of _signature
/// - N bytes: _signature (padded)
fn encode_is_valid_signature_bytes(hash: &[u8; 32], signature: &[u8]) -> Vec<u8> {
    let data_offset = 64u64; // two 32-byte offset words
    let data_padded_len = pad32(32); // hash is 32 bytes, already aligned
    let sig_offset = data_offset + 32 + data_padded_len as u64; // after data length + data

    let mut buf = Vec::with_capacity(4 + 32 + 32 + 32 + data_padded_len + 32 + pad32(signature.len()));
    buf.extend_from_slice(&SELECTOR_BYTES);
    buf.extend_from_slice(&to_u256_be(data_offset as usize)); // offset to _data
    buf.extend_from_slice(&to_u256_be(sig_offset as usize)); // offset to _signature
    // _data: length + padded bytes
    buf.extend_from_slice(&to_u256_be(32)); // length of hash
    buf.extend_from_slice(hash);
    // _signature: length + padded bytes
    buf.extend_from_slice(&to_u256_be(signature.len()));
    buf.extend_from_slice(signature);
    let padding = pad32(signature.len()) - signature.len();
    buf.extend(std::iter::repeat(0u8).take(padding));
    buf
}

/// Check if the eth_call return data starts with the expected 4-byte magic value.
fn check_magic_value(result: &str, expected: &[u8; 4]) -> bool {
    let hex = result.strip_prefix("0x").unwrap_or(result);
    if hex.len() < 8 {
        return false;
    }
    let bytes = match hex::decode(&hex[..8]) {
        Ok(b) => b,
        Err(_) => return false,
    };
    bytes == expected
}

/// Round up to nearest multiple of 32.
fn pad32(n: usize) -> usize {
    (n + 31) & !31
}

/// Encode a usize as a big-endian uint256 (32 bytes).
fn to_u256_be(n: usize) -> [u8; 32] {
    let mut buf = [0u8; 32];
    buf[24..].copy_from_slice(&(n as u64).to_be_bytes());
    buf
}

async fn eth_call(rpc: &Arc<RpcClient>, to: &str, data: &str) -> Result<String, String> {
    let result = rpc
        .call_raw(
            "eth_call",
            serde_json::json!([{"to": to, "data": data}, "latest"]),
        )
        .await
        .map_err(|e| format!("eth_call failed: {e}"))?;
    result
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "eth_call did not return a string".to_string())
}

/// Hex-encode bytes.
mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn decode(hex: &str) -> Result<Vec<u8>, String> {
        if hex.len() % 2 != 0 {
            return Err("odd hex length".into());
        }
        (0..hex.len() / 2)
            .map(|i| {
                u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
                    .map_err(|e| format!("hex decode: {e}"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_is_valid_signature_bytes32_structure() {
        let hash = [0xAA; 32];
        let sig = vec![0xBB; 65];
        let encoded = encode_is_valid_signature_bytes32(&hash, &sig);

        // Selector (4) + hash (32) + offset (32) + length (32) + sig padded (96)
        assert_eq!(encoded.len(), 4 + 32 + 32 + 32 + 96);
        assert_eq!(&encoded[..4], &SELECTOR_BYTES32);
        assert_eq!(&encoded[4..36], &hash);
    }

    #[test]
    fn test_check_magic_value_valid() {
        // 0x1626ba7e padded to 32 bytes
        let result = "0x1626ba7e0000000000000000000000000000000000000000000000000000000000000000";
        assert!(check_magic_value(result, &MAGIC_VALUE_BYTES32));
    }

    #[test]
    fn test_check_magic_value_invalid() {
        let result = "0x00000000";
        assert!(!check_magic_value(result, &MAGIC_VALUE_BYTES32));
    }

    #[test]
    fn test_check_magic_value_too_short() {
        assert!(!check_magic_value("0x1626", &MAGIC_VALUE_BYTES32));
    }

    #[test]
    fn test_pad32() {
        assert_eq!(pad32(0), 0);
        assert_eq!(pad32(1), 32);
        assert_eq!(pad32(31), 32);
        assert_eq!(pad32(32), 32);
        assert_eq!(pad32(33), 64);
        assert_eq!(pad32(65), 96);
    }

    #[test]
    fn test_to_u256_be() {
        let result = to_u256_be(64);
        assert_eq!(result[31], 64);
        assert_eq!(result[0], 0);
    }

    #[test]
    fn test_legacy_magic_value() {
        let result = "0x20c13b0b0000000000000000000000000000000000000000000000000000000000000000";
        assert!(check_magic_value(result, &MAGIC_VALUE_BYTES));
    }
}
