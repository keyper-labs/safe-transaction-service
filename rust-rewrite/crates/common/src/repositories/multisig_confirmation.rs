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

    /// Checks whether a confirmation from this owner already exists for the given tx hash.
    pub async fn exists_for_owner(
        &self,
        tx_hash: &[u8],
        owner: &[u8],
    ) -> Result<bool, AppError> {
        let (exists,): (bool,) = sqlx::query_as(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM history_multisigconfirmation
                WHERE multisig_transaction_hash = $1 AND owner = $2
            )
            "#,
        )
        .bind(tx_hash)
        .bind(owner)
        .fetch_one(self.pool)
        .await?;

        Ok(exists)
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
