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
}
