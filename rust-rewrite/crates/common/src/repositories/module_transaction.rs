use crate::errors::AppError;
use crate::models::module_transaction::ModuleTransaction;

/// Filter parameters for module transaction queries, matching Django's ModuleTransactionFilter.
#[derive(Debug, Default)]
pub struct ModuleTxQueryFilter {
    pub module: Option<Vec<u8>>,
    pub to: Option<Vec<u8>>,
    pub operation: Option<i16>,
    pub failed: Option<bool>,
    pub transaction_hash: Option<Vec<u8>>,
    pub block_number: Option<i64>,
    pub block_number_gt: Option<i64>,
    pub block_number_lt: Option<i64>,
    /// Ordering field: "created" (ASC) or "-created" (DESC, the default).
    pub ordering: Option<String>,
}

impl ModuleTxQueryFilter {
    /// Returns true if no filters are set.
    pub fn is_empty(&self) -> bool {
        self.module.is_none()
            && self.to.is_none()
            && self.operation.is_none()
            && self.failed.is_none()
            && self.transaction_hash.is_none()
            && self.block_number.is_none()
            && self.block_number_gt.is_none()
            && self.block_number_lt.is_none()
            && self.ordering.is_none()
    }

    /// Returns the SQL ORDER BY direction based on the ordering field.
    fn order_direction(&self) -> &str {
        match self.ordering.as_deref() {
            Some("created") => "ASC",
            _ => "DESC", // default and "-created"
        }
    }
}

