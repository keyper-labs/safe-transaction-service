use crate::errors::AppError;
use crate::models::safe_contract_delegate::SafeContractDelegate;

/// Repository for `history_safecontractdelegate` table operations.
pub struct DelegateRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> DelegateRepo<'a> {
    /// Returns delegates filtered by optional Safe address, delegate address,
    /// delegator address, and/or label.
    pub async fn list(
        &self,
        safe: Option<&[u8]>,
        delegate: Option<&[u8]>,
        delegator: Option<&[u8]>,
        label: Option<&str>,
    ) -> Result<Vec<SafeContractDelegate>, AppError> {
        let rows = sqlx::query_as::<_, SafeContractDelegate>(
            r#"
            SELECT *
            FROM history_safecontractdelegate
            WHERE ($1::bytea IS NULL OR safe_contract_id = $1)
              AND ($2::bytea IS NULL OR delegate = $2)
              AND ($3::bytea IS NULL OR delegator = $3)
              AND ($4::text IS NULL OR label = $4)
            ORDER BY id
            "#,
        )
        .bind(safe)
        .bind(delegate)
        .bind(delegator)
        .bind(label)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Inserts a new delegate record.
    ///
    /// Uses INSERT ... ON CONFLICT DO NOTHING for idempotency.
    /// Returns `true` if a new row was created, `false` if it already existed.
    pub async fn insert(
        &self,
        safe_contract_id: Option<&[u8]>,
        delegate: &[u8],
        delegator: &[u8],
        label: &str,
    ) -> Result<bool, AppError> {
        let result = sqlx::query(
            r#"
            INSERT INTO history_safecontractdelegate
                (safe_contract_id, delegate, delegator, label, read, write)
            VALUES ($1, $2, $3, $4, TRUE, TRUE)
            ON CONFLICT DO NOTHING
            "#,
        )
        .bind(safe_contract_id)
        .bind(delegate)
        .bind(delegator)
        .bind(label)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }

    /// Deletes delegate records matching the given delegate, delegator, and optional Safe.
    ///
    /// Returns the number of rows deleted.
    pub async fn delete(
        &self,
        safe: Option<&[u8]>,
        delegate: &[u8],
        delegator: &[u8],
    ) -> Result<u64, AppError> {
        let result = sqlx::query(
            r#"
            DELETE FROM history_safecontractdelegate
            WHERE delegate = $1
              AND delegator = $2
              AND ($3::bytea IS NULL OR safe_contract_id = $3)
            "#,
        )
        .bind(delegate)
        .bind(delegator)
        .bind(safe)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::DelegateRepo<'_>>;
    }
}
