use crate::errors::AppError;
use crate::models::module_transaction::ModuleTransaction;

/// Repository for `history_moduletransaction` table operations.
pub struct ModuleTransactionRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> ModuleTransactionRepo<'a> {
    /// Returns paginated module transactions for a Safe, ordered by creation time descending.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<ModuleTransaction>), AppError> {
        let (count,): (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(*)
            FROM history_moduletransaction
            WHERE safe = $1
            "#,
        )
        .bind(safe)
        .fetch_one(self.pool)
        .await?;

        let rows = sqlx::query_as::<_, ModuleTransaction>(
            r#"
            SELECT *
            FROM history_moduletransaction
            WHERE safe = $1
            ORDER BY created DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(safe)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;

        Ok((count, rows))
    }
    /// Returns module transactions whose internal_tx links to any of the given ethereum_tx_ids.
    /// Used by the all-transactions endpoint to identify which tx ids are module txs.
    pub async fn find_by_ethereum_tx_ids(
        &self,
        safe: &[u8],
        tx_ids: &[Vec<u8>],
    ) -> Result<Vec<ModuleTransaction>, AppError> {
        if tx_ids.is_empty() {
            return Ok(vec![]);
        }
        let rows = sqlx::query_as::<_, ModuleTransaction>(
            r#"
            SELECT mt.*
            FROM history_moduletransaction mt
            JOIN history_internaltx it ON mt.internal_tx_id = it.id
            WHERE mt.safe = $1
              AND it.ethereum_tx_id = ANY($2::bytea[])
            ORDER BY mt.created DESC
            "#,
        )
        .bind(safe)
        .bind(tx_ids)
        .fetch_all(self.pool)
        .await?;
        Ok(rows)
    }

    /// Returns the ethereum_tx_id for a module transaction (via internal_tx JOIN).
    pub async fn get_ethereum_tx_id(
        &self,
        internal_tx_id: i64,
    ) -> Result<Option<Vec<u8>>, AppError> {
        let row: Option<(Vec<u8>,)> = sqlx::query_as(
            "SELECT ethereum_tx_id FROM history_internaltx WHERE id = $1",
        )
        .bind(internal_tx_id)
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|r| r.0))
    }

    /// Returns a map from internal_tx_id to ethereum_tx_id for the given internal_tx_ids.
    pub async fn get_ethereum_tx_ids_for_internal_txs(
        &self,
        internal_tx_ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, Vec<u8>>, AppError> {
        if internal_tx_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(
            "SELECT id, ethereum_tx_id FROM history_internaltx WHERE id = ANY($1::bigint[])",
        )
        .bind(internal_tx_ids)
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::ModuleTransactionRepo<'_>>;
    }
}
