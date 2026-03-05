use axum::http::StatusCode;

use crate::errors::ApiError;

/// Recovers the Ethereum address that signed `message_hash` using `signature`.
/// `signature` must be 65 bytes: [r (32), s (32), v (1)].
/// `message_hash` should already be the hash of the prefixed message for personal_sign,
/// or the raw EIP-712 hash for typed data.
pub fn recover_signer(message_hash: &[u8; 32], signature: &[u8]) -> Result<[u8; 20], ApiError> {
    if signature.len() != 65 {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Signature must be 65 bytes, got {}", signature.len()),
        ));
    }

    use k256::ecdsa::{RecoveryId, Signature as EcdsaSignature, VerifyingKey};

    let sig_bytes: [u8; 64] = signature[..64].try_into().map_err(|_| {
        ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid signature bytes".to_string(),
        )
    })?;

    let v = signature[64];
    // Ethereum uses v = 27 or 28 (or 0 or 1 for raw)
    let recovery_id_byte = match v {
        27 | 0 => 0u8,
        28 | 1 => 1u8,
        _ => {
            return Err(ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Invalid signature v value: {v}"),
            ))
        }
    };

    let sig = EcdsaSignature::from_bytes(&sig_bytes.into()).map_err(|e| {
        ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Invalid signature: {e}"),
        )
    })?;

    let rid = RecoveryId::try_from(recovery_id_byte).map_err(|e| {
        ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Invalid recovery id: {e}"),
        )
    })?;

    let verifying_key = VerifyingKey::recover_from_prehash(message_hash, &sig, rid).map_err(
        |e| {
            ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Signature recovery failed: {e}"),
            )
        },
    )?;

    // Convert public key to Ethereum address: keccak256 of uncompressed pubkey (64 bytes),
    // take last 20 bytes
    let uncompressed = verifying_key.to_encoded_point(false);
    let pubkey_bytes = &uncompressed.as_bytes()[1..]; // skip 0x04 prefix
    use alloy_primitives::keccak256;
    let hash = keccak256(pubkey_bytes);
    let mut addr = [0u8; 20];
    addr.copy_from_slice(&hash[12..]);
    Ok(addr)
}

/// Compute Ethereum personal_sign message hash.
/// personal_sign(msg) = keccak256("\x19Ethereum Signed Message:\n" + len(msg) + msg)
pub fn personal_sign_hash(message: &[u8]) -> [u8; 32] {
    use alloy_primitives::keccak256;
    let prefix = format!("\x19Ethereum Signed Message:\n{}", message.len());
    let mut data = Vec::with_capacity(prefix.len() + message.len());
    data.extend_from_slice(prefix.as_bytes());
    data.extend_from_slice(message);
    *keccak256(&data)
}

