use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

/// Maps to the `history_erc20transfer` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Erc20Transfer {
    pub id: i64,
    pub ethereum_tx_id: Vec<u8>, // BYTEA 32 bytes FK -> ethereum_tx
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    pub address: Vec<u8>,        // BYTEA 20 bytes (ERC-20 token contract address)
    #[sqlx(rename = "_from")]
    pub _from: Vec<u8>,          // BYTEA 20 bytes
    pub to: Vec<u8>,             // BYTEA 20 bytes
    pub log_index: i32,
    pub value: BigDecimal,       // NUMERIC(80,0) — token amount
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_erc20_transfer_construct() {
        let transfer = Erc20Transfer {
            id: 1,
            ethereum_tx_id: vec![0u8; 32],
            timestamp: Utc::now(),
            block_number: 1_000_000,
            address: vec![2u8; 20],
            _from: vec![3u8; 20],
            to: vec![4u8; 20],
            log_index: 0,
            value: BigDecimal::from(1_000_000_000_000_000_000u64),
        };
        assert_eq!(transfer.id, 1);
        assert_eq!(transfer.address.len(), 20);
        assert_eq!(transfer._from.len(), 20);
        assert_eq!(transfer.to.len(), 20);
    }
}
