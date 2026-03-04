use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::BigDecimal;

/// Maps to the `history_multisigtransaction` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MultisigTransaction {
    pub safe_tx_hash: Vec<u8>,                     // BYTEA 32 bytes, PK
    pub safe: Vec<u8>,                             // BYTEA 20 bytes
    pub proposer: Option<Vec<u8>>,                 // BYTEA 20 bytes
    pub proposed_by_delegate: Option<Vec<u8>>,     // BYTEA 20 bytes
    pub ethereum_tx_id: Option<Vec<u8>>,           // BYTEA 32 bytes FK -> ethereum_tx
    pub to: Option<Vec<u8>>,                       // BYTEA 20 bytes
    pub value: BigDecimal,
    pub data: Option<Vec<u8>>,
    pub operation: i16,
    pub safe_tx_gas: BigDecimal,
    pub base_gas: BigDecimal,
    pub gas_price: BigDecimal,
    pub gas_token: Option<Vec<u8>>,               // BYTEA 20 bytes
    pub refund_receiver: Option<Vec<u8>>,         // BYTEA 20 bytes
    pub signatures: Option<Vec<u8>>,
    pub nonce: BigDecimal,
    pub failed: Option<bool>,
    pub origin: Value,                            // JSONB
    pub trusted: bool,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn test_multisig_transaction_construct() {
        let now = Utc::now();
        let tx = MultisigTransaction {
            safe_tx_hash: vec![0u8; 32],
            safe: vec![1u8; 20],
            proposer: Some(vec![2u8; 20]),
            proposed_by_delegate: None,
            ethereum_tx_id: None,
            to: Some(vec![3u8; 20]),
            value: BigDecimal::from(0),
            data: None,
            operation: 0,
            safe_tx_gas: BigDecimal::from(0),
            base_gas: BigDecimal::from(0),
            gas_price: BigDecimal::from(0),
            gas_token: None,
            refund_receiver: None,
            signatures: None,
            nonce: BigDecimal::from(5),
            failed: None,
            origin: json!({}),
            trusted: false,
            created: now,
            modified: now,
        };
        assert_eq!(tx.safe_tx_hash.len(), 32);
        assert_eq!(tx.safe.len(), 20);
        assert_eq!(tx.operation, 0);
        assert!(!tx.trusted);
    }
}
