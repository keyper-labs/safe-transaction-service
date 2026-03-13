use chrono::{DateTime, Utc};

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

    /// Upserts a delegate record: inserts if it does not exist, otherwise updates
    /// label and expiry_date.
    ///
    /// Used by v2 endpoints which support `expiry_date`.
    /// Returns `true` if a new row was created, `false` if an existing row was updated.
    pub async fn upsert(
        &self,
        safe_contract_id: Option<&[u8]>,
        delegate: &[u8],
        delegator: &[u8],
        label: &str,
        expiry_date: Option<DateTime<Utc>>,
    ) -> Result<bool, AppError> {
        // Check for existing row first. This handles NULL safe_contract_id correctly
        // (IS NULL vs = $1) and gives us a reliable created/updated signal.
        let existing = if safe_contract_id.is_some() {
            sqlx::query_as::<_, SafeContractDelegate>(
                r#"
                SELECT * FROM history_safecontractdelegate
                WHERE safe_contract_id = $1
                  AND delegate = $2
                  AND delegator = $3
                LIMIT 1
                "#,
            )
            .bind(safe_contract_id)
            .bind(delegate)
            .bind(delegator)
            .fetch_optional(self.pool)
            .await?
        } else {
            sqlx::query_as::<_, SafeContractDelegate>(
                r#"
                SELECT * FROM history_safecontractdelegate
                WHERE safe_contract_id IS NULL
                  AND delegate = $1
                  AND delegator = $2
                LIMIT 1
                "#,
            )
            .bind(delegate)
            .bind(delegator)
            .fetch_optional(self.pool)
            .await?
        };

        if let Some(row) = existing {
            sqlx::query(
                r#"
                UPDATE history_safecontractdelegate
                SET label = $1, expiry_date = $2
                WHERE id = $3
                "#,
            )
            .bind(label)
            .bind(expiry_date)
            .bind(row.id)
            .execute(self.pool)
            .await?;
            Ok(false)
        } else {
            sqlx::query(
                r#"
                INSERT INTO history_safecontractdelegate
                    (safe_contract_id, delegate, delegator, label, read, write, expiry_date)
                VALUES ($1, $2, $3, $4, TRUE, TRUE, $5)
                "#,
            )
            .bind(safe_contract_id)
            .bind(delegate)
            .bind(delegator)
            .bind(label)
            .bind(expiry_date)
            .execute(self.pool)
            .await?;
            Ok(true)
        }
    }

    /// Returns delegates valid for a specific Safe, matching Django's
    /// `SafeContractDelegateManager.get_for_safe()`.
    ///
    /// Logic: (safe_contract_id = safe OR safe_contract_id IS NULL)
    ///        AND delegator IN (owner_addresses)
    ///        AND (expiry_date IS NULL OR expiry_date > now())
    pub async fn get_for_safe(
        &self,
        safe: &[u8],
        owner_addresses: &[Vec<u8>],
    ) -> Result<Vec<SafeContractDelegate>, AppError> {
        if owner_addresses.is_empty() {
            return Ok(vec![]);
        }

        let rows = sqlx::query_as::<_, SafeContractDelegate>(
            r#"
            SELECT *
            FROM history_safecontractdelegate
            WHERE (safe_contract_id = $1 OR safe_contract_id IS NULL)
              AND delegator = ANY($2::bytea[])
              AND (expiry_date IS NULL OR expiry_date > NOW())
            ORDER BY id
            "#,
        )
        .bind(safe)
        .bind(owner_addresses)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Checks whether `delegate` is an authorized delegate for the given Safe.
    ///
    /// Matches Django's `SafeContractDelegateManager.get_for_safe_and_delegate()`.
    pub async fn is_delegate_for_safe(
        &self,
        safe: &[u8],
        delegate: &[u8],
        owner_addresses: &[Vec<u8>],
    ) -> Result<bool, AppError> {
        if owner_addresses.is_empty() {
            return Ok(false);
        }

        let row: Option<(i32,)> = sqlx::query_as(
            r#"
            SELECT 1
            FROM history_safecontractdelegate
            WHERE (safe_contract_id = $1 OR safe_contract_id IS NULL)
              AND delegate = $2
              AND delegator = ANY($3::bytea[])
              AND (expiry_date IS NULL OR expiry_date > NOW())
            LIMIT 1
            "#,
        )
        .bind(safe)
        .bind(delegate)
        .bind(owner_addresses)
        .fetch_optional(self.pool)
        .await?;

        Ok(row.is_some())
    }

    /// Returns the set of distinct delegate addresses for a Safe's owners.
    ///
    /// Matches Django's `SafeContractDelegateManager.get_delegates_for_safe_and_owners()`.
    pub async fn get_delegates_for_safe_and_owners(
        &self,
        safe: &[u8],
        owner_addresses: &[Vec<u8>],
    ) -> Result<Vec<Vec<u8>>, AppError> {
        if owner_addresses.is_empty() {
            return Ok(vec![]);
        }

        let rows = sqlx::query_as::<_, (Vec<u8>,)>(
            r#"
            SELECT DISTINCT delegate
            FROM history_safecontractdelegate
            WHERE (safe_contract_id = $1 OR safe_contract_id IS NULL)
              AND delegator = ANY($2::bytea[])
              AND (expiry_date IS NULL OR expiry_date > NOW())
            "#,
        )
        .bind(safe)
        .bind(owner_addresses)
        .fetch_all(self.pool)
        .await?;

        Ok(rows.into_iter().map(|(d,)| d).collect())
    }

    /// Deletes delegates for a specific owner in a Safe.
    ///
    /// Matches Django's `SafeContractDelegateManager.remove_delegates_for_owner_in_safe()`.
    pub async fn remove_delegates_for_owner_in_safe(
        &self,
        safe: &[u8],
        owner: &[u8],
    ) -> Result<u64, AppError> {
        let result = sqlx::query(
            r#"
            DELETE FROM history_safecontractdelegate
            WHERE safe_contract_id = $1
              AND delegator = $2
            "#,
        )
        .bind(safe)
        .bind(owner)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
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
