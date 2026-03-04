use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

/// Maps to the `history_erc721transfer` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Erc721Transfer {
    pub id: i64,
    pub ethereum_tx_id: Vec<u8>, // BYTEA 32 bytes FK -> ethereum_tx
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    pub address: Vec<u8>,        // BYTEA 20 bytes (ERC-721 token contract address)
    #[sqlx(rename = "_from")]
    pub _from: Vec<u8>,          // BYTEA 20 bytes
    pub to: Vec<u8>,             // BYTEA 20 bytes
    pub log_index: i32,
    pub token_id: BigDecimal,    // NUMERIC(80,0) — NFT token ID
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn test_erc721_transfer_construct() {
        let transfer = Erc721Transfer {
            id: 1,
            ethereum_tx_id: vec![0u8; 32],
            timestamp: Utc::now(),
            block_number: 1_000_000,
            address: vec![2u8; 20],
            _from: vec![3u8; 20],
            to: vec![4u8; 20],
            log_index: 2,
            token_id: BigDecimal::from(42),
        };
        assert_eq!(transfer.id, 1);
        assert_eq!(transfer.log_index, 2);
        assert_eq!(transfer.token_id, BigDecimal::from(42));
    }
}