/// Repository for `history_moduletransaction` table operations.
pub struct ModuleTransactionRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> ModuleTransactionRepo<'a> {
    /// Returns paginated module transactions for a Safe, ordered by creation time descending.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<ModuleTransaction>), AppError> {
        let (count,): (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(*)
            FROM history_moduletransaction
            WHERE safe = $1
            "#,
        )
        .bind(safe)
        .fetch_one(self.pool)
        .await?;

        let rows = sqlx::query_as::<_, ModuleTransaction>(
            r#"
            SELECT *
            FROM history_moduletransaction
            WHERE safe = $1
            ORDER BY created DESC, internal_tx_id DESC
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

    /// Returns paginated module transactions with filters applied.
    ///
    /// Uses JOINs to `history_internaltx` and `history_ethereumtx` for
    /// transaction_hash and block_number filters.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe_filtered(
        &self,
        safe: &[u8],
        filter: &ModuleTxQueryFilter,
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<ModuleTransaction>), AppError> {
        let order_dir = filter.order_direction();

        // Count query
        let count_sql = format!(
            r#"
            SELECT COUNT(*)
            FROM history_moduletransaction mt
            LEFT JOIN history_internaltx it ON mt.internal_tx_id = it.id
            LEFT JOIN history_ethereumtx et ON it.ethereum_tx_id = et.tx_hash
            WHERE mt.safe = $1
              AND ($2::bytea IS NULL OR mt.module = $2)
              AND ($3::bytea IS NULL OR mt."to" = $3)
              AND ($4::int2 IS NULL OR mt.operation = $4)
              AND ($5::boolean IS NULL OR mt.failed = $5)
              AND ($6::bytea IS NULL OR it.ethereum_tx_id = $6)
              AND ($7::int8 IS NULL OR et.block_id = $7::int4)
              AND ($8::int8 IS NULL OR et.block_id > $8::int4)
              AND ($9::int8 IS NULL OR et.block_id < $9::int4)
            "#,
        );

        let (count,): (i64,) = sqlx::query_as(&count_sql)
            .bind(safe)
            .bind(&filter.module)
            .bind(&filter.to)
            .bind(&filter.operation)
            .bind(&filter.failed)
            .bind(&filter.transaction_hash)
            .bind(&filter.block_number)
            .bind(&filter.block_number_gt)
            .bind(&filter.block_number_lt)
            .fetch_one(self.pool)
            .await?;

        // Data query
        let data_sql = format!(
            r#"
            SELECT mt.*
            FROM history_moduletransaction mt
            LEFT JOIN history_internaltx it ON mt.internal_tx_id = it.id
            LEFT JOIN history_ethereumtx et ON it.ethereum_tx_id = et.tx_hash
            WHERE mt.safe = $1
              AND ($2::bytea IS NULL OR mt.module = $2)
              AND ($3::bytea IS NULL OR mt."to" = $3)
              AND ($4::int2 IS NULL OR mt.operation = $4)
              AND ($5::boolean IS NULL OR mt.failed = $5)
              AND ($6::bytea IS NULL OR it.ethereum_tx_id = $6)
              AND ($7::int8 IS NULL OR et.block_id = $7::int4)
              AND ($8::int8 IS NULL OR et.block_id > $8::int4)
              AND ($9::int8 IS NULL OR et.block_id < $9::int4)
            ORDER BY mt.created {order_dir}, mt.internal_tx_id {order_dir}
            LIMIT $10 OFFSET $11
            "#,
        );

        let rows = sqlx::query_as::<_, ModuleTransaction>(&data_sql)
            .bind(safe)
            .bind(&filter.module)
            .bind(&filter.to)
            .bind(&filter.operation)
            .bind(&filter.failed)
            .bind(&filter.transaction_hash)
            .bind(&filter.block_number)
            .bind(&filter.block_number_gt)
            .bind(&filter.block_number_lt)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok((count, rows))
    }

    /// Returns module transactions (with trace_address) whose internal_tx links to any of the given ethereum_tx_ids.
    /// Used by the all-transactions endpoint to identify which tx ids are module txs.
    pub async fn find_by_ethereum_tx_ids(
        &self,
        safe: &[u8],
        tx_ids: &[Vec<u8>],
    ) -> Result<Vec<crate::models::module_transaction::ModuleTransactionWithTrace>, AppError> {
        use crate::models::module_transaction::ModuleTransactionWithTrace;
        if tx_ids.is_empty() {
            return Ok(vec![]);
        }
        let rows = sqlx::query_as::<_, ModuleTransactionWithTrace>(
            r#"
            SELECT mt.*, it.trace_address
            FROM history_moduletransaction mt
            JOIN history_internaltx it ON mt.internal_tx_id = it.id
            WHERE mt.safe = $1
              AND it.ethereum_tx_id = ANY($2::bytea[])
            ORDER BY mt.created DESC, mt.internal_tx_id DESC
            "#,
        )
        .bind(safe)
        .bind(tx_ids)
        .fetch_all(self.pool)
        .await?;
        Ok(rows)
    }

    /// Returns the ethereum_tx_id for a module transaction (via internal_tx JOIN).
    pub async fn get_ethereum_tx_id(
        &self,
        internal_tx_id: i64,
    ) -> Result<Option<Vec<u8>>, AppError> {
        let row: Option<(Vec<u8>,)> = sqlx::query_as(
            "SELECT ethereum_tx_id FROM history_internaltx WHERE id = $1",
        )
        .bind(internal_tx_id)
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|r| r.0))
    }

    /// Finds a single module transaction by its associated internal transaction's
    /// ethereum_tx_id and trace_address.
    pub async fn find_by_internal_tx(
        &self,
        tx_hash: &[u8],
        trace_address: &str,
    ) -> Result<Option<ModuleTransaction>, AppError> {
        let row = sqlx::query_as::<_, ModuleTransaction>(
            r#"
            SELECT mt.*
            FROM history_moduletransaction mt
            JOIN history_internaltx it ON mt.internal_tx_id = it.id
            WHERE it.ethereum_tx_id = $1
              AND it.trace_address = $2
            "#,
        )
        .bind(tx_hash)
        .bind(trace_address)
        .fetch_optional(self.pool)
        .await?;
        Ok(row)
    }

    /// Returns a map from internal_tx_id to ethereum_tx_id for the given internal_tx_ids.
    pub async fn get_ethereum_tx_ids_for_internal_txs(
        &self,
        internal_tx_ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, Vec<u8>>, AppError> {
        if internal_tx_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(
            "SELECT id, ethereum_tx_id FROM history_internaltx WHERE id = ANY($1::bigint[])",
        )
        .bind(internal_tx_ids)
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::ModuleTransactionRepo<'_>>;
    }

    #[test]
    fn test_module_tx_query_filter_default_is_empty() {
        let filter = ModuleTxQueryFilter::default();
        assert!(filter.is_empty());
    }

    #[test]
    fn test_module_tx_query_filter_not_empty_with_module() {
        let filter = ModuleTxQueryFilter {
            module: Some(vec![1u8; 20]),
            ..Default::default()
        };
        assert!(!filter.is_empty());
    }

    #[test]
    fn test_order_direction_default_is_desc() {
        let filter = ModuleTxQueryFilter::default();
        assert_eq!(filter.order_direction(), "DESC");
    }

    #[test]
    fn test_order_direction_created_is_asc() {
        let filter = ModuleTxQueryFilter {
            ordering: Some("created".to_string()),
            ..Default::default()
        };
        assert_eq!(filter.order_direction(), "ASC");
    }

    #[test]
    fn test_order_direction_minus_created_is_desc() {
        let filter = ModuleTxQueryFilter {
            ordering: Some("-created".to_string()),
            ..Default::default()
        };
        assert_eq!(filter.order_direction(), "DESC");
    }
}
