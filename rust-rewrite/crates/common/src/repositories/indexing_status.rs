use sqlx::PgPool;

use crate::types::saturating_i32_from_i64;

/// Repository for shard-aware indexing status queries on `history_indexingstatus`.
///
/// Each row tracks the last scanned block for a given `(indexing_type, shard_id)` pair.
/// When `shard_id = 0` (the default), behavior is identical to the pre-sharding single-worker mode.
///
/// Indexing types:
///   0 = ERC20/721 transfer events
///   1 = Safe events (L2 mode)
pub struct IndexingStatusRepo<'a> {
    pub pool: &'a PgPool,
}

impl<'a> IndexingStatusRepo<'a> {
    /// Read the block cursor for a given indexing type and shard.
    ///
    /// Returns `None` if no row exists yet (indexer has never run for this type/shard).
    pub async fn get_block_number(
        &self,
        indexing_type: i32,
        shard_id: i64,
    ) -> Result<Option<i64>, sqlx::Error> {
        let block: Option<i32> = sqlx::query_scalar(
            "SELECT block_number FROM history_indexingstatus \
             WHERE indexing_type = $1 AND shard_id = $2",
        )
        .bind(indexing_type)
        .bind(saturating_i32_from_i64(shard_id))
        .fetch_optional(self.pool)
        .await?;
        Ok(block.map(|b| b as i64))
    }

    /// Read the block cursor with a `FOR UPDATE` row lock (for use inside a transaction).
    ///
    /// This prevents concurrent workers from reading the same cursor value.
    pub async fn get_block_number_for_update<'e, E>(
        executor: E,
        indexing_type: i32,
        shard_id: i64,
    ) -> Result<Option<i64>, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let block: Option<i32> = sqlx::query_scalar(
            "SELECT block_number FROM history_indexingstatus \
             WHERE indexing_type = $1 AND shard_id = $2 FOR UPDATE",
        )
        .bind(indexing_type)
        .bind(saturating_i32_from_i64(shard_id))
        .fetch_optional(executor)
        .await?;
        Ok(block.map(|b| b as i64))
    }

    /// Upsert the block cursor for a given indexing type and shard.
    ///
    /// Uses the composite unique index `(indexing_type, shard_id)` for the ON CONFLICT clause.
    pub async fn upsert_block_number(
        &self,
        indexing_type: i32,
        shard_id: i64,
        block_number: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO history_indexingstatus (indexing_type, shard_id, block_number) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (indexing_type, shard_id) DO UPDATE SET block_number = $3",
        )
        .bind(indexing_type)
        .bind(saturating_i32_from_i64(shard_id))
        .bind(saturating_i32_from_i64(block_number))
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Upsert the block cursor using a generic executor (pool or transaction).
    ///
    /// This variant is useful when inserting inside an existing database transaction
    /// to ensure atomicity with other writes.
    pub async fn upsert_block_number_with_executor<'e, E>(
        executor: E,
        indexing_type: i32,
        shard_id: i64,
        block_number: i64,
    ) -> Result<(), sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        sqlx::query(
            "INSERT INTO history_indexingstatus (indexing_type, shard_id, block_number) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (indexing_type, shard_id) DO UPDATE SET block_number = $3",
        )
        .bind(indexing_type)
        .bind(saturating_i32_from_i64(shard_id))
        .bind(saturating_i32_from_i64(block_number))
        .execute(executor)
        .await?;
        Ok(())
    }

    /// Reset (lower) the block cursor for a given indexing type and shard,
    /// but only if the current value is greater than the target.
    ///
    /// Used by reindex jobs and reorg handling to move the cursor backward.
    pub async fn reset_block_number(
        &self,
        indexing_type: i32,
        shard_id: i64,
        block_number: i64,
    ) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE history_indexingstatus SET block_number = $1 \
             WHERE indexing_type = $2 AND shard_id = $3 AND block_number > $1",
        )
        .bind(saturating_i32_from_i64(block_number))
        .bind(indexing_type)
        .bind(saturating_i32_from_i64(shard_id))
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    /// Find the shard with the minimum (furthest-behind) block cursor for a given indexing type.
    ///
    /// Returns `(shard_id, block_number)` of the most-behind shard, excluding the given shard.
    /// Used by work-stealing: when a shard finishes its own range, it helps the most-behind shard.
    pub async fn find_most_behind_shard(
        &self,
        indexing_type: i32,
        exclude_shard_id: i64,
    ) -> Result<Option<(i64, i64)>, sqlx::Error> {
        let row: Option<(i32, i32)> = sqlx::query_as(
            "SELECT shard_id, block_number FROM history_indexingstatus \
             WHERE indexing_type = $1 AND shard_id != $2 \
             ORDER BY block_number ASC LIMIT 1",
        )
        .bind(indexing_type)
        .bind(saturating_i32_from_i64(exclude_shard_id))
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|(s, b)| (s as i64, b as i64)))
    }

    /// Reset block cursors across ALL shards for a given indexing type.
    ///
    /// Used by reorg detection which must reset all shards, not just the current one.
    pub async fn reset_all_shards<'e, E>(
        executor: E,
        block_number: i64,
    ) -> Result<u64, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let result = sqlx::query(
            "UPDATE history_indexingstatus SET block_number = $1 \
             WHERE block_number > $1",
        )
        .bind(saturating_i32_from_i64(block_number))
        .execute(executor)
        .await?;
        Ok(result.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<IndexingStatusRepo<'_>>;
    }

    #[test]
    fn test_repo_has_pool_field() {
        // Compile-time check that the struct has the expected shape.
        fn _assert_pool_field(repo: &IndexingStatusRepo<'_>) {
            let _: &PgPool = repo.pool;
        }
    }
}
