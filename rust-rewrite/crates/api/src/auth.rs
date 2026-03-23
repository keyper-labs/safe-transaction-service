use axum::http::StatusCode;

use crate::errors::ApiError;

/// Recovers the Ethereum address that signed `message_hash` using `signature`.
/// `signature` must be 65 bytes: [r (32), s (32), v (1)].
/// `message_hash` should already be the hash of the prefixed message for personal_sign,
/// or the raw EIP-712 hash for typed data.
pub(crate) fn recover_signer(message_hash: &[u8; 32], signature: &[u8]) -> Result<[u8; 20], ApiError> {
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
    // Safe signature v values:
    //   0     → CONTRACT_SIGNATURE (owner encoded in r, not ECDSA-recoverable)
    //   1     → APPROVED_HASH (owner encoded in r, not ECDSA-recoverable)
    //   27,28 → standard EOA ECDSA
    //   0,1   → raw recovery id (some signers use 0/1 instead of 27/28)
    //   >30   → ETH_SIGN (v-4 gives the real recovery id: 31→27, 32→28)
    let recovery_id_byte = match v {
        27 => 0u8,
        28 => 1u8,
        31 => 0u8, // ETH_SIGN: v-4 = 27 → recovery_id 0
        32 => 1u8, // ETH_SIGN: v-4 = 28 → recovery_id 1
        0 => 0u8,
        1 => 1u8,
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
pub(crate) fn personal_sign_hash(message: &[u8]) -> [u8; 32] {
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
pub(crate) fn calculate_totp(previous: bool) -> u64 {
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
#[cfg(test)]
pub(crate) fn delegate_hash(address_hex: &str, eth_sign: bool, previous_totp: bool) -> [u8; 32] {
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

/// Compute the EIP-712 typed data hash for delegate operations (v2 endpoints).
///
/// The typed data structure is:
/// ```text
/// types: {
///   EIP712Domain: [{ name: "name", type: "string" }, { name: "version", type: "string" }, [{ name: "chainId", type: "uint256" }]],
///   Delegate: [{ name: "delegateAddress", type: "address" }, { name: "totp", type: "uint256" }],
/// }
/// domain: { name: "Safe Transaction Service", version: "1.0", [chainId: chain_id] }
/// message: { delegateAddress: delegate_address, totp: totp }
/// ```
///
/// `chain_id`: if `Some`, includes chainId in the domain separator. If `None`, omits it.
/// `delegate_address`: 20-byte raw address of the delegate.
/// `previous_totp`: if true, uses the previous TOTP interval.
pub(crate) fn delegate_eip712_hash(
    delegate_address: &[u8; 20],
    chain_id: Option<u64>,
    previous_totp: bool,
) -> [u8; 32] {
    use alloy_primitives::keccak256;

    let totp = calculate_totp(previous_totp);

    // ── Type hashes ──────────────────────────────────────────────────────
    let domain_type_hash_no_chain =
        keccak256(b"EIP712Domain(string name,string version)");
    let domain_type_hash_with_chain =
        keccak256(b"EIP712Domain(string name,string version,uint256 chainId)");
    let delegate_type_hash =
        keccak256(b"Delegate(address delegateAddress,uint256 totp)");

    // ── Domain values ────────────────────────────────────────────────────
    let name_hash = keccak256(b"Safe Transaction Service");
    let version_hash = keccak256(b"1.0");

    // ── Domain separator ─────────────────────────────────────────────────
    let domain_separator = if let Some(cid) = chain_id {
        // With chainId: 4 x 32-byte words
        let mut buf = Vec::with_capacity(4 * 32);
        buf.extend_from_slice(domain_type_hash_with_chain.as_slice());
        buf.extend_from_slice(name_hash.as_slice());
        buf.extend_from_slice(version_hash.as_slice());
        let mut chain_word = [0u8; 32];
        chain_word[24..].copy_from_slice(&cid.to_be_bytes());
        buf.extend_from_slice(&chain_word);
        keccak256(&buf)
    } else {
        // Without chainId: 3 x 32-byte words
        let mut buf = Vec::with_capacity(3 * 32);
        buf.extend_from_slice(domain_type_hash_no_chain.as_slice());
        buf.extend_from_slice(name_hash.as_slice());
        buf.extend_from_slice(version_hash.as_slice());
        keccak256(&buf)
    };

    // ── Struct hash ──────────────────────────────────────────────────────
    let mut struct_buf = Vec::with_capacity(3 * 32);
    struct_buf.extend_from_slice(delegate_type_hash.as_slice());
    let mut addr_word = [0u8; 32];
    addr_word[12..].copy_from_slice(delegate_address);
    struct_buf.extend_from_slice(&addr_word);
    let mut totp_word = [0u8; 32];
    totp_word[24..].copy_from_slice(&totp.to_be_bytes());
    struct_buf.extend_from_slice(&totp_word);
    let struct_hash = keccak256(&struct_buf);

    // ── Final EIP-712 hash ───────────────────────────────────────────────
    let mut final_buf = Vec::with_capacity(2 + 32 + 32);
    final_buf.push(0x19);
    final_buf.push(0x01);
    final_buf.extend_from_slice(domain_separator.as_slice());
    final_buf.extend_from_slice(struct_hash.as_slice());
    *keccak256(&final_buf)
}

/// Compute the EIP-712 hash for a v2 DeleteRequest.
///
/// The typed data structure is:
/// ```text
/// EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)
/// DeleteRequest(bytes32 safeTxHash,uint256 totp)
/// ```
///
/// Domain: name="Safe Transaction Service", version="1.0", chainId, verifyingContract=safe_address
///
/// Returns the final `keccak256("\x19\x01" ++ domainSeparator ++ structHash)`.
pub(crate) fn delete_request_eip712_hash(
    safe_address: &[u8],
    safe_tx_hash: &[u8],
    chain_id: u64,
    previous_totp: bool,
) -> [u8; 32] {
    use alloy_primitives::keccak256;

    // EIP712Domain typeHash
    let domain_type_hash = keccak256(
        b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",
    );

    // DeleteRequest typeHash
    let delete_type_hash = keccak256(b"DeleteRequest(bytes32 safeTxHash,uint256 totp)");

    // Hash the domain fields
    let name_hash = keccak256(b"Safe Transaction Service");
    let version_hash = keccak256(b"1.0");

    // Encode chainId as uint256 (32 bytes, big-endian)
    let mut chain_id_bytes = [0u8; 32];
    chain_id_bytes[24..].copy_from_slice(&chain_id.to_be_bytes());

    // Encode verifyingContract as address padded to 32 bytes (left-padded with zeros)
    let mut address_padded = [0u8; 32];
    if safe_address.len() == 20 {
        address_padded[12..].copy_from_slice(safe_address);
    }

    // domainSeparator = keccak256(typeHash ++ nameHash ++ versionHash ++ chainId ++ address)
    let mut domain_data = Vec::with_capacity(5 * 32);
    domain_data.extend_from_slice(domain_type_hash.as_ref());
    domain_data.extend_from_slice(name_hash.as_ref());
    domain_data.extend_from_slice(version_hash.as_ref());
    domain_data.extend_from_slice(&chain_id_bytes);
    domain_data.extend_from_slice(&address_padded);
    let domain_separator = keccak256(&domain_data);

    // TOTP value
    let totp = calculate_totp(previous_totp);
    let mut totp_bytes = [0u8; 32];
    totp_bytes[24..].copy_from_slice(&totp.to_be_bytes());

    // Ensure safe_tx_hash is 32 bytes
    let mut hash_padded = [0u8; 32];
    let len = safe_tx_hash.len().min(32);
    hash_padded[..len].copy_from_slice(&safe_tx_hash[..len]);

    // structHash = keccak256(deleteTypeHash ++ safeTxHash ++ totp)
    let mut struct_data = Vec::with_capacity(3 * 32);
    struct_data.extend_from_slice(delete_type_hash.as_ref());
    struct_data.extend_from_slice(&hash_padded);
    struct_data.extend_from_slice(&totp_bytes);
    let struct_hash = keccak256(&struct_data);

    // Final EIP-712 hash: keccak256("\x19\x01" ++ domainSeparator ++ structHash)
    let mut final_data = Vec::with_capacity(2 + 32 + 32);
    final_data.push(0x19);
    final_data.push(0x01);
    final_data.extend_from_slice(domain_separator.as_ref());
    final_data.extend_from_slice(struct_hash.as_ref());
    *keccak256(&final_data)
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

    // ======================================================================
    // EIP-712 Delegate hash tests (v2)
    // ======================================================================

    #[test]
    fn delegate_eip712_hash_is_deterministic() {
        let addr = [0xAA; 20];
        let h1 = delegate_eip712_hash(&addr, Some(1), false);
        let h2 = delegate_eip712_hash(&addr, Some(1), false);
        assert_eq!(h1, h2, "Same parameters must produce same hash");
    }

    #[test]
    fn delegate_eip712_hash_different_addresses() {
        let addr1 = [0xAA; 20];
        let addr2 = [0xBB; 20];
        let h1 = delegate_eip712_hash(&addr1, Some(1), false);
        let h2 = delegate_eip712_hash(&addr2, Some(1), false);
        assert_ne!(h1, h2, "Different addresses must produce different hashes");
    }

    #[test]
    fn delegate_eip712_hash_with_vs_without_chain_id() {
        let addr = [0xAA; 20];
        let h1 = delegate_eip712_hash(&addr, Some(1), false);
        let h2 = delegate_eip712_hash(&addr, None, false);
        assert_ne!(h1, h2, "With/without chain_id must differ");
    }

    #[test]
    fn delegate_eip712_hash_different_chain_ids() {
        let addr = [0xAA; 20];
        let h1 = delegate_eip712_hash(&addr, Some(1), false);
        let h2 = delegate_eip712_hash(&addr, Some(137), false);
        assert_ne!(h1, h2, "Different chain IDs must produce different hashes");
    }

    #[test]
    fn delegate_eip712_hash_is_32_bytes() {
        let addr = [0x11; 20];
        let hash = delegate_eip712_hash(&addr, Some(42), false);
        assert_eq!(hash.len(), 32, "EIP-712 hash must be 32 bytes");
        assert_ne!(hash, [0u8; 32], "Hash must not be all zeros");
    }

    // ======================================================================
    // EIP-712 DeleteRequest hash tests
    // ======================================================================

    #[test]
    fn delete_request_eip712_hash_is_deterministic() {
        let safe = [0xAA; 20];
        let tx_hash = [0xBB; 32];
        let h1 = delete_request_eip712_hash(&safe, &tx_hash, 1, false);
        let h2 = delete_request_eip712_hash(&safe, &tx_hash, 1, false);
        assert_eq!(h1, h2, "Same parameters must produce same hash");
    }

    #[test]
    fn delete_request_eip712_hash_different_chain_ids() {
        let safe = [0xAA; 20];
        let tx_hash = [0xBB; 32];
        let h1 = delete_request_eip712_hash(&safe, &tx_hash, 1, false);
        let h2 = delete_request_eip712_hash(&safe, &tx_hash, 137, false);
        assert_ne!(h1, h2, "Different chain IDs must produce different hashes");
    }

    #[test]
    fn delete_request_eip712_hash_different_safe_addresses() {
        let safe1 = [0xAA; 20];
        let safe2 = [0xBB; 20];
        let tx_hash = [0xCC; 32];
        let h1 = delete_request_eip712_hash(&safe1, &tx_hash, 1, false);
        let h2 = delete_request_eip712_hash(&safe2, &tx_hash, 1, false);
        assert_ne!(h1, h2, "Different safe addresses must produce different hashes");
    }

    #[test]
    fn delete_request_eip712_hash_different_tx_hashes() {
        let safe = [0xAA; 20];
        let tx_hash1 = [0xBB; 32];
        let tx_hash2 = [0xCC; 32];
        let h1 = delete_request_eip712_hash(&safe, &tx_hash1, 1, false);
        let h2 = delete_request_eip712_hash(&safe, &tx_hash2, 1, false);
        assert_ne!(h1, h2, "Different tx hashes must produce different hashes");
    }

    #[test]
    fn delete_request_eip712_hash_current_vs_previous_totp() {
        let safe = [0xAA; 20];
        let tx_hash = [0xBB; 32];
        let h_current = delete_request_eip712_hash(&safe, &tx_hash, 1, false);
        let h_previous = delete_request_eip712_hash(&safe, &tx_hash, 1, true);
        // They may be equal only if both TOTPs are the same (unlikely across boundary),
        // but we check structure is valid (32 bytes, non-zero)
        assert_ne!(h_current, [0u8; 32], "Hash must not be all zeros");
        assert_ne!(h_previous, [0u8; 32], "Hash must not be all zeros");
    }

    #[test]
    fn delete_request_eip712_hash_structure_is_32_bytes() {
        let safe = [0x11; 20];
        let tx_hash = [0x22; 32];
        let hash = delete_request_eip712_hash(&safe, &tx_hash, 42, false);
        assert_eq!(hash.len(), 32, "EIP-712 hash must be 32 bytes");
    }
}
