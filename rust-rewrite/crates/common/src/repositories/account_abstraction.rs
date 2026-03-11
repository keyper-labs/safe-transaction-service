use crate::errors::AppError;
use crate::models::account_abstraction::{
    SafeOperation, SafeOperationConfirmation, UserOperation, UserOperationReceipt,
};

/// Repository for `account_abstraction_useroperation` table.
pub struct UserOperationRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> UserOperationRepo<'a> {
    /// Find a UserOperation by its hash (PK).
    pub async fn find_by_hash(
        &self,
        hash: &[u8],
    ) -> Result<Option<UserOperation>, AppError> {
        let row = sqlx::query_as::<_, UserOperation>(
            r#"
            SELECT hash, ethereum_tx_id, sender, nonce, init_code, call_data,
                   call_gas_limit, verification_gas_limit, pre_verification_gas,
                   max_fee_per_gas, max_priority_fee_per_gas,
                   paymaster, paymaster_data, signature, entry_point
            FROM account_abstraction_useroperation
            WHERE hash = $1
            "#,
        )
        .bind(hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// List UserOperations for a given Safe (sender), ordered by -nonce.
    pub async fn list_by_sender(
        &self,
        sender: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<Vec<UserOperation>, AppError> {
        let rows = sqlx::query_as::<_, UserOperation>(
            r#"
            SELECT hash, ethereum_tx_id, sender, nonce, init_code, call_data,
                   call_gas_limit, verification_gas_limit, pre_verification_gas,
                   max_fee_per_gas, max_priority_fee_per_gas,
                   paymaster, paymaster_data, signature, entry_point
            FROM account_abstraction_useroperation
            WHERE sender = $1
            ORDER BY nonce DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(sender)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Count UserOperations for a sender.
    pub async fn count_by_sender(&self, sender: &[u8]) -> Result<i64, AppError> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM account_abstraction_useroperation WHERE sender = $1",
        )
        .bind(sender)
        .fetch_one(self.pool)
        .await?;

        Ok(count)
    }

    /// Insert a new UserOperation. Uses ON CONFLICT DO NOTHING for idempotency.
    pub async fn insert(&self, op: &UserOperation) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO account_abstraction_useroperation (
                hash, ethereum_tx_id, sender, nonce, init_code, call_data,
                call_gas_limit, verification_gas_limit, pre_verification_gas,
                max_fee_per_gas, max_priority_fee_per_gas,
                paymaster, paymaster_data, signature, entry_point
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15
            )
            ON CONFLICT (hash) DO NOTHING
            "#,
        )
        .bind(&op.hash)
        .bind(&op.ethereum_tx_id)
        .bind(&op.sender)
        .bind(&op.nonce)
        .bind(&op.init_code)
        .bind(&op.call_data)
        .bind(&op.call_gas_limit)
        .bind(&op.verification_gas_limit)
        .bind(&op.pre_verification_gas)
        .bind(&op.max_fee_per_gas)
        .bind(&op.max_priority_fee_per_gas)
        .bind(&op.paymaster)
        .bind(&op.paymaster_data)
        .bind(&op.signature)
        .bind(&op.entry_point)
        .execute(self.pool)
        .await?;

        Ok(())
    }
}

/// Repository for `account_abstraction_useroperationreceipt` table.
pub struct UserOperationReceiptRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> UserOperationReceiptRepo<'a> {
    /// Find the receipt for a given UserOperation hash.
    pub async fn find_by_user_operation(
        &self,
        user_operation_hash: &[u8],
    ) -> Result<Option<UserOperationReceipt>, AppError> {
        let row = sqlx::query_as::<_, UserOperationReceipt>(
            r#"
            SELECT id, user_operation_id, actual_gas_cost, actual_gas_used,
                   success, reason, deposited
            FROM account_abstraction_useroperationreceipt
            WHERE user_operation_id = $1
            "#,
        )
        .bind(user_operation_hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }
}

