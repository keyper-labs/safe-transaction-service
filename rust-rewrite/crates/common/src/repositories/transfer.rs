use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

use crate::errors::AppError;

/// Unified transfer row from the UNION ALL of ERC20, ERC721, and Ether transfers.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TransferRow {
    pub transfer_type: String,              // "ERC20_TRANSFER", "ERC721_TRANSFER", "ETHER_TRANSFER"
    pub ethereum_tx_id: Vec<u8>,            // 32 bytes
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    pub from_addr: Vec<u8>,                 // 20 bytes
    pub to_addr: Option<Vec<u8>>,           // 20 bytes, nullable for internal txs
    pub token_address: Option<Vec<u8>>,     // 20 bytes, None for ether transfers
    pub value: Option<BigDecimal>,          // ERC20/ether value
    pub token_id: Option<BigDecimal>,       // ERC721 token id
    pub log_index: Option<i32>,             // for token transfers
    pub trace_address: Option<String>,      // for ether transfers from InternalTx
}

/// Repository for unified transfer queries across ERC20, ERC721, and Ether transfers.
pub struct TransferRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

const TRANSFERS_UNION_SQL: &str = r#"
SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE _from = $1 OR "to" = $1
    UNION ALL
    SELECT 'ERC721_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", address,
           NULL::numeric, token_id::numeric, log_index, NULL::text
    FROM history_erc721transfer
    WHERE _from = $1 OR "to" = $1
    UNION ALL
    SELECT 'ETHER_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", NULL::bytea,
           value::numeric, NULL::numeric, NULL::int4, trace_address
    FROM history_internaltx
    WHERE ("to" = $1 OR _from = $1) AND value > 0 AND tx_type = 0 AND call_type = 0
) transfers
ORDER BY timestamp DESC
"#;

const INCOMING_TRANSFERS_UNION_SQL: &str = r#"
SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE "to" = $1
    UNION ALL
    SELECT 'ERC721_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", address,
           NULL::numeric, token_id::numeric, log_index, NULL::text
    FROM history_erc721transfer
    WHERE "to" = $1
    UNION ALL
    SELECT 'ETHER_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", NULL::bytea,
           value::numeric, NULL::numeric, NULL::int4, trace_address
    FROM history_internaltx
    WHERE "to" = $1 AND value > 0 AND tx_type = 0 AND call_type = 0
) transfers
ORDER BY timestamp DESC
"#;

const TRANSFERS_BY_TX_IDS_SQL: &str = r#"
SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE ethereum_tx_id = ANY($1::bytea[])
    UNION ALL
    SELECT 'ERC721_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", address,
           NULL::numeric, token_id::numeric, log_index, NULL::text
    FROM history_erc721transfer
    WHERE ethereum_tx_id = ANY($1::bytea[])
    UNION ALL
    SELECT 'ETHER_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", NULL::bytea,
           value::numeric, NULL::numeric, NULL::int4, trace_address
    FROM history_internaltx
    WHERE ethereum_tx_id = ANY($1::bytea[]) AND value > 0 AND tx_type = 0 AND call_type = 0
) transfers
ORDER BY timestamp DESC
"#;

impl<'a> TransferRepo<'a> {
    /// Returns paginated transfers (ERC20 + ERC721 + Ether) for a Safe address.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<TransferRow>), AppError> {
        let count_sql = format!(
            "SELECT COUNT(*) FROM ({}) AS counted",
            TRANSFERS_UNION_SQL
        );

        let (count,): (i64,) = sqlx::query_as(&count_sql)
            .bind(safe)
            .fetch_one(self.pool)
            .await?;

        let paginated_sql = format!("{} LIMIT $2 OFFSET $3", TRANSFERS_UNION_SQL);

        let rows = sqlx::query_as::<_, TransferRow>(&paginated_sql)
            .bind(safe)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok((count, rows))
    }

    /// Returns all transfers matching any of the given transaction IDs.
    pub async fn list_by_tx_ids(&self, tx_ids: &[Vec<u8>]) -> Result<Vec<TransferRow>, AppError> {
        if tx_ids.is_empty() {
            return Ok(vec![]);
        }

        let rows = sqlx::query_as::<_, TransferRow>(TRANSFERS_BY_TX_IDS_SQL)
            .bind(tx_ids)
            .fetch_all(self.pool)
            .await?;

        Ok(rows)
    }

    /// Returns paginated incoming transfers (to = safe) for a Safe address.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn incoming_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<TransferRow>), AppError> {
        let count_sql = format!(
            "SELECT COUNT(*) FROM ({}) AS counted",
            INCOMING_TRANSFERS_UNION_SQL
        );

        let (count,): (i64,) = sqlx::query_as(&count_sql)
            .bind(safe)
            .fetch_one(self.pool)
            .await?;

        let paginated_sql = format!("{} LIMIT $2 OFFSET $3", INCOMING_TRANSFERS_UNION_SQL);

        let rows = sqlx::query_as::<_, TransferRow>(&paginated_sql)
            .bind(safe)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok((count, rows))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::TransferRepo<'_>>;
    }

    #[test]
    fn test_transfer_row_struct() {
        let row = super::TransferRow {
            transfer_type: "ERC20_TRANSFER".to_string(),
            ethereum_tx_id: vec![0u8; 32],
            timestamp: chrono::Utc::now(),
            block_number: 100,
            from_addr: vec![1u8; 20],
            to_addr: Some(vec![2u8; 20]),
            token_address: Some(vec![3u8; 20]),
            value: Some(sqlx::types::BigDecimal::from(1000)),
            token_id: None,
            log_index: Some(0),
            trace_address: None,
        };
        assert_eq!(row.transfer_type, "ERC20_TRANSFER");
        assert_eq!(row.ethereum_tx_id.len(), 32);
    }
}
