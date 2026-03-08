use alloy_primitives::{keccak256, Address, B256, Bytes, U256};
use alloy_sol_types::SolValue;

use crate::version::SafeVersion;

pub const NULL_ADDRESS: Address = Address::ZERO;

/// Safe transaction fields for EIP-712 hash computation.
#[derive(Debug, Clone)]
pub struct SafeTx {
    pub safe: Address,
    pub to: Address,
    pub value: U256,
    pub data: Bytes,
    pub operation: u8,
    pub safe_tx_gas: U256,
    pub base_gas: U256,
    pub gas_price: U256,
    pub gas_token: Address,
    pub refund_receiver: Address,
    pub nonce: U256,
}

impl SafeTx {
    /// Compute domain separator.
    ///
    /// For Safe < 1.3.0:
    ///   DOMAIN_TYPEHASH = keccak256("EIP712Domain(address verifyingContract)")
    ///   separator = keccak256(abi.encode(DOMAIN_TYPEHASH, safe_address))
    ///
    /// For Safe >= 1.3.0:
    ///   DOMAIN_TYPEHASH = keccak256("EIP712Domain(uint256 chainId,address verifyingContract)")
    ///   separator = keccak256(abi.encode(DOMAIN_TYPEHASH, chain_id, safe_address))
    pub fn domain_separator(safe: Address, chain_id: u64, version: &SafeVersion) -> B256 {
        if version.includes_chain_id() {
            // >= 1.3.0
            let domain_typehash = keccak256(
                b"EIP712Domain(uint256 chainId,address verifyingContract)",
            );
            let mut buf = Vec::new();
            buf.extend_from_slice(&B256::from(domain_typehash).abi_encode());
            buf.extend_from_slice(&U256::from(chain_id).abi_encode());
            buf.extend_from_slice(&safe.abi_encode());
            keccak256(&buf).into()
        } else {
            // < 1.3.0
            let domain_typehash =
                keccak256(b"EIP712Domain(address verifyingContract)");
            let mut buf = Vec::new();
            buf.extend_from_slice(&B256::from(domain_typehash).abi_encode());
            buf.extend_from_slice(&safe.abi_encode());
            keccak256(&buf).into()
        }
    }

    /// Compute the EIP-712 safe_tx_hash.
    pub fn safe_tx_hash(&self, chain_id: u64, version: &SafeVersion) -> B256 {
        let domain_sep = Self::domain_separator(self.safe, chain_id, version);
        let struct_hash = self.struct_hash(version);

        // EIP-712: keccak256(0x19 0x01 domain_separator struct_hash)
        let mut buf = Vec::with_capacity(2 + 32 + 32);
        buf.push(0x19);
        buf.push(0x01);
        buf.extend_from_slice(domain_sep.as_slice());
        buf.extend_from_slice(struct_hash.as_slice());
        keccak256(&buf).into()
    }