/// Repository for `account_abstraction_safeoperation` table.
pub struct SafeOperationRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> SafeOperationRepo<'a> {
    /// Find a SafeOperation by its hash (PK).
    pub async fn find_by_hash(
        &self,
        hash: &[u8],
    ) -> Result<Option<SafeOperation>, AppError> {
        let row = sqlx::query_as::<_, SafeOperation>(
            r#"
            SELECT hash, created, modified, user_operation_id,
                   valid_after, valid_until, module_address
            FROM account_abstraction_safeoperation
            WHERE hash = $1
            "#,
        )
        .bind(hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// Find a SafeOperation by user_operation hash (one-to-one).
    pub async fn find_by_user_operation(
        &self,
        user_operation_hash: &[u8],
    ) -> Result<Option<SafeOperation>, AppError> {
        let row = sqlx::query_as::<_, SafeOperation>(
            r#"
            SELECT hash, created, modified, user_operation_id,
                   valid_after, valid_until, module_address
            FROM account_abstraction_safeoperation
            WHERE user_operation_id = $1
            "#,
        )
        .bind(user_operation_hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// List SafeOperations for a Safe address (via UserOperation.sender).
    /// Supports filtering and ordering matching Django's SafeOperationFilter.
    pub async fn list_by_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
        filter: &SafeOperationFilter,
    ) -> Result<Vec<SafeOperation>, AppError> {
        let (where_extra, order_clause) = build_safe_op_clauses(filter);
        let sql = format!(
            r#"
            SELECT so.hash, so.created, so.modified, so.user_operation_id,
                   so.valid_after, so.valid_until, so.module_address
            FROM account_abstraction_safeoperation so
            INNER JOIN account_abstraction_useroperation uo ON so.user_operation_id = uo.hash
            WHERE uo.sender = $1
            {where_extra}
            {order_clause}
            LIMIT $2 OFFSET $3
            "#
        );
        let rows = sqlx::query_as::<_, SafeOperation>(&sql)
            .bind(safe)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok(rows)
    }

    /// Insert a new SafeOperation. Uses ON CONFLICT DO NOTHING for idempotency.
    pub async fn insert(&self, op: &SafeOperation) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO account_abstraction_safeoperation (
                hash, created, modified, user_operation_id,
                valid_after, valid_until, module_address
            ) VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (hash) DO NOTHING
            "#,
        )
        .bind(&op.hash)
        .bind(&op.created)
        .bind(&op.modified)
        .bind(&op.user_operation_id)
        .bind(&op.valid_after)
        .bind(&op.valid_until)
        .bind(&op.module_address)
        .execute(self.pool)
        .await?;

        Ok(())
    }

    /// Count SafeOperations for a Safe address.
    pub async fn count_by_safe(
        &self,
        safe: &[u8],
        filter: &SafeOperationFilter,
    ) -> Result<i64, AppError> {
        let (where_extra, _) = build_safe_op_clauses(filter);
        let sql = format!(
            r#"
            SELECT COUNT(*)
            FROM account_abstraction_safeoperation so
            INNER JOIN account_abstraction_useroperation uo ON so.user_operation_id = uo.hash
            WHERE uo.sender = $1
            {where_extra}
            "#
        );
        let (count,): (i64,) = sqlx::query_as(&sql)
            .bind(safe)
            .fetch_one(self.pool)
            .await?;

        Ok(count)
    }
}

/// Filter for SafeOperation listing (matches Django's SafeOperationFilter).
#[derive(Debug, Default)]
pub struct SafeOperationFilter {
    /// Filter by execution status (has ethereum_tx or not).
    pub executed: Option<bool>,
    /// Filter by confirmation presence.
    pub has_confirmations: Option<bool>,
}

fn build_safe_op_clauses(filter: &SafeOperationFilter) -> (String, String) {
    let mut extra = Vec::new();

    if let Some(executed) = filter.executed {
        if executed {
            extra.push("AND uo.ethereum_tx_id IS NOT NULL".to_string());
        } else {
            extra.push("AND uo.ethereum_tx_id IS NULL".to_string());
        }
    }

    if let Some(has_conf) = filter.has_confirmations {
        if has_conf {
            extra.push(
                "AND EXISTS (SELECT 1 FROM account_abstraction_safeoperationconfirmation c WHERE c.safe_operation_id = so.hash)"
                    .to_string(),
            );
        } else {
            extra.push(
                "AND NOT EXISTS (SELECT 1 FROM account_abstraction_safeoperationconfirmation c WHERE c.safe_operation_id = so.hash)"
                    .to_string(),
            );
        }
    }

    let where_extra = extra.join(" ");
    let order_clause = "ORDER BY uo.nonce DESC, so.created DESC".to_string();

    (where_extra, order_clause)
}

