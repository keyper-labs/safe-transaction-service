use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::BigDecimal;

/// Maps to the `history_ethereumtx` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EthereumTx {
    pub tx_hash: Vec<u8>,                      // BYTEA 32 bytes, PK
    pub block_id: Option<i32>,                 // FK -> ethereum_block.number
    pub gas_used: Option<BigDecimal>,
    pub status: Option<i32>,
    pub logs: Option<Vec<Value>>,              // JSONB[]
    pub transaction_index: Option<i32>,
    #[sqlx(rename = "_from")]
    pub _from: Option<Vec<u8>>,               // BYTEA 20 bytes
    pub gas: BigDecimal,
    pub gas_price: BigDecimal,
    pub max_fee_per_gas: Option<BigDecimal>,
    pub max_priority_fee_per_gas: Option<BigDecimal>,
    pub data: Option<Vec<u8>>,
    pub nonce: BigDecimal,
    pub to: Option<Vec<u8>>,                  // BYTEA 20 bytes
    pub value: BigDecimal,
    #[sqlx(rename = "type")]
    pub tx_type: i16,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_ethereum_tx_construct() {
        let now = Utc::now();
        let tx = EthereumTx {
            tx_hash: vec![0u8; 32],
            block_id: Some(1_000_000),
            gas_used: Some(BigDecimal::from(21_000u32)),
            status: Some(1),
            logs: None,
            transaction_index: Some(0),
            _from: Some(vec![0u8; 20]),
            gas: BigDecimal::from(21_000u32),
            gas_price: BigDecimal::from(1_000_000_000u64),
            max_fee_per_gas: None,
            max_priority_fee_per_gas: None,
            data: None,
            nonce: BigDecimal::from(0),
            to: Some(vec![1u8; 20]),
            value: BigDecimal::from(0),
            tx_type: 0,
            created: now,
            modified: now,
        };
        assert_eq!(tx.tx_hash.len(), 32);
        assert_eq!(tx.tx_type, 0);
        assert!(tx.block_id.is_some());
    }
}