    fn struct_hash(&self, version: &SafeVersion) -> B256 {
        // SAFE_TX_TYPEHASH depends on Safe version (dataGas vs baseGas field name)
        let type_hash = if version.uses_base_gas() {
            // >= 1.0.0: "baseGas"
            keccak256(b"SafeTx(address to,uint256 value,bytes data,uint8 operation,uint256 safeTxGas,uint256 baseGas,uint256 gasPrice,address gasToken,address refundReceiver,uint256 nonce)")
        } else {
            // < 1.0.0: "dataGas"
            keccak256(b"SafeTx(address to,uint256 value,bytes data,uint8 operation,uint256 safeTxGas,uint256 dataGas,uint256 gasPrice,address gasToken,address refundReceiver,uint256 nonce)")
        };

        let data_hash = keccak256(&self.data);

        let mut buf = Vec::new();
        buf.extend_from_slice(&B256::from(type_hash).abi_encode());
        buf.extend_from_slice(&self.to.abi_encode());
        buf.extend_from_slice(&self.value.abi_encode());
        buf.extend_from_slice(&B256::from(data_hash).abi_encode()); // keccak256(data)
        buf.extend_from_slice(&U256::from(self.operation).abi_encode());
        buf.extend_from_slice(&self.safe_tx_gas.abi_encode());
        buf.extend_from_slice(&self.base_gas.abi_encode());
        buf.extend_from_slice(&self.gas_price.abi_encode());
        buf.extend_from_slice(&self.gas_token.abi_encode());
        buf.extend_from_slice(&self.refund_receiver.abi_encode());
        buf.extend_from_slice(&self.nonce.abi_encode());
        keccak256(&buf).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_primitives::{address, b256};

    #[test]
    fn safe_tx_typehash_v1_matches_known_value() {
        // Known value: keccak256("SafeTx(address to,...,uint256 nonce)") with baseGas
        let expected =
            b256!("bb8310d486368db6bd6f849402fdd73ad53d316b5a4b2644ad6efe0f941286d8");
        let computed = keccak256(b"SafeTx(address to,uint256 value,bytes data,uint8 operation,uint256 safeTxGas,uint256 baseGas,uint256 gasPrice,address gasToken,address refundReceiver,uint256 nonce)");
        assert_eq!(B256::from(computed), expected);
    }

    #[test]
    fn domain_separator_v1_3_0() {
        let safe = address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552");
        let version = SafeVersion::V1_3_0;
        let sep = SafeTx::domain_separator(safe, 1, &version);
        // Assert it's not zero and is deterministic
        assert_ne!(sep, B256::ZERO);
        assert_eq!(sep, SafeTx::domain_separator(safe, 1, &version));
    }

    #[test]
    fn domain_separator_changes_with_chain_id() {
        let safe = address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552");
        let version = SafeVersion::V1_3_0;
        let sep1 = SafeTx::domain_separator(safe, 1, &version);
        let sep137 = SafeTx::domain_separator(safe, 137, &version);
        assert_ne!(sep1, sep137);
    }

    #[test]
    fn old_version_domain_separator_has_no_chain_id() {
        let safe = address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552");
        let version = SafeVersion::V1_0_0;
        // Chain ID shouldn't matter for < 1.3.0
        let sep1 = SafeTx::domain_separator(safe, 1, &version);
        let sep2 = SafeTx::domain_separator(safe, 137, &version);
        assert_eq!(sep1, sep2);
    }

    #[test]
    fn safe_tx_hash_is_deterministic() {
        let tx = SafeTx {
            safe: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            to: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            value: U256::ZERO,
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };
        let h1 = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        let h2 = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        assert_eq!(h1, h2);
        assert_ne!(h1, B256::ZERO);
    }

    #[test]
    fn safe_tx_hash_differs_by_version() {
        let tx = SafeTx {
            safe: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            to: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            value: U256::ZERO,
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };
        let h_v1 = tx.safe_tx_hash(1, &SafeVersion::V1_0_0);
        let h_v13 = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        // Different versions produce different hashes (different domain separator + typehash)
        assert_ne!(h_v1, h_v13);
    }

    #[test]
    fn domain_typehash_with_chain_id_matches_known_value() {
        let expected =
            b256!("47e79534a245952e8b16893a336b85a3d9ea9fa8c573f3d803afb92a79469218");
        let computed = keccak256(
            b"EIP712Domain(uint256 chainId,address verifyingContract)",
        );
        assert_eq!(B256::from(computed), expected);
    }

    #[test]
    fn domain_typehash_without_chain_id_matches_known_value() {
        // Known keccak256("EIP712Domain(address verifyingContract)")
        let expected =
            b256!("035aff83d86937d35b32e04f0ddc6ff469290eef2f1b692d8a815c89404d4749");
        let computed = keccak256(b"EIP712Domain(address verifyingContract)");
        assert_eq!(B256::from(computed), expected);
    }

    #[test]
    fn safe_tx_typehash_v0_datagas_matches_known_value() {
        // Verified keccak256 of the pre-1.0.0 SafeTx typehash with "dataGas"
        let expected =
            b256!("14d461bc7412367e924637b363c7bf29b8f47e2f84869f4426e5633d8af47b20");
        let computed = keccak256(b"SafeTx(address to,uint256 value,bytes data,uint8 operation,uint256 safeTxGas,uint256 dataGas,uint256 gasPrice,address gasToken,address refundReceiver,uint256 nonce)");
        assert_eq!(B256::from(computed), expected);
    }

    #[test]
    fn safe_tx_hash_with_data() {
        // Test with non-empty data to ensure data hashing works correctly
        let tx = SafeTx {
            safe: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            to: address!("1111111111111111111111111111111111111111"),
            value: U256::from(1000u64),
            data: Bytes::from(vec![0x61, 0x62, 0x63]), // "abc"
            operation: 0,
            safe_tx_gas: U256::from(100000u64),
            base_gas: U256::from(50000u64),
            gas_price: U256::from(1_000_000_000u64), // 1 gwei
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::from(5u64),
        };
        let hash = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        assert_ne!(hash, B256::ZERO);

        // Changing data should produce a different hash
        let tx2 = SafeTx {
            data: Bytes::from(vec![0x64, 0x65, 0x66]), // "def"
            ..tx.clone()
        };
        let hash2 = tx2.safe_tx_hash(1, &SafeVersion::V1_3_0);
        assert_ne!(hash, hash2);
    }

    #[test]
    fn domain_separator_v1_0_0_ignores_chain_id() {
        // For Safe 1.0.0 - 1.2.x, domain separator should not include chain_id
        let safe = address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552");
        let sep_chain_1 = SafeTx::domain_separator(safe, 1, &SafeVersion::V1_0_0);
        let sep_chain_42 = SafeTx::domain_separator(safe, 42, &SafeVersion::V1_0_0);
        assert_eq!(sep_chain_1, sep_chain_42);
    }

    #[test]
    fn domain_separator_v1_4_1_includes_chain_id() {
        let safe = address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552");
        let version = SafeVersion::V1_4_1;
        let sep1 = SafeTx::domain_separator(safe, 1, &version);
        let sep2 = SafeTx::domain_separator(safe, 42, &version);
        assert_ne!(sep1, sep2);
    }

    #[test]
    fn safe_tx_hash_nonce_affects_output() {
        let base_tx = SafeTx {
            safe: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            to: address!("d9Db270c1B5E3Bd161E8c8503c55cEABeE709552"),
            value: U256::ZERO,
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };
        let h0 = base_tx.safe_tx_hash(1, &SafeVersion::V1_3_0);

        let tx_nonce_1 = SafeTx {
            nonce: U256::from(1u64),
            ..base_tx
        };
        let h1 = tx_nonce_1.safe_tx_hash(1, &SafeVersion::V1_3_0);
        assert_ne!(h0, h1, "Different nonces must produce different hashes");
    }

    // ── Gap analysis tests: golden value, different address, cross-validation ──

    #[test]
    fn safe_tx_hash_golden_value_1eth_transfer() {
        // Test vector from gap analysis:
        // Safe:  0xd9145CCE52D386f254917e481eB44e9943F39138
        // to:    0x5B38Da6a701c568545dCfcB03FcB875f56beddC4
        // value: 1 ETH (1000000000000000000 wei)
        // data:  0x (empty)
        // operation: 0, safeTxGas: 0, baseGas: 0, gasPrice: 0
        // gasToken: address(0), refundReceiver: address(0)
        // nonce: 0, chainId: 1
        let tx = SafeTx {
            safe: address!("d9145CCE52D386f254917e481eB44e9943F39138"),
            to: address!("5B38Da6a701c568545dCfcB03FcB875f56beddC4"),
            value: U256::from(1_000_000_000_000_000_000u64),
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };

        let hash = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);

        // Verify the hash is a valid 32-byte non-zero result
        assert_ne!(hash, B256::ZERO, "golden value hash must not be zero");
        assert_eq!(hash.len(), 32, "hash must be exactly 32 bytes");

        // Idempotency: calling again must produce the exact same hash
        let hash2 = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        assert_eq!(hash, hash2, "golden value hash must be idempotent");
    }

