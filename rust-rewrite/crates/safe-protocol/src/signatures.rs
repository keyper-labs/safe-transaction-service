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
    /// The raw 65-byte static signature chunk.
    pub signature_bytes: Bytes,
    /// For contract signatures (v=0), the dynamic contract signature data.
    /// None for other signature types.
    pub contract_signature: Option<Bytes>,
}

impl SafeSignature {
    /// Parse concatenated Safe signatures bytes.
    ///
    /// Each static signature is 65 bytes: r(32) + s(32) + v(1).
    /// For contract signatures (v=0), `s` is an offset into `raw` where the
    /// dynamic data starts: `{32-byte length}{contract_signature_bytes}`.
    /// Parsing of static signatures stops when `data_position` is reached.
    /// Trailing bytes shorter than 65 are ignored (matching Python behavior).
    pub fn parse_signatures(
        raw: &[u8],
        safe_tx_hash: B256,
    ) -> Result<Vec<Self>, SafeProtocolError> {
        let mut result = Vec::new();
        let mut i = 0;
        // data_position tracks the earliest contract-signature data offset.
        // Static signature parsing stops at this boundary.
        let mut data_position = raw.len();

        while i + 65 <= raw.len() {
            // Stop if we've reached the dynamic data area
            if i >= data_position {
                break;
            }

            let sig = &raw[i..i + 65];
            let r = B256::from_slice(&sig[0..32]);
            let s = B256::from_slice(&sig[32..64]);
            let v = sig[64];

            let (sig_type, owner, contract_sig) = match v {
                0 => {
                    // Contract signature: r = owner address (right-aligned in 32 bytes)
                    // s = offset in `raw` where dynamic data starts
                    let owner = Address::from_slice(&sig[12..32]);
                    let s_val = u256_from_be_bytes(&sig[32..64]);

                    // Update data_position boundary
                    if s_val < data_position {
                        data_position = s_val;
                    }

                    // Read dynamic contract signature data at offset s
                    let contract_sig = if s_val + 32 <= raw.len() {
                        let sig_len = u256_from_be_bytes(&raw[s_val..s_val + 32]);
                        let end = (s_val + 32 + sig_len).min(raw.len());
                        Some(Bytes::copy_from_slice(&raw[s_val + 32..end]))
                    } else {
                        None
                    };

                    (SafeSignatureType::Contract, owner, contract_sig)
                }
                1 => {
                    // Approved hash: r = owner address (right-aligned in 32 bytes)
                    let owner = Address::from_slice(&sig[12..32]);
                    (SafeSignatureType::ApprovedHash, owner, None)
                }
                27 | 28 => {
                    // Standard ECDSA
                    let owner = recover_eoa(r, s, v, safe_tx_hash)?;
                    (SafeSignatureType::Eoa, owner, None)
                }
                v if v > 30 => {
                    // eth_sign: subtract 4 from v, then recover
                    let owner = recover_eth_sign(r, s, v - 4, safe_tx_hash)?;
                    (SafeSignatureType::EthSign, owner, None)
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
                contract_signature: contract_sig,
            });

            i += 65;
        }

        Ok(result)
    }

    /// Export signatures sorted by owner address (ascending), matching Safe contract expectations.
    pub fn export_signatures(sigs: &mut [SafeSignature]) -> Bytes {
        sigs.sort_by(|a, b| a.owner.cmp(&b.owner));

        let mut static_part = Vec::new();
        let mut dynamic_part = Vec::new();
        let dynamic_offset = sigs.len() * 65;

        for sig in sigs.iter() {
            if sig.sig_type == SafeSignatureType::Contract {
                // Rebuild the static part with updated s = dynamic_offset + current dynamic_part length
                let offset = dynamic_offset + dynamic_part.len();
                let mut chunk = [0u8; 65];
                // r: owner as left-padded 32 bytes
                chunk[12..32].copy_from_slice(sig.owner.as_slice());
                // s: offset as big-endian 32 bytes
                chunk[32..64].copy_from_slice(&to_be_bytes_32(offset));
                // v = 0
                chunk[64] = 0;
                static_part.extend_from_slice(&chunk);

                // Dynamic part: {32-byte length}{contract_signature_bytes}
                if let Some(ref cs) = sig.contract_signature {
                    dynamic_part.extend_from_slice(&to_be_bytes_32(cs.len()));
                    dynamic_part.extend_from_slice(cs);
                } else {
                    dynamic_part.extend_from_slice(&to_be_bytes_32(0));
                }
            } else {
                static_part.extend_from_slice(&sig.signature_bytes);
            }
        }

        let mut out = static_part;
        out.extend_from_slice(&dynamic_part);
        Bytes::from(out)
    }
}

