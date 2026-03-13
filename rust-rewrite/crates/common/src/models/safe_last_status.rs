use sqlx::types::BigDecimal;

/// Maps to the `history_safelaststatus` table.
/// Stores the most recent Safe state (one row per Safe address).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeLastStatus {
    pub address: Vec<u8>,              // BYTEA 20 bytes, PK
    pub internal_tx_id: i64,           // UNIQUE FK -> internal_tx.id
    pub owners: Vec<Vec<u8>>,          // BYTEA[] — list of owner addresses
    pub threshold: BigDecimal,
    pub nonce: BigDecimal,
    pub master_copy: Vec<u8>,          // BYTEA 20 bytes
    pub fallback_handler: Vec<u8>,     // BYTEA 20 bytes
    pub guard: Option<Vec<u8>>,        // BYTEA 20 bytes
    pub module_guard: Option<Vec<u8>>, // BYTEA 20 bytes (Safe v1.5.0)
    pub enabled_modules: Vec<Vec<u8>>, // BYTEA[] — list of enabled module addresses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_last_status_construct() {
        let status = SafeLastStatus {
            address: vec![0u8; 20],
            internal_tx_id: 99,
            owners: vec![vec![1u8; 20]],
            threshold: BigDecimal::from(1),
            nonce: BigDecimal::from(10),
            master_copy: vec![3u8; 20],
            fallback_handler: vec![4u8; 20],
            guard: Some(vec![5u8; 20]),
            module_guard: None,
            enabled_modules: vec![vec![6u8; 20]],
        };
        assert_eq!(status.address.len(), 20);
        assert_eq!(status.internal_tx_id, 99);
        assert_eq!(status.owners.len(), 1);
        assert!(status.guard.is_some());
        assert_eq!(status.enabled_modules.len(), 1);
    }
}
