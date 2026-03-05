use chrono::{DateTime, Utc};

/// Maps to the `history_safecontract` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeContract {
    pub address: Vec<u8>,           // BYTEA 20 bytes, PK
    pub ethereum_tx_id: Vec<u8>,    // BYTEA 32 bytes FK -> ethereum_tx.tx_hash
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
    pub banned: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_safe_contract_construct() {
        let contract = SafeContract {
            address: vec![0u8; 20],
            ethereum_tx_id: vec![1u8; 32],
            created: Utc::now(),
            modified: Utc::now(),
            banned: false,
        };
        assert_eq!(contract.address.len(), 20);
        assert_eq!(contract.ethereum_tx_id.len(), 32);
        assert!(!contract.banned);
    }
}
