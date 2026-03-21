use alloy_primitives::{Address, B256, U256};
use bigdecimal::BigDecimal;

use crate::errors::AppError;

/// Saturating conversion from `u64` to `i32`.
///
/// Block numbers on some chains can exceed `i32::MAX` (2.1 billion).
/// The PostgreSQL `history_ethereumblock.number` column is `INTEGER` (i32),
/// so this cast is necessary — but a bare `as i32` wraps silently.
/// This function clamps to `i32::MAX` instead, which is detectable and
/// avoids negative block numbers appearing in the database.
#[inline]
pub fn saturating_i32(v: u64) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// Saturating conversion from `i64` to `i32`.
///
/// Same rationale as [`saturating_i32`] but for values already stored as `i64`
/// (e.g. block numbers read from one SQL query and bound into another).
#[inline]
pub fn saturating_i32_from_i64(v: i64) -> i32 {
    i32::try_from(v).unwrap_or(if v >= 0 { i32::MAX } else { i32::MIN })
}

/// Convert an Ethereum address to raw 20-byte representation (for PostgreSQL bytea storage).
pub fn address_to_bytes(addr: Address) -> Vec<u8> {
    addr.as_slice().to_vec()
}

/// Convert raw bytes back to an Ethereum address.
pub fn bytes_to_address(bytes: &[u8]) -> Result<Address, AppError> {
    if bytes.len() != 20 {
        return Err(AppError::InvalidAddress(format!(
            "Expected 20 bytes, got {}",
            bytes.len()
        )));
    }
    Ok(Address::from_slice(bytes))
}

/// Convert a B256 hash to raw 32-byte representation (for PostgreSQL bytea storage).
pub fn b256_to_bytes(hash: B256) -> Vec<u8> {
    hash.as_slice().to_vec()
}

/// Convert raw bytes back to a B256 hash.
pub fn bytes_to_b256(bytes: &[u8]) -> Result<B256, AppError> {
    if bytes.len() != 32 {
        return Err(AppError::Internal(format!(
            "Expected 32 bytes, got {}",
            bytes.len()
        )));
    }
    Ok(B256::from_slice(bytes))
}

/// Convert a U256 to BigDecimal for PostgreSQL numeric storage.
pub fn u256_to_bigdecimal(val: U256) -> BigDecimal {
    use std::str::FromStr;
    BigDecimal::from_str(&val.to_string()).unwrap()
}

