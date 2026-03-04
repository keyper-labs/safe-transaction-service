use chrono::{DateTime, Utc};

/// Maps to the `history_saferelevanthttptransaction` table.
/// Junction model linking all transaction types for the `all-transactions` endpoint.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeRelevantTransaction {
    pub id: i64,
    pub timestamp: DateTime<Utc>,
    pub ethereum_tx_id: Vec<u8>, // BYTEA 32 bytes FK -> ethereum_tx
    pub safe: Vec<u8>,           // BYTEA 20 bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_safe_relevant_transaction_construct() {
        let tx = SafeRelevantTransaction {
            id: 1,
            timestamp: Utc::now(),
            ethereum_tx_id: vec![0u8; 32],
            safe: vec![1u8; 20],
        };
        assert_eq!(tx.id, 1);
        assert_eq!(tx.ethereum_tx_id.len(), 32);
        assert_eq!(tx.safe.len(), 20);
    }
}
