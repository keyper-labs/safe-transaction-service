use alloy_primitives::{keccak256, Address, B256, Bytes};
use k256::ecdsa::{RecoveryId, Signature as EcdsaSignature, VerifyingKey};

use crate::errors::SafeProtocolError;

#[derive(Debug, Clone, PartialEq)]
pub enum SafeSignatureType {
    Eoa,
    EthSign,
    ApprovedHash,
    Contract,
}

#[derive(Debug, Clone)]
pub struct SafeSignature {
    pub owner: Address,
    pub sig_type: SafeSignatureType,
    pub signature_bytes: Bytes, // the raw 65 bytes
}

impl SafeSignature {
    /// Parse concatenated Safe signatures bytes.
    /// Each signature is 65 bytes: r(32) + s(32) + v(1).
    /// Contract signatures (v=0) may have dynamic data appended after all static sigs.
    pub fn parse_signatures(
        raw: &[u8],
        safe_tx_hash: B256,
    ) -> Result<Vec<Self>, SafeProtocolError> {
        let mut result = Vec::new();
        let mut i = 0;

        while i + 65 <= raw.len() {
            let sig = &raw[i..i + 65];
            let r = B256::from_slice(&sig[0..32]);
            let s = B256::from_slice(&sig[32..64]);
            let v = sig[64];

            let (sig_type, owner) = match v {
                0 => {
                    // Contract signature: r contains owner address (right-aligned in 32 bytes)
                    let owner = Address::from_slice(&sig[12..32]); // last 20 bytes of r
                    (SafeSignatureType::Contract, owner)
                }
                1 => {
                    // Approved hash: r contains owner address
                    let owner = Address::from_slice(&sig[12..32]);
                    (SafeSignatureType::ApprovedHash, owner)
                }
                27 | 28 => {
                    // Standard ECDSA
                    let owner = recover_eoa(r, s, v, safe_tx_hash)?;
                    (SafeSignatureType::Eoa, owner)
                }
                v if v > 30 => {
                    // eth_sign: prepend Ethereum prefix, adjust v
                    let owner = recover_eth_sign(r, s, v - 4, safe_tx_hash)?;
                    (SafeSignatureType::EthSign, owner)
                }
                _ => {
                    return Err(SafeProtocolError::InvalidSignature(format!(
                        "Unknown v={v}"
                    )));
                }
            };

            result.push(SafeSignature {
                owner,
                sig_type,
                signature_bytes: Bytes::copy_from_slice(sig),
            });

            i += 65;
        }

        Ok(result)
    }
}

pub fn recover_eoa(r: B256, s: B256, v: u8, hash: B256) -> Result<Address, SafeProtocolError> {
    // recovery_id: 0 if v == 27, 1 if v == 28
    let recovery_id = v - 27;
    recover_with_id(r, s, recovery_id, hash)
}

pub fn recover_eth_sign(
    r: B256,
    s: B256,
    v: u8,
    hash: B256,
) -> Result<Address, SafeProtocolError> {
    // eth_sign prefixes the hash with "\x19Ethereum Signed Message:\n32"
    let prefix = b"\x19Ethereum Signed Message:\n32";
    let mut prefixed = Vec::with_capacity(prefix.len() + 32);
    prefixed.extend_from_slice(prefix);
    prefixed.extend_from_slice(hash.as_slice());
    let prefixed_hash = keccak256(&prefixed);
    let recovery_id = v - 27;
    recover_with_id(r, s, recovery_id, B256::from(prefixed_hash))
}

fn recover_with_id(
    r: B256,
    s: B256,
    recovery_id: u8,
    hash: B256,
) -> Result<Address, SafeProtocolError> {
    let mut sig_bytes = [0u8; 64];
    sig_bytes[..32].copy_from_slice(r.as_slice());
    sig_bytes[32..].copy_from_slice(s.as_slice());

    let sig =
        EcdsaSignature::from_slice(&sig_bytes).map_err(|_| SafeProtocolError::RecoveryFailed)?;
    let rid =
        RecoveryId::from_byte(recovery_id).ok_or(SafeProtocolError::RecoveryFailed)?;

    let verifying_key = VerifyingKey::recover_from_prehash(hash.as_slice(), &sig, rid)
        .map_err(|_| SafeProtocolError::RecoveryFailed)?;

    // Convert verifying key to Ethereum address (keccak256 of uncompressed pubkey, last 20 bytes)
    let pubkey = verifying_key.to_encoded_point(false);
    let pubkey_bytes = pubkey.as_bytes();
    // Skip the 0x04 prefix (1 byte), take the 64-byte uncompressed key
    let hash = keccak256(&pubkey_bytes[1..]);
    Ok(Address::from_slice(&hash[12..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_approved_hash_signature() {
        // v=1 (approved hash), r contains owner address padded to 32 bytes
        let owner = Address::from_slice(&hex::decode("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552").unwrap());
        let mut sig = [0u8; 65];
        // r: owner address right-padded in 32 bytes (12 zero bytes + 20 address bytes)
        sig[12..32].copy_from_slice(owner.as_slice());
        // s: unused (zeros)
        // v = 1
        sig[64] = 1;

        let hash = B256::ZERO;
        let parsed = SafeSignature::parse_signatures(&sig, hash).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].owner, owner);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::ApprovedHash);
    }

    #[test]
    fn parse_contract_signature() {
        // v=0 (contract signature), r contains owner address
        let owner = Address::from_slice(&hex::decode("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552").unwrap());
        let mut sig = [0u8; 65];
        sig[12..32].copy_from_slice(owner.as_slice());
        sig[64] = 0;

        let hash = B256::ZERO;
        let parsed = SafeSignature::parse_signatures(&sig, hash).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].owner, owner);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::Contract);
    }

    #[test]
    fn parse_empty_signatures() {
        let parsed = SafeSignature::parse_signatures(&[], B256::ZERO).unwrap();
        assert!(parsed.is_empty());
    }

    #[test]
    fn invalid_v_value_errors() {
        let mut sig = [0u8; 65];
        sig[64] = 5; // invalid v
        let result = SafeSignature::parse_signatures(&sig, B256::ZERO);
        assert!(result.is_err());
    }
}
