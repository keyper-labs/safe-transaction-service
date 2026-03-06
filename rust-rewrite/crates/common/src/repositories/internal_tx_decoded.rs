use crate::errors::AppError;
use crate::models::internal_tx_decoded::InternalTxDecoded;

/// Repository for `history_internaltxdecoded` table operations.
pub struct InternalTxDecodedRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> InternalTxDecodedRepo<'a> {
    /// Returns all unprocessed decoded transactions for a Safe, ordered for correct replay:
    /// `setup` calls first, then by block_number → transaction_index → internal_tx_id.
    ///
    /// Equivalent to Python's `InternalTxDecodedQuerySet.pending_for_safe()`.
    pub async fn pending_for_safe(
        &self,
        safe_address: &[u8],
    ) -> Result<Vec<InternalTxDecoded>, AppError> {
        let rows = sqlx::query_as::<_, InternalTxDecoded>(
            r#"
            SELECT itd.*
            FROM history_internaltxdecoded itd
            INNER JOIN history_internaltx it ON it.id = itd.internal_tx_id
            INNER JOIN history_ethereumtx etx ON etx.tx_hash = it.ethereum_tx_id
            WHERE itd.safe_address = $1
              AND itd.processed = FALSE
            ORDER BY
                (itd.function_name = 'setup') DESC,
                it.block_number ASC,
                etx.transaction_index ASC,
                itd.internal_tx_id ASC
            "#,
        )
        .bind(safe_address)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Marks a decoded transaction as processed by its internal_tx_id.
    pub async fn mark_processed(&self, internal_tx_id: i64) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE history_internaltxdecoded
            SET processed = TRUE
            WHERE internal_tx_id = $1
            "#,
        )
        .bind(internal_tx_id)
        .execute(self.pool)
        .await?;

        tracing::debug!(
            internal_tx_id,
            rows_affected = result.rows_affected(),
            "mark_processed"
        );

        Ok(())
    }

    /// Returns distinct Safe addresses that have at least one unprocessed decoded transaction.
    ///
    /// Equivalent to Python's `InternalTxDecodedQuerySet.safes_pending_to_be_processed()`.
    pub async fn safes_pending_to_be_processed(&self) -> Result<Vec<Vec<u8>>, AppError> {
        let rows = sqlx::query_as::<_, (Vec<u8>,)>(
            r#"
            SELECT DISTINCT safe_address
            FROM history_internaltxdecoded
            WHERE processed = FALSE
            ORDER BY safe_address ASC
            "#,
        )
        .fetch_all(self.pool)
        .await?;

        Ok(rows.into_iter().map(|(addr,)| addr).collect())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::InternalTxDecodedRepo<'_>>;
    }
}
