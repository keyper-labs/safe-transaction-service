use sqlx::types::BigDecimal;

/// Maps to the `history_safestatus` table.
/// Records the Safe state at each processed internal transaction.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeStatus {
    pub internal_tx_id: i64,           // PK = FK -> internal_tx.id
    pub address: Vec<u8>,              // BYTEA 20 bytes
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
    fn test_safe_status_construct() {
        let status = SafeStatus {
            internal_tx_id: 10,
            address: vec![0u8; 20],
            owners: vec![vec![1u8; 20], vec![2u8; 20]],
            threshold: BigDecimal::from(2),
            nonce: BigDecimal::from(5),
            master_copy: vec![3u8; 20],
            fallback_handler: vec![4u8; 20],
            guard: None,
            module_guard: None,
            enabled_modules: vec![],
        };
        assert_eq!(status.internal_tx_id, 10);
        assert_eq!(status.owners.len(), 2);
        assert_eq!(status.enabled_modules.len(), 0);
    }
}
