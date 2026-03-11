use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

/// Maps to the `history_moduletransaction` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ModuleTransaction {
    pub internal_tx_id: i64,    // PK = FK -> internal_tx.id
    pub safe: Vec<u8>,          // BYTEA 20 bytes
    pub module: Vec<u8>,        // BYTEA 20 bytes
    pub to: Vec<u8>,            // BYTEA 20 bytes
    pub value: BigDecimal,
    pub data: Option<Vec<u8>>,
    pub operation: i16,
    pub failed: bool,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}

/// ModuleTransaction joined with `history_internaltx.trace_address`.
/// Used by all-transactions to build `moduleTransactionId = "i" + tx_hash + trace_address`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ModuleTransactionWithTrace {
    pub internal_tx_id: i64,
    pub safe: Vec<u8>,
    pub module: Vec<u8>,
    pub to: Vec<u8>,
    pub value: BigDecimal,
    pub data: Option<Vec<u8>>,
    pub operation: i16,
    pub failed: bool,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
    pub trace_address: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_module_transaction_construct() {
        let now = Utc::now();
        let tx = ModuleTransaction {
            internal_tx_id: 99,
            safe: vec![0u8; 20],
            module: vec![1u8; 20],
            to: vec![2u8; 20],
            value: BigDecimal::from(1_000_000u64),
            data: Some(vec![0xab, 0xcd]),
            operation: 0,
            failed: false,
            created: now,
            modified: now,
        };
        assert_eq!(tx.internal_tx_id, 99);
        assert_eq!(tx.safe.len(), 20);
        assert_eq!(tx.module.len(), 20);
        assert!(!tx.failed);
    }
}
