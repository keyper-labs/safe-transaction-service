use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

/// Maps to the `history_internaltx` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct InternalTx {
    pub id: i64,
    pub ethereum_tx_id: Vec<u8>,           // BYTEA 32 bytes FK -> ethereum_tx.tx_hash
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    #[sqlx(rename = "_from")]
    pub _from: Option<Vec<u8>>,            // BYTEA 20 bytes
    pub gas: BigDecimal,
    pub data: Option<Vec<u8>>,
    pub to: Option<Vec<u8>>,              // BYTEA 20 bytes
    pub value: BigDecimal,
    pub gas_used: BigDecimal,
    pub contract_address: Option<Vec<u8>>, // BYTEA 20 bytes
    pub code: Option<Vec<u8>>,
    pub output: Option<Vec<u8>>,
    pub refund_address: Option<Vec<u8>>,  // BYTEA 20 bytes
    pub tx_type: i16,
    pub call_type: Option<i16>,
    pub trace_address: String,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_internal_tx_construct() {
        let now = Utc::now();
        let tx = InternalTx {
            id: 1,
            ethereum_tx_id: vec![0u8; 32],
            timestamp: now,
            block_number: 1_000_000,
            _from: Some(vec![0u8; 20]),
            gas: BigDecimal::from(21_000u32),
            data: None,
            to: Some(vec![1u8; 20]),
            value: BigDecimal::from(0),
            gas_used: BigDecimal::from(21_000u32),
            contract_address: None,
            code: None,
            output: None,
            refund_address: None,
            tx_type: 0,
            call_type: Some(0),
            trace_address: "[0]".to_string(),
            error: None,
        };
        assert_eq!(tx.id, 1);
        assert_eq!(tx.ethereum_tx_id.len(), 32);
        assert_eq!(tx.trace_address, "[0]");
    }
}
