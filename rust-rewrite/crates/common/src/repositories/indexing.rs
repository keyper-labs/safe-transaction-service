use crate::errors::AppError;

/// Indexing status summary for the `/about/indexing` endpoint.
#[derive(Debug, Clone)]
pub struct IndexingStatus {
    pub current_block_number: Option<i64>,
    pub erc20_block_number: Option<i64>,
    pub master_copies_block_number: Option<i64>,
    pub synced: bool,
}

/// Repository for indexing status queries across SafeMasterCopy and ProxyFactory tables.
pub struct IndexingRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> IndexingRepo<'a> {
    /// Returns the current indexing status by querying max tx_block_number
    /// from SafeMasterCopy and ProxyFactory tables.
    pub async fn get_status(&self) -> Result<IndexingStatus, AppError> {
        let (master_copies_block,): (Option<i64>,) = sqlx::query_as(
            r#"
            SELECT MAX(tx_block_number::bigint)
            FROM history_safemastercopy
            "#,
        )
        .fetch_one(self.pool)
        .await?;

        let (erc20_block,): (Option<i64>,) = sqlx::query_as(
            r#"
            SELECT MAX(tx_block_number::bigint)
            FROM history_proxyfactory
            "#,
        )
        .fetch_one(self.pool)
        .await?;

        let current_block_number = match (master_copies_block, erc20_block) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };

        let synced = current_block_number.is_some_and(|n| n > 0);

        Ok(IndexingStatus {
            current_block_number,
            erc20_block_number: erc20_block,
            master_copies_block_number: master_copies_block,
            synced,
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
            erc20_block_number: Some(999),
            master_copies_block_number: Some(1000),
            synced: true,
        };
        assert!(status.synced);
        assert_eq!(status.current_block_number, Some(1000));
    }
}
