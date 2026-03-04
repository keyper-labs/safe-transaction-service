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
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::ModuleTransactionRepo<'_>>;
    }
}