/// Calculate TOTP value matching Python's `TemporarySignatureHelper.calculate_totp`.
///
/// Uses a 3600-second (1 hour) time step by default.
/// If `previous` is true, returns the TOTP for the previous interval.
pub fn calculate_totp(previous: bool) -> u64 {
    let totp_tx: u64 = 3600;
    let mut totp_t0: u64 = 0;
    if previous {
        totp_t0 += totp_tx;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    (now - totp_t0) / totp_tx
}

/// Calculate the delegate signature hash matching Python's deprecated
/// `DelegateSignatureHelper.calculate_hash`.
///
/// - Without `eth_sign`: `keccak256(address_hex + totp_str)`
/// - With `eth_sign`: `keccak256("\x19Ethereum Signed Message:\n" + len(msg) + msg)`
///   where msg = `address_hex + totp_str`
pub fn delegate_hash(address_hex: &str, eth_sign: bool, previous_totp: bool) -> [u8; 32] {
    use alloy_primitives::keccak256;

    let totp = calculate_totp(previous_totp);
    let message = format!("{}{}", address_hex, totp);

    if eth_sign {
        // personal_sign: prefix + len + message
        let prefix = format!("\x19Ethereum Signed Message:\n{}", message.len());
        let mut data = Vec::with_capacity(prefix.len() + message.len());
        data.extend_from_slice(prefix.as_bytes());
        data.extend_from_slice(message.as_bytes());
        *keccak256(&data)
    } else {
        *keccak256(message.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_sign_hash_deterministic() {
        let h1 = personal_sign_hash(b"hello");
        let h2 = personal_sign_hash(b"hello");
        assert_eq!(h1, h2);
    }

    #[test]
    fn recover_signer_wrong_sig_length_returns_error() {
        let hash = [0u8; 32];
        let short_sig = vec![0u8; 32];
        assert!(recover_signer(&hash, &short_sig).is_err());
    }

    // ======================================================================
    // Ported from: test_delegate_signature_helper.py::test_delegate_signature_helper
    //
    // Verifies that all 4 hash variants (normal, eth_sign, previous, eth_sign+previous)
    // produce distinct values.
    // ======================================================================

    #[test]
    fn delegate_hash_four_variants_are_distinct() {
        let address = "0xAaAA000000000000000000000000000000000000";

        let h1 = delegate_hash(address, false, false);
        let h2 = delegate_hash(address, true, false);
        let h3 = delegate_hash(address, false, true);
        let h4 = delegate_hash(address, true, true);

        // All 4 should be distinct (collect into a set)
        let set: std::collections::HashSet<[u8; 32]> = [h1, h2, h3, h4].into_iter().collect();
        assert_eq!(set.len(), 4, "All 4 delegate hash variants must be unique");
    }

    // ======================================================================
    // Ported from: test_delegate_signature_helper.py::test_delegate_eth_sign
    //
    // Verifies that delegate_hash with eth_sign=true matches the personal_sign
    // hash of "address + totp".
    // ======================================================================

    #[test]
    fn delegate_hash_eth_sign_matches_personal_sign() {
        let address = "0xBBBB000000000000000000000000000000000000";
        let totp = calculate_totp(false);
        let message = format!("{}{}", address, totp);

        // personal_sign_hash takes raw bytes — for text messages this is the UTF-8 bytes
        let expected = personal_sign_hash(message.as_bytes());
        let actual = delegate_hash(address, true, false);
        assert_eq!(
            actual, expected,
            "delegate_hash(eth_sign=true) must equal personal_sign_hash(address + totp)"
        );
    }

    // ======================================================================
    // Additional tests for TOTP
    // ======================================================================

    #[test]
    fn calculate_totp_returns_positive() {
        let totp = calculate_totp(false);
        assert!(totp > 0, "TOTP should be positive (hours since epoch)");
    }

    #[test]
    fn calculate_totp_previous_differs_by_at_most_one() {
        let current = calculate_totp(false);
        let previous = calculate_totp(true);
        // previous_totp subtracts one interval, so previous >= current - 1
        assert!(
            current >= previous,
            "Current TOTP ({}) should be >= previous TOTP ({})",
            current,
            previous
        );
        assert!(
            current - previous <= 1,
            "Difference should be at most 1, got {}",
            current - previous
        );
    }

    #[test]
    fn delegate_hash_deterministic_same_params() {
        let address = "0xCCCC000000000000000000000000000000000000";
        let h1 = delegate_hash(address, false, false);
        let h2 = delegate_hash(address, false, false);
        assert_eq!(h1, h2, "Same parameters should produce same hash");
    }

    #[test]
    fn delegate_hash_different_address_different_hash() {
        let h1 = delegate_hash("0xAAAA000000000000000000000000000000000000", false, false);
        let h2 = delegate_hash("0xBBBB000000000000000000000000000000000000", false, false);
        assert_ne!(h1, h2, "Different addresses should produce different hashes");
    }

    #[test]
    fn personal_sign_hash_matches_ethereum_prefix() {
        // Verify the Ethereum personal_sign prefix is correct
        let msg = b"test message";
        let hash = personal_sign_hash(msg);

        // Manually compute: keccak256("\x19Ethereum Signed Message:\n12test message")
        use alloy_primitives::keccak256;
        let prefix = format!("\x19Ethereum Signed Message:\n{}", msg.len());
        let mut data = Vec::new();
        data.extend_from_slice(prefix.as_bytes());
        data.extend_from_slice(msg);
        let expected = *keccak256(&data);
        assert_eq!(hash, expected);
    }

    #[test]
    fn recover_signer_invalid_v_returns_error() {
        let hash = [0u8; 32];
        let mut sig = vec![0u8; 65];
        sig[64] = 99; // Invalid v value
        assert!(recover_signer(&hash, &sig).is_err());
    }
}
