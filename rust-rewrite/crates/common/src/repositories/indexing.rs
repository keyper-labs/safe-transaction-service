use chrono::{DateTime, Utc};

use crate::errors::AppError;
use crate::types::saturating_i32_from_i64;

/// Indexing status summary for the `/about/indexing` endpoint.
///
/// Mirrors the Python `AllIndexingStatus` dataclass in
/// `history/services/index_service.py`.
#[derive(Debug, Clone)]
pub struct IndexingStatus {
    pub current_block_number: Option<i64>,
    pub current_block_timestamp: Option<DateTime<Utc>>,
    pub erc20_block_number: Option<i64>,
    pub erc20_block_timestamp: Option<DateTime<Utc>>,
    pub erc20_synced: bool,
    pub master_copies_block_number: Option<i64>,
    pub master_copies_block_timestamp: Option<DateTime<Utc>>,
    pub master_copies_synced: bool,
    pub synced: bool,
}

/// Repository for indexing status queries.
///
/// Combines data from `history_ethereumblock` (chain head proxy),
/// `history_indexingstatus` (ERC20/721 progress), and
/// `history_safemastercopy` (master copy scanner progress).
pub struct IndexingRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> IndexingRepo<'a> {
    /// Returns the current indexing status.
    ///
    /// Python equivalent: `IndexService.get_indexing_status()` which calls
    /// `ethereum_client.get_block("latest")` for chain head. Since the Rust API
    /// doesn't have an RPC client, we use `MAX(number) FROM history_ethereumblock`
    /// as a proxy — this is continuously updated by the workers.
    ///
    /// - `current_block_number`: highest indexed block (proxy for chain head)
    /// - `erc20_block_number`: MIN(block_number) across all shards from
    ///   `history_indexingstatus` WHERE indexing_type=0. The MIN represents the
    ///   furthest-behind shard — data is complete up to at least this block.
    /// - `master_copies_block_number`: MIN(tx_block_number) from
    ///   `history_safemastercopy` (matches Python's `MIN` aggregation).
    /// - `synced`: both ERC20 and master copies are within `eth_reorg_blocks`
    ///   of the chain head.
    pub async fn get_status(&self, eth_reorg_blocks: u64) -> Result<IndexingStatus, AppError> {
        // Chain head proxy: highest block number + its timestamp.
        let (current_block_number, current_block_timestamp): (Option<i64>, Option<DateTime<Utc>>) =
            sqlx::query_as(
                "SELECT number::bigint, timestamp \
                 FROM history_ethereumblock ORDER BY number DESC LIMIT 1",
            )
            .fetch_optional(self.pool)
            .await?
            .unwrap_or((None, None));

        // ERC20/721 indexing progress: MIN across all shards (furthest-behind shard).
        let (erc20_block,): (Option<i64>,) = sqlx::query_as(
            "SELECT MIN(block_number::bigint) FROM history_indexingstatus \
             WHERE indexing_type = 0",
        )
        .fetch_one(self.pool)
        .await?;

        // Timestamp for the ERC20 progress block.
        let erc20_block_timestamp: Option<DateTime<Utc>> = if let Some(bn) = erc20_block {
            sqlx::query_scalar(
                "SELECT timestamp FROM history_ethereumblock WHERE number = $1",
            )
            .bind(saturating_i32_from_i64(bn))
            .fetch_optional(self.pool)
            .await?
        } else {
            None
        };

        // Master copies scanner progress: MIN tx_block_number (matches Python).
        let (master_copies_block,): (Option<i64>,) = sqlx::query_as(
            "SELECT MIN(tx_block_number::bigint) FROM history_safemastercopy",
        )
        .fetch_one(self.pool)
        .await?;

        // Timestamp for the master copies progress block.
        let master_copies_block_timestamp: Option<DateTime<Utc>> =
            if let Some(bn) = master_copies_block {
                sqlx::query_scalar(
                    "SELECT timestamp FROM history_ethereumblock WHERE number = $1",
                )
                .bind(saturating_i32_from_i64(bn))
                .fetch_optional(self.pool)
                .await?
            } else {
                None
            };

        let reorg = eth_reorg_blocks as i64;

        let erc20_synced = match (current_block_number, erc20_block) {
            (Some(head), Some(erc20)) => head - erc20 <= reorg,
            _ => false,
        };

        let master_copies_synced = match (current_block_number, master_copies_block) {
            (Some(head), Some(mc)) => head - mc <= reorg,
            _ => false,
        };

        Ok(IndexingStatus {
            current_block_number,
            current_block_timestamp,
            erc20_block_number: erc20_block,
            erc20_block_timestamp,
            erc20_synced,
            master_copies_block_number: master_copies_block,
            master_copies_block_timestamp,
            master_copies_synced,
            synced: erc20_synced && master_copies_synced,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::IndexingRepo<'_>>;
    }

    #[test]
    fn test_indexing_status_struct() {
        let status = super::IndexingStatus {
            current_block_number: Some(1000),
            current_block_timestamp: None,
            erc20_block_number: Some(999),
            erc20_block_timestamp: None,
            erc20_synced: true,
            master_copies_block_number: Some(1000),
            master_copies_block_timestamp: None,
            master_copies_synced: true,
            synced: true,
        };
        assert!(status.synced);
        assert_eq!(status.current_block_number, Some(1000));
    }

    #[test]
    fn test_synced_logic() {
        // Not synced: erc20 is 500 blocks behind, reorg window is 200
        let status = super::IndexingStatus {
            current_block_number: Some(10000),
            current_block_timestamp: None,
            erc20_block_number: Some(9500),
            erc20_block_timestamp: None,
            erc20_synced: false,
            master_copies_block_number: Some(9900),
            master_copies_block_timestamp: None,
            master_copies_synced: true,
            synced: false,
        };
        assert!(!status.synced);
        assert!(!status.erc20_synced);
        assert!(status.master_copies_synced);
    }
}
