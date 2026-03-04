use crate::errors::AppError;
use crate::models::safe_last_status::SafeLastStatus;

/// Repository for `history_safelaststatus` table operations.
pub struct SafeLastStatusRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> SafeLastStatusRepo<'a> {
    /// Inserts or updates the last-known Safe state.
    ///
    /// Equivalent to Python's `SafeLastStatusManager.update_or_create_from_safe_status()`.
    /// Uses an UPSERT (INSERT ... ON CONFLICT DO UPDATE) keyed on `address`.
    pub async fn upsert(&self, status: &SafeLastStatus) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO history_safelaststatus (
                address,
                internal_tx_id,
                owners,
                threshold,
                nonce,
                master_copy,
                fallback_handler,
                guard,
                enabled_modules
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (address) DO UPDATE SET
                internal_tx_id   = EXCLUDED.internal_tx_id,
                owners           = EXCLUDED.owners,
                threshold        = EXCLUDED.threshold,
                nonce            = EXCLUDED.nonce,
                master_copy      = EXCLUDED.master_copy,
                fallback_handler = EXCLUDED.fallback_handler,
                guard            = EXCLUDED.guard,
                enabled_modules  = EXCLUDED.enabled_modules
            "#,
        )
        .bind(&status.address)
        .bind(status.internal_tx_id)
        .bind(&status.owners)
        .bind(&status.threshold)
        .bind(&status.nonce)
        .bind(&status.master_copy)
        .bind(&status.fallback_handler)
        .bind(&status.guard)
        .bind(&status.enabled_modules)
        .execute(self.pool)
        .await?;

        Ok(())
    }

    /// Finds the current status for a Safe by its address.
    pub async fn find_by_address(
        &self,
        address: &[u8],
    ) -> Result<Option<SafeLastStatus>, AppError> {
        let status = sqlx::query_as::<_, SafeLastStatus>(
            r#"
            SELECT *
            FROM history_safelaststatus
            WHERE address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(status)
    }

    /// Returns all Safe addresses where the given address is an owner.
    ///
    /// Equivalent to Python's `SafeLastStatusManager.addresses_for_owner()`.
    /// Uses the PostgreSQL `= ANY(owners)` operator to search inside the bytea[] array.
    pub async fn addresses_for_owner(
        &self,
        owner: &[u8],
    ) -> Result<Vec<Vec<u8>>, AppError> {
        let rows = sqlx::query_as::<_, (Vec<u8>,)>(
            r#"
            SELECT address
            FROM history_safelaststatus
            WHERE $1 = ANY(owners)
            "#,
        )
        .bind(owner)
        .fetch_all(self.pool)
        .await?;

        Ok(rows.into_iter().map(|(addr,)| addr).collect())
    }

    /// Returns all Safe addresses where the given address is an enabled module.
    ///
    /// Equivalent to Python's `SafeLastStatusManager.addresses_for_module()`.
    /// Uses the PostgreSQL `= ANY(enabled_modules)` operator.
    pub async fn addresses_for_module(
        &self,
        module: &[u8],
    ) -> Result<Vec<Vec<u8>>, AppError> {
        let rows = sqlx::query_as::<_, (Vec<u8>,)>(
            r#"
            SELECT address
            FROM history_safelaststatus
            WHERE $1 = ANY(enabled_modules)
            "#,
        )
        .bind(module)
        .fetch_all(self.pool)
        .await?;

        Ok(rows.into_iter().map(|(addr,)| addr).collect())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::SafeLastStatusRepo<'_>>;
    }
}
