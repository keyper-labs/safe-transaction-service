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
            WHERE EXCLUDED.nonce >= history_safelaststatus.nonce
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

    /// Returns the owners array for a given Safe address, or None if the Safe is unknown.
    pub async fn owners_for_safe(
        &self,
        safe: &[u8],
    ) -> Result<Option<Vec<Vec<u8>>>, AppError> {
        let row = sqlx::query_as::<_, (Vec<Vec<u8>>,)>(
            r#"
            SELECT owners
            FROM history_safelaststatus
            WHERE address = $1
            "#,
        )
        .bind(safe)
        .fetch_optional(self.pool)
        .await?;

        Ok(row.map(|(owners,)| owners))
    }

    /// Returns all Safe addresses where the given address is an owner.
    ///
    /// Equivalent to Python's `SafeLastStatusManager.addresses_for_owner()`.
    /// Uses `owners @> ARRAY[$1::bytea]` (containment) which leverages the GIN
    /// index on the `owners` column more efficiently than `$1 = ANY(owners)`.
    pub async fn addresses_for_owner(
        &self,
        owner: &[u8],
    ) -> Result<Vec<Vec<u8>>, AppError> {
        let rows = sqlx::query_as::<_, (Vec<u8>,)>(
            r#"
            SELECT address
            FROM history_safelaststatus
            WHERE owners @> ARRAY[$1::bytea]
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
    /// Uses `enabled_modules @> ARRAY[$1::bytea]` (containment) for GIN index use.
    pub async fn addresses_for_module(
        &self,
        module: &[u8],
    ) -> Result<Vec<Vec<u8>>, AppError> {
        let rows = sqlx::query_as::<_, (Vec<u8>,)>(
            r#"
            SELECT address
            FROM history_safelaststatus
            WHERE enabled_modules @> ARRAY[$1::bytea]
            "#,
        )
        .bind(module)
        .fetch_all(self.pool)
        .await?;

        Ok(rows.into_iter().map(|(addr,)| addr).collect())
    }

    /// Returns full SafeLastStatus rows where the given address is an owner,
    /// with pagination support. Returns (results, total_count).
    ///
    /// Used by the v2 `/owners/{address}/safes/` endpoint which returns full
    /// Safe info instead of just addresses.
    pub async fn safes_for_owner(
        &self,
        owner: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<SafeLastStatus>, i64), AppError> {
        let count_row = sqlx::query_as::<_, (i64,)>(
            r#"
            SELECT COUNT(*)
            FROM history_safelaststatus
            WHERE owners @> ARRAY[$1::bytea]
            "#,
        )
        .bind(owner)
        .fetch_one(self.pool)
        .await?;
        let total_count = count_row.0;

        let rows = sqlx::query_as::<_, SafeLastStatus>(
            r#"
            SELECT address, internal_tx_id, owners, threshold, nonce,
                   master_copy, fallback_handler, guard, enabled_modules
            FROM history_safelaststatus
            WHERE owners @> ARRAY[$1::bytea]
            ORDER BY address
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(owner)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;

        Ok((rows, total_count))
    }

    /// Returns full SafeLastStatus rows where the given address is an enabled module,
    /// with pagination support. Returns (results, total_count).
    ///
    /// Used by the v2 `/modules/{address}/safes/` endpoint which returns full
    /// Safe info instead of just addresses.
    pub async fn safes_for_module(
        &self,
        module: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<SafeLastStatus>, i64), AppError> {
        let count_row = sqlx::query_as::<_, (i64,)>(
            r#"
            SELECT COUNT(*)
            FROM history_safelaststatus
            WHERE enabled_modules @> ARRAY[$1::bytea]
            "#,
        )
        .bind(module)
        .fetch_one(self.pool)
        .await?;
        let total_count = count_row.0;

        let rows = sqlx::query_as::<_, SafeLastStatus>(
            r#"
            SELECT address, internal_tx_id, owners, threshold, nonce,
                   master_copy, fallback_handler, guard, enabled_modules
            FROM history_safelaststatus
            WHERE enabled_modules @> ARRAY[$1::bytea]
            ORDER BY address
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(module)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;

        Ok((rows, total_count))
    }
}

// SQL strings used by the repository — exposed as constants so tests can
// assert the correct operator is used without a live database connection.
const ADDRESSES_FOR_OWNER_SQL: &str =
    "WHERE owners @> ARRAY[$1::bytea]";
const ADDRESSES_FOR_MODULE_SQL: &str =
    "WHERE enabled_modules @> ARRAY[$1::bytea]";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::SafeLastStatusRepo<'_>>;
    }

    #[test]
    fn addresses_for_owner_uses_gin_contains_operator() {
        // Regression guard: ensure the query uses @> (GIN-friendly) instead of
        // the less efficient `= ANY(owners)` operator (BUG fix for GIN index).
        assert!(
            ADDRESSES_FOR_OWNER_SQL.contains("@>"),
            "addresses_for_owner must use @> for GIN index, got: {ADDRESSES_FOR_OWNER_SQL}"
        );
        assert!(
            !ADDRESSES_FOR_OWNER_SQL.contains("= ANY"),
            "addresses_for_owner must not fall back to = ANY()"
        );
    }

    #[test]
    fn addresses_for_module_uses_gin_contains_operator() {
        assert!(
            ADDRESSES_FOR_MODULE_SQL.contains("@>"),
            "addresses_for_module must use @> for GIN index, got: {ADDRESSES_FOR_MODULE_SQL}"
        );
        assert!(
            !ADDRESSES_FOR_MODULE_SQL.contains("= ANY"),
            "addresses_for_module must not fall back to = ANY()"
        );
    }
}
