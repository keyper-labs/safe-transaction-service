use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::errors::{code_error, ApiError};

/// Parse a 0x-prefixed hex string into raw 20 bytes, returning a
/// Django-compatible `code_error` response on failure.
///
/// Use this in route handlers to replace the common 8-line
/// `match parse_address(...) { Ok(b) => b, Err(_) => return code_error(...) }` pattern.
pub fn require_address(s: &str, msg: &str) -> Result<[u8; 20], Response> {
    parse_address(s).map_err(|_| {
        code_error(
            1,
            msg,
            vec![serde_json::Value::String(s.to_string())],
        )
        .into_response()
    })
}

/// Parse a 0x-prefixed hex string into raw 20 bytes.
/// Returns ApiError with 422 status if invalid.
pub fn parse_address(s: &str) -> Result<[u8; 20], ApiError> {
    let hex = s.strip_prefix("0x").unwrap_or(s);
    if hex.len() != 40 {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Invalid address length: {s}"),
        ));
    }
    let mut bytes = [0u8; 20];
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let byte_str = std::str::from_utf8(chunk).map_err(|_| {
            ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Invalid hex in address: {s}"),
            )
        })?;
        bytes[i] = u8::from_str_radix(byte_str, 16).map_err(|_| {
            ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Invalid hex in address: {s}"),
            )
        })?;
    }
    Ok(bytes)
}

/// Convert 20 raw bytes to EIP-55 checksummed hex string ("0xAbCd...").
pub fn to_checksum_hex(bytes: &[u8]) -> String {
    use alloy_primitives::keccak256;

    // lowercase hex of the address (40 chars)
    let hex_lower = hex::encode(bytes);
    // keccak256 of the lowercase hex string
    let hash = keccak256(hex_lower.as_bytes());
    // For each character: uppercase if hash nibble >= 8
    let mut result = String::with_capacity(42);
    result.push_str("0x");
    for (i, c) in hex_lower.chars().enumerate() {
        let hash_byte = hash[i / 2];
        let nibble = if i % 2 == 0 {
            hash_byte >> 4
        } else {
            hash_byte & 0x0f
        };
        if c.is_ascii_alphabetic() && nibble >= 8 {
            result.push(c.to_ascii_uppercase());
        } else {
            result.push(c);
        }
    }
    result
}

/// Check if an address string is a valid checksummed Ethereum address.
/// Returns true only if it matches EIP-55 checksum.
#[allow(dead_code)]
pub fn is_checksum_address(s: &str) -> bool {
    match parse_address(s) {
        Ok(bytes) => to_checksum_hex(&bytes) == s,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_checksum_hex_known_address() {
        // Known EIP-55 checksum example
        let bytes: [u8; 20] = [
            0x5a, 0xAe, 0xb6, 0x05, 0x3F, 0x3E, 0x94, 0xC9, 0xb9, 0xA0, 0x9f, 0x33,
            0x66, 0x94, 0x38, 0x77, 0x86, 0x62, 0x00, 0x00,
        ];
        let result = to_checksum_hex(&bytes);
        assert!(result.starts_with("0x"));
        assert_eq!(result.len(), 42);
    }

    #[test]
    fn parse_address_valid() {
        let addr = "0xd8dA6BF26964aF9D7eEd9e03E53415D37aA96045";
        let result = parse_address(addr);
        assert!(result.is_ok());
    }

    #[test]
    fn parse_address_invalid_length() {
        assert!(parse_address("0x1234").is_err());
    }

    #[test]
    fn parse_address_invalid_hex() {
        assert!(parse_address("0xzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_err());
    }

    #[test]
    fn is_checksum_roundtrip() {
        let bytes = [0u8; 20];
        let hex = to_checksum_hex(&bytes);
        let parsed = parse_address(&hex).unwrap();
        assert_eq!(parsed, bytes);
    }
}
