/// Maps to the `history_safemastercopy` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeMasterCopy {
    pub address: Vec<u8>,           // BYTEA 20 bytes, PK
    pub initial_block_number: i32,
    pub tx_block_number: Option<i32>,
    pub version: String,
    pub deployer: String,
    pub l2: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_master_copy_construct() {
        let master_copy = SafeMasterCopy {
            address: vec![0u8; 20],
            initial_block_number: 1_000_000,
            tx_block_number: Some(1_000_001),
            version: "1.4.1".to_string(),
            deployer: "SafeDeployer".to_string(),
            l2: false,
        };
        assert_eq!(master_copy.address.len(), 20);
        assert_eq!(master_copy.version, "1.4.1");
        assert!(!master_copy.l2);
    }
}
