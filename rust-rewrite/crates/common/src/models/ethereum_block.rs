use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

/// Maps to the `history_ethereumblock` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EthereumBlock {
    pub number: i32,            // INTEGER PRIMARY KEY
    pub gas_limit: BigDecimal,  // NUMERIC(80,0)
    pub gas_used: BigDecimal,   // NUMERIC(80,0)
    pub timestamp: DateTime<Utc>,
    pub block_hash: Vec<u8>,    // BYTEA 32 bytes
    pub parent_hash: Vec<u8>,   // BYTEA 32 bytes
    pub confirmed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_ethereum_block_construct() {
        let block = EthereumBlock {
            number: 1_000_000,
            gas_limit: BigDecimal::from(30_000_000u64),
            gas_used: BigDecimal::from(15_000_000u64),
            timestamp: Utc::now(),
            block_hash: vec![0u8; 32],
            parent_hash: vec![1u8; 32],
            confirmed: true,
        };
        assert_eq!(block.number, 1_000_000);
        assert!(block.confirmed);
        assert_eq!(block.block_hash.len(), 32);
        assert_eq!(block.parent_hash.len(), 32);
    }
}