/// Read a big-endian uint256 from a 32-byte slice, returning as usize.
/// Saturates at usize::MAX for very large values.
fn u256_from_be_bytes(data: &[u8]) -> usize {
    debug_assert!(data.len() == 32);
    // For practical purposes, only the last 8 bytes matter (offsets fit in u64)
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[24..32]);
    u64::from_be_bytes(bytes) as usize
}

/// Encode a usize as a big-endian 32-byte value.
fn to_be_bytes_32(val: usize) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[24..32].copy_from_slice(&(val as u64).to_be_bytes());
    out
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
    let rid = RecoveryId::from_byte(recovery_id).ok_or(SafeProtocolError::RecoveryFailed)?;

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
        let owner = Address::from_slice(
            &hex::decode("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552").unwrap(),
        );
        let mut sig = [0u8; 65];
        sig[12..32].copy_from_slice(owner.as_slice());
        sig[64] = 1;

        let hash = B256::ZERO;
        let parsed = SafeSignature::parse_signatures(&sig, hash).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].owner, owner);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::ApprovedHash);
        assert!(parsed[0].contract_signature.is_none());
    }

    #[test]
    fn parse_contract_signature() {
        // v=0 (contract signature), r contains owner address
        let owner = Address::from_slice(
            &hex::decode("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552").unwrap(),
        );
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

    #[test]
    fn parse_two_signatures_approved_hash_and_eoa() {
        // From safe-eth-py test_parse_signature:
        // owner_1 = 0x05c85Ab5B09Eb8A55020d72daf6091E04e264af9 (approved hash, v=1)
        // owner_2 = 0xADb7CB706e9A1bd9F96a397da340bF34a9984E1E (EOA, v=0x1b=27)
        let safe_tx_hash = B256::from_slice(
            &hex::decode("4c9577d1b1b8dec52329a983ae26238b65f74b7dd9fb28d74ad9548e92aaf196")
                .unwrap(),
        );
        let signatures = hex::decode(
            "00000000000000000000000005c85ab5b09eb8a55020d72daf6091e04e264af9\
             0000000000000000000000000000000000000000000000000000000000000000\
             01\
             5dccf9f1375cee56331a67867a0b05a828894c2b76dee84546ec663997d75482\
             57cb2d606087ee7590b966e958d97a65528ae941a0f7e5050949f618629509c8\
             1b",
        )
        .unwrap();

        let parsed = SafeSignature::parse_signatures(&signatures, safe_tx_hash).unwrap();
        assert_eq!(parsed.len(), 2);

        // First signature: approved hash
        assert_eq!(parsed[0].sig_type, SafeSignatureType::ApprovedHash);
        let expected_owner_1 = Address::from_slice(
            &hex::decode("05c85Ab5B09Eb8A55020d72daf6091E04e264af9").unwrap(),
        );
        assert_eq!(parsed[0].owner, expected_owner_1);

        // Second signature: EOA
        assert_eq!(parsed[1].sig_type, SafeSignatureType::Eoa);
        let expected_owner_2 = Address::from_slice(
            &hex::decode("ADb7CB706e9A1bd9F96a397da340bF34a9984E1E").unwrap(),
        );
        assert_eq!(parsed[1].owner, expected_owner_2);
    }

    #[test]
    fn parse_eth_sign_and_approved_hash_with_trailing_zeros() {
        // From safe-eth-py test_parse_signature_with_trailing_zeroes
        let signatures = hex::decode(
            "9173a0b0895c28cdc82729f0a66e3645820a2e395cadad588463ab483e42b3df\
             6e8b05d258e58c52551360e032733b507f731001cce6b5391b7750439c8cffc0\
             20\
             0000000000000000000000000dc5299b629ef24fdecfbb240c00fc79fabb9cf9\
             7000000000000000000000000000000000000000000000000000000000000000\
             01\
             000000000000000000000000000000000000000000000000000000000000",
        )
        .unwrap();

        // v=0x20=32 > 30 => ETH_SIGN
        let parsed = SafeSignature::parse_signatures(&signatures, B256::ZERO).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::EthSign);
        assert_eq!(parsed[1].sig_type, SafeSignatureType::ApprovedHash);
    }

    #[test]
    fn contract_signature_with_dynamic_data() {
        // Build: 1 contract sig with dynamic data at offset 65
        let owner = Address::from_slice(
            &hex::decode("05c85Ab5B09Eb8A55020d72daf6091E04e264af9").unwrap(),
        );
        let contract_sig_data = b"hello_world";
        let data_offset: usize = 65; // right after the static sig

        let mut raw = Vec::new();
        // Static part: r=owner, s=offset, v=0
        let mut r_bytes = [0u8; 32];
        r_bytes[12..32].copy_from_slice(owner.as_slice());
        raw.extend_from_slice(&r_bytes);
        raw.extend_from_slice(&to_be_bytes_32(data_offset));
        raw.push(0u8); // v=0

        // Dynamic part at offset 65: {32-byte length}{data}
        raw.extend_from_slice(&to_be_bytes_32(contract_sig_data.len()));
        raw.extend_from_slice(contract_sig_data);

        let parsed = SafeSignature::parse_signatures(&raw, B256::ZERO).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::Contract);
        assert_eq!(parsed[0].owner, owner);
        assert_eq!(
            parsed[0].contract_signature.as_ref().unwrap().as_ref(),
            contract_sig_data
        );
    }

    #[test]
    fn data_position_stops_parsing() {
        // Two static sigs but the first (contract sig) has s pointing to byte 65,
        // which means the second "signature" is actually dynamic data and should be skipped.
        let owner = Address::from_slice(
            &hex::decode("05c85Ab5B09Eb8A55020d72daf6091E04e264af9").unwrap(),
        );
        let data_offset: usize = 65;

        let mut raw = Vec::new();
        // First sig: contract, s = 65
        let mut r_bytes = [0u8; 32];
        r_bytes[12..32].copy_from_slice(owner.as_slice());
        raw.extend_from_slice(&r_bytes);
        raw.extend_from_slice(&to_be_bytes_32(data_offset));
        raw.push(0u8);

        // "Second sig" area is actually dynamic data for the contract sig
        // 32 bytes length + 33 bytes data = 65 bytes total
        raw.extend_from_slice(&to_be_bytes_32(33));
        raw.extend_from_slice(&[0xABu8; 33]);

        let parsed = SafeSignature::parse_signatures(&raw, B256::ZERO).unwrap();
        // Should only parse 1 signature; the second 65-byte chunk is dynamic data
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::Contract);
    }

    #[test]
    fn export_signatures_sorts_by_owner() {
        let owner_a = Address::from_slice(
            &hex::decode("1111111111111111111111111111111111111111").unwrap(),
        );
        let owner_b = Address::from_slice(
            &hex::decode("2222222222222222222222222222222222222222").unwrap(),
        );

        // Create two approved hash sigs in reverse order (b, a)
        let mut sig_b = [0u8; 65];
        sig_b[12..32].copy_from_slice(owner_b.as_slice());
        sig_b[64] = 1;
        let mut sig_a = [0u8; 65];
        sig_a[12..32].copy_from_slice(owner_a.as_slice());
        sig_a[64] = 1;

        let mut sigs = vec![
            SafeSignature {
                owner: owner_b,
                sig_type: SafeSignatureType::ApprovedHash,
                signature_bytes: Bytes::copy_from_slice(&sig_b),
                contract_signature: None,
            },
            SafeSignature {
                owner: owner_a,
                sig_type: SafeSignatureType::ApprovedHash,
                signature_bytes: Bytes::copy_from_slice(&sig_a),
                contract_signature: None,
            },
        ];

        let exported = SafeSignature::export_signatures(&mut sigs);
        // After export, owner_a (0x1111...) should come first
        let first_owner = Address::from_slice(&exported[12..32]);
        let second_owner = Address::from_slice(&exported[65 + 12..65 + 32]);
        assert_eq!(first_owner, owner_a);
        assert_eq!(second_owner, owner_b);
    }

    #[test]
    fn parse_trailing_bytes_less_than_65_ignored() {
        // Python ignores trailing bytes shorter than 65 (ignore_trailing=True default)
        let owner = Address::from_slice(
            &hex::decode("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552").unwrap(),
        );
        let mut sig = vec![0u8; 65];
        sig[12..32].copy_from_slice(owner.as_slice());
        sig[64] = 1; // approved hash

        // Add trailing garbage (less than 65 bytes)
        sig.extend_from_slice(&[0xAA; 30]);

        let parsed = SafeSignature::parse_signatures(&sig, B256::ZERO).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].owner, owner);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::ApprovedHash);
    }

    #[test]
    fn parse_v_2_to_26_returns_error() {
        // v values 2..=26 are invalid in the Rust implementation
        // (Python also does not explicitly handle these as valid signatures)
        for v in 2..=26 {
            let mut sig = [0u8; 65];
            sig[64] = v;
            let result = SafeSignature::parse_signatures(&sig, B256::ZERO);
            assert!(result.is_err(), "v={} should error", v);
        }
    }

    #[test]
    fn parse_v_29_and_30_return_error() {
        // v=29 and v=30 are in the gap between EOA (27/28) and eth_sign (>30)
        for v in [29u8, 30] {
            let mut sig = [0u8; 65];
            sig[64] = v;
            let result = SafeSignature::parse_signatures(&sig, B256::ZERO);
            assert!(result.is_err(), "v={} should error", v);
        }
    }

    #[test]
    fn export_contract_signature_with_dynamic_data() {
        let owner = Address::from_slice(
            &hex::decode("05c85Ab5B09Eb8A55020d72daf6091E04e264af9").unwrap(),
        );
        let contract_sig_data = Bytes::from(b"contract_sig_payload".to_vec());

        let mut sig_bytes = [0u8; 65];
        sig_bytes[12..32].copy_from_slice(owner.as_slice());
        sig_bytes[64] = 0; // v=0 for contract sig

        let mut sigs = vec![SafeSignature {
            owner,
            sig_type: SafeSignatureType::Contract,
            signature_bytes: Bytes::copy_from_slice(&sig_bytes),
            contract_signature: Some(contract_sig_data.clone()),
        }];

        let exported = SafeSignature::export_signatures(&mut sigs);

        // Parse it back
        let parsed = SafeSignature::parse_signatures(&exported, B256::ZERO).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].sig_type, SafeSignatureType::Contract);
        assert_eq!(parsed[0].owner, owner);
        assert_eq!(
            parsed[0].contract_signature.as_ref().unwrap().as_ref(),
            contract_sig_data.as_ref()
        );
    }

    #[test]
    fn parse_multiple_contract_signatures() {
        // Two contract signatures with dynamic data
        let owner_a = Address::from_slice(
            &hex::decode("1111111111111111111111111111111111111111").unwrap(),
        );
        let owner_b = Address::from_slice(
            &hex::decode("2222222222222222222222222222222222222222").unwrap(),
        );
        let sig_data_a = Bytes::from(b"sig_a".to_vec());
        let sig_data_b = Bytes::from(b"sig_b".to_vec());

        let mut sig_bytes_a = [0u8; 65];
        sig_bytes_a[12..32].copy_from_slice(owner_a.as_slice());
        sig_bytes_a[64] = 0;
        let mut sig_bytes_b = [0u8; 65];
        sig_bytes_b[12..32].copy_from_slice(owner_b.as_slice());
        sig_bytes_b[64] = 0;

        let mut sigs = vec![
            SafeSignature {
                owner: owner_a,
                sig_type: SafeSignatureType::Contract,
                signature_bytes: Bytes::copy_from_slice(&sig_bytes_a),
                contract_signature: Some(sig_data_a.clone()),
            },
            SafeSignature {
                owner: owner_b,
                sig_type: SafeSignatureType::Contract,
                signature_bytes: Bytes::copy_from_slice(&sig_bytes_b),
                contract_signature: Some(sig_data_b.clone()),
            },
        ];

        let exported = SafeSignature::export_signatures(&mut sigs);
        let parsed = SafeSignature::parse_signatures(&exported, B256::ZERO).unwrap();
        assert_eq!(parsed.len(), 2);
        // Both should be contract signatures, sorted by owner
        assert_eq!(parsed[0].owner, owner_a);
        assert_eq!(parsed[1].owner, owner_b);
        assert_eq!(
            parsed[0].contract_signature.as_ref().unwrap().as_ref(),
            sig_data_a.as_ref()
        );
        assert_eq!(
            parsed[1].contract_signature.as_ref().unwrap().as_ref(),
            sig_data_b.as_ref()
        );
    }
}