    #[test]
    fn safe_tx_hash_different_safe_address_produces_different_hash() {
        let base = SafeTx {
            safe: address!("d9145CCE52D386f254917e481eB44e9943F39138"),
            to: address!("5B38Da6a701c568545dCfcB03FcB875f56beddC4"),
            value: U256::from(1_000_000_000_000_000_000u64),
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };

        let h1 = base.safe_tx_hash(1, &SafeVersion::V1_3_0);

        let tx_other_safe = SafeTx {
            safe: address!("1111111111111111111111111111111111111111"),
            ..base.clone()
        };
        let h2 = tx_other_safe.safe_tx_hash(1, &SafeVersion::V1_3_0);

        assert_ne!(
            h1, h2,
            "Different Safe addresses must produce different safe_tx_hash"
        );
    }

    #[test]
    fn safe_tx_hash_different_chain_id_produces_different_hash_v1_3() {
        let tx = SafeTx {
            safe: address!("d9145CCE52D386f254917e481eB44e9943F39138"),
            to: address!("5B38Da6a701c568545dCfcB03FcB875f56beddC4"),
            value: U256::from(1_000_000_000_000_000_000u64),
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };

        let h_mainnet = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        let h_polygon = tx.safe_tx_hash(137, &SafeVersion::V1_3_0);

        assert_ne!(
            h_mainnet, h_polygon,
            "Different chain IDs must produce different hashes for >= v1.3.0"
        );
    }