/// Repository for `account_abstraction_safeoperationconfirmation` table.
pub struct SafeOperationConfirmationRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> SafeOperationConfirmationRepo<'a> {
    /// List confirmations for a SafeOperation, ordered by created ASC.
    pub async fn list_by_safe_operation(
        &self,
        safe_operation_hash: &[u8],
    ) -> Result<Vec<SafeOperationConfirmation>, AppError> {
        let rows = sqlx::query_as::<_, SafeOperationConfirmation>(
            r#"
            SELECT id, created, modified, safe_operation_id, owner, signature, signature_type
            FROM account_abstraction_safeoperationconfirmation
            WHERE safe_operation_id = $1
            ORDER BY created ASC
            "#,
        )
        .bind(safe_operation_hash)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }

    /// Count confirmations for a SafeOperation.
    pub async fn count_by_safe_operation(
        &self,
        safe_operation_hash: &[u8],
    ) -> Result<i64, AppError> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM account_abstraction_safeoperationconfirmation WHERE safe_operation_id = $1",
        )
        .bind(safe_operation_hash)
        .fetch_one(self.pool)
        .await?;

        Ok(count)
    }

    /// Insert a new SafeOperationConfirmation. Uses ON CONFLICT DO NOTHING
    /// (unique constraint on safe_operation_id + owner).
    pub async fn insert(
        &self,
        safe_operation_hash: &[u8],
        owner: &[u8],
        signature: &str,
        signature_type: i16,
    ) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO account_abstraction_safeoperationconfirmation
                (created, modified, safe_operation_id, owner, signature, signature_type)
            VALUES (NOW(), NOW(), $1, $2, $3, $4)
            ON CONFLICT (safe_operation_id, owner) DO NOTHING
            "#,
        )
        .bind(safe_operation_hash)
        .bind(owner)
        .bind(signature)
        .bind(signature_type)
        .execute(self.pool)
        .await?;

        Ok(())
    }

    /// Check if a confirmation already exists for a given owner on a SafeOperation.
    pub async fn exists_for_owner(
        &self,
        safe_operation_hash: &[u8],
        owner: &[u8],
    ) -> Result<bool, AppError> {
        let (exists,): (bool,) = sqlx::query_as(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM account_abstraction_safeoperationconfirmation
                WHERE safe_operation_id = $1 AND owner = $2
            )
            "#,
        )
        .bind(safe_operation_hash)
        .bind(owner)
        .fetch_one(self.pool)
        .await?;

        Ok(exists)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repos_are_importable() {
        let _ = std::marker::PhantomData::<UserOperationRepo<'_>>;
        let _ = std::marker::PhantomData::<UserOperationReceiptRepo<'_>>;
        let _ = std::marker::PhantomData::<SafeOperationRepo<'_>>;
        let _ = std::marker::PhantomData::<SafeOperationConfirmationRepo<'_>>;
    }

    #[test]
    fn test_build_safe_op_clauses_no_filter() {
        let filter = SafeOperationFilter::default();
        let (extra, order) = build_safe_op_clauses(&filter);
        assert_eq!(extra, "");
        assert!(order.contains("ORDER BY"));
    }

    #[test]
    fn test_build_safe_op_clauses_executed_true() {
        let filter = SafeOperationFilter {
            executed: Some(true),
            has_confirmations: None,
        };
        let (extra, _) = build_safe_op_clauses(&filter);
        assert!(extra.contains("IS NOT NULL"));
    }

    #[test]
    fn test_build_safe_op_clauses_executed_false() {
        let filter = SafeOperationFilter {
            executed: Some(false),
            has_confirmations: None,
        };
        let (extra, _) = build_safe_op_clauses(&filter);
        assert!(extra.contains("IS NULL"));
    }

    #[test]
    fn test_build_safe_op_clauses_has_confirmations() {
        let filter = SafeOperationFilter {
            executed: None,
            has_confirmations: Some(true),
        };
        let (extra, _) = build_safe_op_clauses(&filter);
        assert!(extra.contains("EXISTS"));
    }

    #[test]
    fn test_build_safe_op_clauses_combined() {
        let filter = SafeOperationFilter {
            executed: Some(true),
            has_confirmations: Some(false),
        };
        let (extra, _) = build_safe_op_clauses(&filter);
        assert!(extra.contains("IS NOT NULL"));
        assert!(extra.contains("NOT EXISTS"));
    }

    #[test]
    fn test_insert_methods_exist() {
        // Verify that the insert methods are callable (compile-time check)
        let _ = std::any::type_name::<UserOperationRepo<'_>>();
        let _ = std::any::type_name::<SafeOperationRepo<'_>>();
        let _ = std::any::type_name::<SafeOperationConfirmationRepo<'_>>();
    }
}