/// Convert a BigDecimal back to U256.
pub fn bigdecimal_to_u256(val: &BigDecimal) -> Result<U256, AppError> {
    // Ensure no fractional part
    let s = if val.is_integer() {
        // Use normalized string without decimal point
        val.with_scale(0).to_string()
    } else {
        return Err(AppError::Internal(format!(
            "Cannot convert fractional BigDecimal to U256: {val}"
        )));
    };

    U256::from_str_radix(&s, 10)
        .map_err(|e| AppError::Internal(format!("Cannot convert BigDecimal to U256: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_address_roundtrip() {
        let addr = Address::from_str("0xd8dA6BF26964aF9D7eEd9e03E53415D37aA96045").unwrap();
        let bytes = address_to_bytes(addr);
        assert_eq!(bytes.len(), 20);
        let recovered = bytes_to_address(&bytes).unwrap();
        assert_eq!(addr, recovered);
    }

    #[test]
    fn test_address_wrong_length() {
        let result = bytes_to_address(&[0u8; 19]);
        assert!(result.is_err());
        let result = bytes_to_address(&[0u8; 21]);
        assert!(result.is_err());
    }

    #[test]
    fn test_b256_roundtrip() {
        let hash = B256::from_str(
            "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef",
        )
        .unwrap();
        let bytes = b256_to_bytes(hash);
        assert_eq!(bytes.len(), 32);
        let recovered = bytes_to_b256(&bytes).unwrap();
        assert_eq!(hash, recovered);
    }

    #[test]
    fn test_b256_wrong_length() {
        let result = bytes_to_b256(&[0u8; 31]);
        assert!(result.is_err());
        let result = bytes_to_b256(&[0u8; 33]);
        assert!(result.is_err());
    }

    #[test]
    fn test_u256_to_bigdecimal_zero() {
        let val = U256::ZERO;
        let bd = u256_to_bigdecimal(val);
        assert_eq!(bd, BigDecimal::from(0));
    }

    #[test]
    fn test_u256_to_bigdecimal_one() {
        let val = U256::from(1u64);
        let bd = u256_to_bigdecimal(val);
        assert_eq!(bd, BigDecimal::from(1));
    }

    #[test]
    fn test_u256_to_bigdecimal_max() {
        let val = U256::MAX;
        let bd = u256_to_bigdecimal(val);
        let recovered = bigdecimal_to_u256(&bd).unwrap();
        assert_eq!(val, recovered);
    }

    #[test]
    fn test_bigdecimal_to_u256_roundtrip() {
        let original = U256::from(123456789u64);
        let bd = u256_to_bigdecimal(original);
        let recovered = bigdecimal_to_u256(&bd).unwrap();
        assert_eq!(original, recovered);
    }

    #[test]
    fn test_bigdecimal_to_u256_negative_fails() {
        let bd = BigDecimal::from(-1);
        let result = bigdecimal_to_u256(&bd);
        assert!(result.is_err());
    }

    #[test]
    fn test_address_zero_roundtrip() {
        let addr = Address::ZERO;
        let bytes = address_to_bytes(addr);
        assert_eq!(bytes, vec![0u8; 20]);
        let recovered = bytes_to_address(&bytes).unwrap();
        assert_eq!(addr, recovered);
    }

    #[test]
    fn test_address_empty_bytes_fails() {
        let result = bytes_to_address(&[]);
        assert!(result.is_err());
    }

    #[test]
    fn test_b256_zero_roundtrip() {
        let hash = B256::ZERO;
        let bytes = b256_to_bytes(hash);
        assert_eq!(bytes, vec![0u8; 32]);
        let recovered = bytes_to_b256(&bytes).unwrap();
        assert_eq!(hash, recovered);
    }

    #[test]
    fn test_b256_empty_bytes_fails() {
        let result = bytes_to_b256(&[]);
        assert!(result.is_err());
    }

    #[test]
    fn test_bigdecimal_to_u256_fractional_fails() {
        let bd = BigDecimal::from_str("1.5").unwrap();
        let result = bigdecimal_to_u256(&bd);
        assert!(result.is_err());
    }

    #[test]
    fn test_u256_large_value_roundtrip() {
        // Test with a value that exercises the full 256-bit range (2^128)
        let val = U256::from(1u128) << 128;
        let bd = u256_to_bigdecimal(val);
        let recovered = bigdecimal_to_u256(&bd).unwrap();
        assert_eq!(val, recovered);
    }

    #[test]
    fn test_bigdecimal_to_u256_overflow_fails() {
        // U256::MAX + 1 should fail
        let max_str = U256::MAX.to_string();
        let bd: BigDecimal = BigDecimal::from_str(&max_str).unwrap() + BigDecimal::from(1);
        let result = bigdecimal_to_u256(&bd);
        assert!(result.is_err());
    }

    // ── BigDecimal serialization tests (gap analysis: scientific notation prevention) ──

    #[test]
    fn bigdecimal_1eth_to_plain_string_no_scientific_notation() {
        // BUG-QA-006: BigDecimal::to_string() can produce "1e+18" instead of
        // "1000000000000000000". The API must use to_plain_string().
        let val = U256::from(1_000_000_000_000_000_000u64); // 1 ETH in wei
        let bd = u256_to_bigdecimal(val);
        let plain = bd.to_plain_string();
        assert_eq!(
            plain, "1000000000000000000",
            "1 ETH in wei must serialize as plain decimal string, not scientific notation"
        );
        // Verify to_string() might differ (it may or may not produce scientific notation
        // depending on how BigDecimal stores it, but to_plain_string is always safe)
        assert!(
            !plain.contains('e') && !plain.contains('E'),
            "plain string must not contain scientific notation"
        );
    }

    #[test]
    fn bigdecimal_zero_to_plain_string() {
        let bd = u256_to_bigdecimal(U256::ZERO);
        let plain = bd.to_plain_string();
        assert_eq!(plain, "0", "zero must serialize as \"0\"");
    }

    #[test]
    fn bigdecimal_large_value_to_plain_string_no_scientific_notation() {
        // Test with a very large value that would definitely use scientific notation
        // if to_string() were used: 10^20 = 100000000000000000000
        let val = U256::from(10u64).pow(U256::from(20u64));
        let bd = u256_to_bigdecimal(val);
        let plain = bd.to_plain_string();
        assert_eq!(
            plain, "100000000000000000000",
            "10^20 must serialize as plain decimal"
        );
        assert!(
            !plain.contains('e') && !plain.contains('E'),
            "plain string must not contain scientific notation"
        );
    }

    #[test]
    fn bigdecimal_u256_max_to_plain_string_no_scientific_notation() {
        let bd = u256_to_bigdecimal(U256::MAX);
        let plain = bd.to_plain_string();
        assert!(
            !plain.contains('e') && !plain.contains('E'),
            "U256::MAX plain string must not contain scientific notation"
        );
        // Verify it roundtrips
        let recovered = bigdecimal_to_u256(&bd).unwrap();
        assert_eq!(U256::MAX, recovered);
    }

    // ── saturating_i32 tests ──

    #[test]
    fn saturating_i32_normal_values() {
        assert_eq!(saturating_i32(0), 0);
        assert_eq!(saturating_i32(1), 1);
        assert_eq!(saturating_i32(1_000_000), 1_000_000);
    }

    #[test]
    fn saturating_i32_at_boundary() {
        assert_eq!(saturating_i32(i32::MAX as u64), i32::MAX);
        assert_eq!(saturating_i32(i32::MAX as u64 + 1), i32::MAX);
    }

    #[test]
    fn saturating_i32_large_block_number() {
        // A chain with >2.1 billion blocks should clamp, not wrap to negative.
        assert_eq!(saturating_i32(3_000_000_000), i32::MAX);
        assert_eq!(saturating_i32(u64::MAX), i32::MAX);
    }

    #[test]
    fn saturating_i32_from_i64_normal() {
        assert_eq!(saturating_i32_from_i64(0), 0);
        assert_eq!(saturating_i32_from_i64(42), 42);
        assert_eq!(saturating_i32_from_i64(-1), -1);
    }

    #[test]
    fn saturating_i32_from_i64_overflow() {
        assert_eq!(saturating_i32_from_i64(i64::MAX), i32::MAX);
        assert_eq!(saturating_i32_from_i64(i32::MAX as i64 + 1), i32::MAX);
    }

    #[test]
    fn saturating_i32_from_i64_underflow() {
        assert_eq!(saturating_i32_from_i64(i64::MIN), i32::MIN);
        assert_eq!(saturating_i32_from_i64(i32::MIN as i64 - 1), i32::MIN);
    }
}
