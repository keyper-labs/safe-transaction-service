use chrono::{DateTime, Utc};

/// Maps to the `history_safecontractdelegate` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeContractDelegate {
    pub id: i64,
    pub safe_contract_id: Option<Vec<u8>>, // BYTEA 20 bytes, nullable FK -> safe_contract
    pub delegate: Vec<u8>,                 // BYTEA 20 bytes
    pub delegator: Vec<u8>,                // BYTEA 20 bytes
    pub label: String,
    pub read: bool,
    pub write: bool,
    pub expiry_date: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_safe_contract_delegate_construct() {
        let delegate = SafeContractDelegate {
            id: 1,
            safe_contract_id: Some(vec![0u8; 20]),
            delegate: vec![1u8; 20],
            delegator: vec![2u8; 20],
            label: "spending-delegate".to_string(),
            read: true,
            write: false,
            expiry_date: Some(Utc::now()),
        };
        assert_eq!(delegate.id, 1);
        assert_eq!(delegate.delegate.len(), 20);
        assert_eq!(delegate.delegator.len(), 20);
        assert!(delegate.read);
        assert!(!delegate.write);
        assert!(delegate.expiry_date.is_some());
    }

    #[test]
    fn test_safe_contract_delegate_global_construct() {
        // A delegate not tied to a specific Safe (safe_contract_id = NULL)
        let delegate = SafeContractDelegate {
            id: 2,
            safe_contract_id: None,
            delegate: vec![1u8; 20],
            delegator: vec![2u8; 20],
            label: "global-delegate".to_string(),
            read: true,
            write: true,
            expiry_date: None,
        };
        assert!(delegate.safe_contract_id.is_none());
        assert!(delegate.expiry_date.is_none());
    }
}
