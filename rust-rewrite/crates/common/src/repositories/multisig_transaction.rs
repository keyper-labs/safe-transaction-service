use sqlx::types::BigDecimal;

use crate::errors::AppError;
use crate::models::multisig_transaction::MultisigTransaction;

/// Repository for `history_multisigtransaction` table operations.
pub struct MultisigTransactionRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> MultisigTransactionRepo<'a> {
    /// Returns the highest nonce currently stored for the given Safe.
    ///
    /// Equivalent to Python's `MultisigTransactionManager.last_nonce()`.
    pub async fn last_nonce(&self, safe: &[u8]) -> Result<Option<BigDecimal>, AppError> {
        // Python equivalent: filter(ethereum_tx__isnull=False) — only executed txs
        let row = sqlx::query_as::<_, (Option<BigDecimal>,)>(
            r#"
            SELECT MAX(nonce)
            FROM history_multisigtransaction
            WHERE safe = $1
              AND ethereum_tx_id IS NOT NULL
            "#,
        )
        .bind(safe)
        .fetch_one(self.pool)
        .await?;

        Ok(row.0)
    }

    /// Returns all queued transactions for the given Safe (nonce > current_nonce),
    /// ordered by nonce ascending.
    ///
    /// Equivalent to Python's `MultisigTransactionQuerySet.queued()`.
    pub async fn queued(
        &self,
        safe: &[u8],
        current_nonce: &BigDecimal,
    ) -> Result<Vec<MultisigTransaction>, AppError> {
        let txs = sqlx::query_as::<_, MultisigTransaction>(
            r#"
            SELECT *
            FROM history_multisigtransaction
            WHERE safe = $1
              AND nonce > $2
              AND ethereum_tx_id IS NULL
            ORDER BY nonce ASC
            "#,
        )
        .bind(safe)
        .bind(current_nonce)
        .fetch_all(self.pool)
        .await?;

        Ok(txs)
    }

    /// Finds a single transaction by its safe_tx_hash.
    pub async fn find_by_hash(
        &self,
        safe_tx_hash: &[u8],
    ) -> Result<Option<MultisigTransaction>, AppError> {
        let tx = sqlx::query_as::<_, MultisigTransaction>(
            r#"
            SELECT *
            FROM history_multisigtransaction
            WHERE safe_tx_hash = $1
            "#,
        )
        .bind(safe_tx_hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(tx)
    }

    /// Returns paginated multisig transactions for a Safe with optional filters.
    ///
    /// - `trusted`: if Some, filter by `trusted` column
    /// - `executed`: if Some(true), only executed (ethereum_tx_id IS NOT NULL);
    ///   if Some(false), only pending (ethereum_tx_id IS NULL)
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe(
        &self,
        safe: &[u8],
        trusted: Option<bool>,
        executed: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<MultisigTransaction>), AppError> {
        let (count,): (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(*)
            FROM history_multisigtransaction
            WHERE safe = $1
              AND ($2::boolean IS NULL OR trusted = $2)
              AND ($3::boolean IS NULL OR (ethereum_tx_id IS NOT NULL) = $3)
            "#,
        )
        .bind(safe)
        .bind(trusted)
        .bind(executed)
        .fetch_one(self.pool)
        .await?;

        let rows = sqlx::query_as::<_, MultisigTransaction>(
            r#"
            SELECT *
            FROM history_multisigtransaction
            WHERE safe = $1
              AND ($2::boolean IS NULL OR trusted = $2)
              AND ($3::boolean IS NULL OR (ethereum_tx_id IS NOT NULL) = $3)
            ORDER BY nonce ASC, created DESC
            LIMIT $4 OFFSET $5
            "#,
        )
        .bind(safe)
        .bind(trusted)
        .bind(executed)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;

        Ok((count, rows))
    }

    /// Returns all multisig transactions matching any of the given ethereum_tx_ids.
    /// Used by the all-transactions endpoint to identify which tx ids are multisig txs.
    pub async fn find_by_ethereum_tx_ids(
        &self,
        safe: &[u8],
        tx_ids: &[Vec<u8>],
    ) -> Result<Vec<MultisigTransaction>, AppError> {
        if tx_ids.is_empty() {
            return Ok(vec![]);
        }
        let rows = sqlx::query_as::<_, MultisigTransaction>(
            r#"
            SELECT *
            FROM history_multisigtransaction
            WHERE safe = $1
              AND ethereum_tx_id = ANY($2::bytea[])
            ORDER BY nonce DESC, created DESC
            "#,
        )
        .bind(safe)
        .bind(tx_ids)
        .fetch_all(self.pool)
        .await?;
        Ok(rows)
    }

    /// Checks whether a multisig transaction with the given nonce already exists for the Safe.
    pub async fn exists_with_nonce(
        &self,
        safe: &[u8],
        nonce: &BigDecimal,
    ) -> Result<bool, AppError> {
        let (exists,): (bool,) = sqlx::query_as(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM history_multisigtransaction
                WHERE safe = $1 AND nonce = $2
            )
            "#,
        )
        .bind(safe)
        .bind(nonce)
        .fetch_one(self.pool)
        .await?;

        Ok(exists)
    }

    /// Inserts a new off-chain multisig transaction proposal.
    ///
    /// Uses INSERT ... ON CONFLICT DO NOTHING to be idempotent.
    pub async fn insert(&self, tx: &MultisigTransaction) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO history_multisigtransaction (
                safe_tx_hash,
                safe,
                proposer,
                proposed_by_delegate,
                ethereum_tx_id,
                "to",
                value,
                data,
                operation,
                safe_tx_gas,
                base_gas,
                gas_price,
                gas_token,
                refund_receiver,
                signatures,
                nonce,
                failed,
                origin,
                trusted,
                created,
                modified
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21
            )
            ON CONFLICT (safe_tx_hash) DO NOTHING
            "#,
        )
        .bind(&tx.safe_tx_hash)
        .bind(&tx.safe)
        .bind(&tx.proposer)
        .bind(&tx.proposed_by_delegate)
        .bind(&tx.ethereum_tx_id)
        .bind(&tx.to)
        .bind(&tx.value)
        .bind(&tx.data)
        .bind(tx.operation)
        .bind(&tx.safe_tx_gas)
        .bind(&tx.base_gas)
        .bind(&tx.gas_price)
        .bind(&tx.gas_token)
        .bind(&tx.refund_receiver)
        .bind(&tx.signatures)
        .bind(&tx.nonce)
        .bind(tx.failed)
        .bind(&tx.origin)
        .bind(tx.trusted)
        .bind(tx.created)
        .bind(tx.modified)
        .execute(self.pool)
        .await?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// Repository tests require a live PostgreSQL connection and are integration tests.
    /// Unit-level struct construction is tested in the model module.
    #[test]
    fn test_repo_is_importable() {
        // Verifies the module compiles and types resolve.
        let _ = std::marker::PhantomData::<super::MultisigTransactionRepo<'_>>;
    }
}
