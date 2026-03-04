use chrono::{DateTime, Utc};

/// Maps to the `history_multisigconfirmation` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MultisigConfirmation {
    pub id: i64,
    pub ethereum_tx_id: Option<Vec<u8>>,            // BYTEA 32 bytes FK -> ethereum_tx
    pub multisig_transaction_id: Option<Vec<u8>>,   // BYTEA 32 bytes FK -> multisig_transaction
    pub multisig_transaction_hash: Option<Vec<u8>>, // BYTEA 32 bytes (denormalized)
    pub owner: Vec<u8>,                             // BYTEA 20 bytes
    pub signature: Option<Vec<u8>>,
    pub signature_type: i16,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_multisig_confirmation_construct() {
        let now = Utc::now();
        let confirmation = MultisigConfirmation {
            id: 1,
            ethereum_tx_id: Some(vec![0u8; 32]),
            multisig_transaction_id: Some(vec![1u8; 32]),
            multisig_transaction_hash: Some(vec![1u8; 32]),
            owner: vec![2u8; 20],
            signature: Some(vec![0xde, 0xad, 0xbe, 0xef]),
            signature_type: 0,
            created: now,
            modified: now,
        };
        assert_eq!(confirmation.id, 1);
        assert_eq!(confirmation.owner.len(), 20);
        assert_eq!(confirmation.signature_type, 0);
    }
}
