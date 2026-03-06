use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

/// Maps to `account_abstraction_useroperation` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserOperation {
    pub hash: Vec<u8>,                          // BYTEA 32 bytes, PK
    pub ethereum_tx_id: Option<Vec<u8>>,        // FK → history_ethereumtx(tx_hash), BYTEA 32 bytes
    pub sender: Vec<u8>,                        // BYTEA 20 bytes
    pub nonce: BigDecimal,                      // NUMERIC(80,0)
    pub init_code: Option<Vec<u8>>,
    pub call_data: Option<Vec<u8>>,
    pub call_gas_limit: BigDecimal,
    pub verification_gas_limit: BigDecimal,
    pub pre_verification_gas: BigDecimal,
    pub max_fee_per_gas: BigDecimal,
    pub max_priority_fee_per_gas: BigDecimal,
    pub paymaster: Option<Vec<u8>>,             // BYTEA 20 bytes, nullable
    pub paymaster_data: Option<Vec<u8>>,
    pub signature: Option<Vec<u8>>,
    pub entry_point: Vec<u8>,                   // BYTEA 20 bytes
}

/// Maps to `account_abstraction_useroperationreceipt` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserOperationReceipt {
    pub id: i64,
    pub user_operation_id: Vec<u8>,             // FK → useroperation(hash)
    pub actual_gas_cost: BigDecimal,
    pub actual_gas_used: BigDecimal,
    pub success: bool,
    pub reason: String,
    pub deposited: BigDecimal,
}

/// Maps to `account_abstraction_safeoperation` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeOperation {
    pub hash: Vec<u8>,                          // BYTEA 32 bytes, PK
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
    pub user_operation_id: Vec<u8>,             // FK → useroperation(hash), UNIQUE
    pub valid_after: Option<DateTime<Utc>>,
    pub valid_until: Option<DateTime<Utc>>,
    pub module_address: Vec<u8>,                // BYTEA 20 bytes
}

/// Maps to `account_abstraction_safeoperationconfirmation` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeOperationConfirmation {
    pub id: i64,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
    pub safe_operation_id: Vec<u8>,             // FK → safeoperation(hash)
    pub owner: Vec<u8>,                         // BYTEA 20 bytes
    pub signature: Option<String>,              // VARCHAR(5000), hex string
    pub signature_type: i16,                    // 0=CONTRACT, 1=APPROVED_HASH, 2=EOA, 3=ETH_SIGN
}

/// Signature type enum matching Python's SafeSignatureType choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureType {
    ContractSignature = 0,
    ApprovedHash = 1,
    Eoa = 2,
    EthSign = 3,
}

impl SignatureType {
    pub fn from_i16(v: i16) -> Option<Self> {
        match v {
            0 => Some(Self::ContractSignature),
            1 => Some(Self::ApprovedHash),
            2 => Some(Self::Eoa),
            3 => Some(Self::EthSign),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ContractSignature => "CONTRACT_SIGNATURE",
            Self::ApprovedHash => "APPROVED_HASH",
            Self::Eoa => "EOA",
            Self::EthSign => "ETH_SIGN",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bigdecimal::FromPrimitive;

    #[test]
    fn test_user_operation_construct() {
        let op = UserOperation {
            hash: vec![0xAB; 32],
            ethereum_tx_id: Some(vec![0xAA; 32]),
            sender: vec![0x01; 20],
            nonce: BigDecimal::from_u64(1).unwrap(),
            init_code: None,
            call_data: Some(vec![0xDE, 0xAD]),
            call_gas_limit: BigDecimal::from_u64(100000).unwrap(),
            verification_gas_limit: BigDecimal::from_u64(50000).unwrap(),
            pre_verification_gas: BigDecimal::from_u64(21000).unwrap(),
            max_fee_per_gas: BigDecimal::from_u64(20_000_000_000).unwrap(),
            max_priority_fee_per_gas: BigDecimal::from_u64(1_000_000_000).unwrap(),
            paymaster: None,
            paymaster_data: None,
            signature: Some(vec![0x00; 65]),
            entry_point: vec![0x55; 20],
        };
        assert_eq!(op.hash.len(), 32);
        assert_eq!(op.sender.len(), 20);
        assert!(op.ethereum_tx_id.is_some());
        assert!(op.init_code.is_none());
        assert!(op.paymaster.is_none());
    }

    #[test]
    fn test_user_operation_receipt_construct() {
        let receipt = UserOperationReceipt {
            id: 1,
            user_operation_id: vec![0xAB; 32],
            actual_gas_cost: BigDecimal::from_u64(500000).unwrap(),
            actual_gas_used: BigDecimal::from_u64(250000).unwrap(),
            success: true,
            reason: String::new(),
            deposited: BigDecimal::from_u64(0).unwrap(),
        };
        assert!(receipt.success);
        assert!(receipt.reason.is_empty());
    }

    #[test]
    fn test_safe_operation_construct() {
        let op = SafeOperation {
            hash: vec![0xCD; 32],
            created: Utc::now(),
            modified: Utc::now(),
            user_operation_id: vec![0xAB; 32],
            valid_after: None,
            valid_until: None,
            module_address: vec![0x77; 20],
        };
        assert_eq!(op.hash.len(), 32);
        assert_eq!(op.module_address.len(), 20);
        assert!(op.valid_after.is_none());
    }

    #[test]
    fn test_safe_operation_confirmation_construct() {
        let conf = SafeOperationConfirmation {
            id: 1,
            created: Utc::now(),
            modified: Utc::now(),
            safe_operation_id: vec![0xCD; 32],
            owner: vec![0x01; 20],
            signature: Some("0xdeadbeef".to_string()),
            signature_type: 2,
        };
        assert_eq!(conf.owner.len(), 20);
        assert_eq!(conf.signature_type, 2);
    }

    #[test]
    fn test_signature_type_from_i16() {
        assert_eq!(SignatureType::from_i16(0), Some(SignatureType::ContractSignature));
        assert_eq!(SignatureType::from_i16(1), Some(SignatureType::ApprovedHash));
        assert_eq!(SignatureType::from_i16(2), Some(SignatureType::Eoa));
        assert_eq!(SignatureType::from_i16(3), Some(SignatureType::EthSign));
        assert_eq!(SignatureType::from_i16(99), None);
    }

    #[test]
    fn test_signature_type_as_str() {
        assert_eq!(SignatureType::ContractSignature.as_str(), "CONTRACT_SIGNATURE");
        assert_eq!(SignatureType::ApprovedHash.as_str(), "APPROVED_HASH");
        assert_eq!(SignatureType::Eoa.as_str(), "EOA");
        assert_eq!(SignatureType::EthSign.as_str(), "ETH_SIGN");
    }
}