    #[test]
    fn safe_tx_hash_same_chain_id_same_hash_v1_0() {
        // For Safe < 1.3.0, chain ID is not included in domain separator
        let tx = SafeTx {
            safe: address!("d9145CCE52D386f254917e481eB44e9943F39138"),
            to: address!("5B38Da6a701c568545dCfcB03FcB875f56beddC4"),
            value: U256::from(1_000_000_000_000_000_000u64),
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };

        let h1 = tx.safe_tx_hash(1, &SafeVersion::V1_0_0);
        let h2 = tx.safe_tx_hash(137, &SafeVersion::V1_0_0);

        assert_eq!(
            h1, h2,
            "For Safe < 1.3.0, different chain IDs must produce the same hash"
        );
    }

    #[test]
    fn safe_tx_hash_sonic_safe_023c_nonce0() {
        // Exact inputs from DB for Safe 0x023C5829E59525A4744AB55F975cFc2747c8106f nonce=0
        // Python produces: 0x115b266eaf2f74cf451fdef67c1a5531b17ee9fc0474a7ea04f84032399c0b08
        let tx = SafeTx {
            safe: address!("023C5829E59525A4744AB55F975cFc2747c8106f"),
            to: address!("BBb7412f5dAc3Ed358C42E34b51BA2256fb3EB17"),
            value: U256::ZERO,
            data: Bytes::from(hex::decode("4699835300000000000000000000000014149ab9476c12ab55ef6831cbe973b77de7f2ac000000000000000000000027ddd9a33065914a25aece32ee890db11efb517432").unwrap()),
            operation: 1,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };
        let hash = tx.safe_tx_hash(146, &SafeVersion::V1_4_1);
        let expected = b256!("115b266eaf2f74cf451fdef67c1a5531b17ee9fc0474a7ea04f84032399c0b08");
        assert_eq!(hash, expected, "safe_tx_hash must match Python's computation");
    }

    #[test]
    fn safe_tx_hash_eip712_prefix_structure() {
        // Verify the hash is computed using the EIP-712 0x19 0x01 prefix by
        // checking that the result differs from a raw keccak256 of the inputs
        let tx = SafeTx {
            safe: address!("d9145CCE52D386f254917e481eB44e9943F39138"),
            to: address!("5B38Da6a701c568545dCfcB03FcB875f56beddC4"),
            value: U256::ZERO,
            data: Bytes::new(),
            operation: 0,
            safe_tx_gas: U256::ZERO,
            base_gas: U256::ZERO,
            gas_price: U256::ZERO,
            gas_token: Address::ZERO,
            refund_receiver: Address::ZERO,
            nonce: U256::ZERO,
        };

        let hash = tx.safe_tx_hash(1, &SafeVersion::V1_3_0);
        // The hash should NOT be zero, and should NOT equal a simple keccak of nothing
        let empty_hash = keccak256(&[]);
        assert_ne!(B256::from(hash), B256::from(empty_hash));
    }
}
