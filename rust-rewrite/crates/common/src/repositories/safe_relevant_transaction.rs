use crate::errors::AppError;
use crate::models::safe_relevant_transaction::SafeRelevantTransaction;

/// Repository for `history_saferelevanttransaction` table operations.
/// NOTE: Django typo preserved — "saferelevantransaction" (missing 'a' vs "saferelevant**a**transaction").
pub struct SafeRelevantTransactionRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> SafeRelevantTransactionRepo<'a> {
    /// Bulk-inserts a slice of `SafeRelevantTransaction` records.
    ///
    /// Uses `ON CONFLICT DO NOTHING` for deduplication — safe to call repeatedly
    /// with overlapping sets (idempotent).
    ///
    /// Returns the number of rows actually inserted.
    pub async fn bulk_insert(&self, txs: &[SafeRelevantTransaction]) -> Result<u64, AppError> {
        if txs.is_empty() {
            return Ok(0);
        }

        // Build a single multi-row INSERT for efficiency.
        let mut query = String::from(
            "INSERT INTO history_saferelevanttransaction \
             (timestamp, ethereum_tx_id, safe) VALUES ",
        );

        let placeholders: Vec<String> = txs
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let base = i * 3 + 1;
                format!("(${}, ${}, ${})", base, base + 1, base + 2)
            })
            .collect();

        query.push_str(&placeholders.join(", "));
        query.push_str(" ON CONFLICT DO NOTHING");

        let mut q = sqlx::query(&query);
        for tx in txs {
            q = q.bind(tx.timestamp).bind(&tx.ethereum_tx_id).bind(&tx.safe);
        }

        let result = q.execute(self.pool).await?;
        Ok(result.rows_affected())
    }

    /// Returns paginated relevant transactions for a Safe, ordered by timestamp descending.
    ///
    /// `limit` and `offset` mirror DRF's `LimitOffsetPagination`.
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<SafeRelevantTransaction>), AppError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM history_saferelevanttransaction WHERE safe = $1",
        )
        .bind(safe)
        .fetch_one(self.pool)
        .await?;

        let rows = sqlx::query_as::<_, SafeRelevantTransaction>(
            r#"
            SELECT *
            FROM history_saferelevanttransaction
            WHERE safe = $1
            ORDER BY timestamp DESC, ethereum_tx_id ASC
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
        let _ = std::marker::PhantomData::<super::SafeRelevantTransactionRepo<'_>>;
    }
}
