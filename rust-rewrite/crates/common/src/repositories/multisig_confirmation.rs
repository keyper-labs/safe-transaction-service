use crate::errors::AppError;
use crate::models::multisig_confirmation::MultisigConfirmation;

/// Repository for `history_multisigconfirmation` table operations.
pub struct MultisigConfirmationRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> MultisigConfirmationRepo<'a> {
    /// Returns all confirmations for a given safe_tx_hash, ordered by creation time.
    pub async fn list_by_tx_hash(
        &self,
        safe_tx_hash: &[u8],
    ) -> Result<Vec<MultisigConfirmation>, AppError> {
        let confirmations = sqlx::query_as::<_, MultisigConfirmation>(
            r#"
            SELECT *
            FROM history_multisigconfirmation
            WHERE multisig_transaction_hash = $1
            ORDER BY created ASC
            "#,
        )
        .bind(safe_tx_hash)
        .fetch_all(self.pool)
        .await?;

        Ok(confirmations)
    }

    /// Inserts a new off-chain confirmation.
    ///
    /// Uses INSERT ... ON CONFLICT DO NOTHING for idempotency.
    pub async fn insert(
        &self,
        owner: &[u8],
        tx_hash: &[u8],
        signature: &[u8],
        signature_type: i16,
    ) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO history_multisigconfirmation
                (owner, multisig_transaction_hash, signature, signature_type, created, modified)
            VALUES ($1, $2, $3, $4, NOW(), NOW())
            ON CONFLICT DO NOTHING
            "#,
        )
        .bind(owner)
        .bind(tx_hash)
        .bind(signature)
        .bind(signature_type)
        .execute(self.pool)
        .await?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::MultisigConfirmationRepo<'_>>;
    }
}
