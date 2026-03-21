use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

use crate::errors::AppError;
use crate::models::multisig_transaction::MultisigTransaction;

// ── Ordering helpers ─────────────────────────────────────────────────────────

/// Allowed base ordering fields (without direction prefix).
/// Matches Django's `ordering_fields = ["nonce", "created", "modified"]`.
const ALLOWED_BASE_FIELDS: &[&str] = &["nonce", "created", "modified"];

const DEFAULT_ORDER: &str = "mt.nonce DESC, mt.created DESC";

/// Try to convert a single ordering token to an SQL fragment.
/// Returns `Some("mt.field ASC/DESC")` for valid fields, `None` otherwise.
/// Silently ignores unknown fields — matches Django DRF `OrderingFilter` behaviour.
fn ordering_to_sql(token: &str) -> Option<String> {
    let (field, dir) = if let Some(f) = token.strip_prefix('-') {
        (f, "DESC")
    } else {
        (token, "ASC")
    };
    if ALLOWED_BASE_FIELDS.contains(&field) {
        Some(format!("mt.{} {}", field, dir))
    } else {
        None // silently ignore unknown fields
    }
}

/// Validate an ordering string against the whitelist.
/// Kept for backwards compatibility — returns Ok for valid single fields.
pub fn validate_ordering(ordering: &str) -> Result<String, String> {
    ordering_to_sql(ordering).ok_or_else(|| {
        format!(
            "Ordering field is not valid, only {:?} are allowed",
            ALLOWED_BASE_FIELDS
        )
    })
}

/// Build the ORDER BY clause from an optional ordering param.
/// Supports comma-separated values (e.g. `nonce,submissionDate`).
/// Unknown fields are silently dropped — matches Django DRF behaviour.
/// Default ordering: nonce DESC, created DESC (matches Django's `-nonce, -created`).
pub fn build_order_clause(ordering: Option<&str>) -> Result<String, String> {
    match ordering {
        Some(o) if !o.is_empty() => {
            let clauses: Vec<String> = o
                .split(',')
                .filter_map(|token| ordering_to_sql(token.trim()))
                .collect();
            if clauses.is_empty() {
                // All fields were unknown — fall back to default (Django behaviour)
                Ok(DEFAULT_ORDER.to_string())
            } else {
                Ok(clauses.join(", "))
            }
        }
        _ => Ok(DEFAULT_ORDER.to_string()),
    }
}

// ── Filter struct ────────────────────────────────────────────────────────────

/// Filters for listing multisig transactions.
/// Maps to Django's `MultisigTransactionFilter` fields.
#[derive(Default)]
pub struct MultisigTxQueryFilter {
    pub trusted: Option<bool>,
    pub executed: Option<bool>,
    pub has_confirmations: Option<bool>,
    pub execution_date_gte: Option<DateTime<Utc>>,
    pub execution_date_lte: Option<DateTime<Utc>>,
    pub submission_date_gte: Option<DateTime<Utc>>,
    pub submission_date_lte: Option<DateTime<Utc>>,
    pub modified_gte: Option<DateTime<Utc>>,
    pub modified_lte: Option<DateTime<Utc>>,
    pub transaction_hash: Option<Vec<u8>>,   // ethereum_tx_id (32 bytes)
    pub safe_tx_hash: Option<Vec<u8>>,       // safe_tx_hash (32 bytes)
    pub nonce: Option<i64>,
    pub nonce_gte: Option<i64>,
    pub nonce_lte: Option<i64>,
    pub to: Option<Vec<u8>>,                 // 20-byte address
    pub value: Option<BigDecimal>,
    pub value_gt: Option<BigDecimal>,
    pub value_lt: Option<BigDecimal>,
    pub failed: Option<bool>,
    pub ordering: Option<String>,            // e.g. "-nonce", "created", "modified"
}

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

    /// Returns paginated multisig transactions for a Safe with the full filter set.
    ///
    /// Uses a fixed-parameter pattern (`$N::type IS NULL OR ...`) so every bind
    /// position is always present regardless of which filters are active.
    ///
    /// For `execution_date` filters the query JOINs through `history_ethereumtx`
    /// and `history_ethereumblock` to reach the block timestamp, matching Django's
    /// `ethereum_tx__block__timestamp` lookup.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe_filtered(
        &self,
        safe: &[u8],
        filter: &MultisigTxQueryFilter,
        limit: i64,
        offset: i64,
    ) -> Result<(i64, Vec<MultisigTransaction>), AppError> {
        let order_clause = build_order_clause(filter.ordering.as_deref())
            .map_err(|e| AppError::BadRequest(e))?;

        // Always include the LEFT JOINs because the WHERE clause references
        // eb.timestamp via the NULL-coalesce pattern.  The planner will
        // optimise them away when the execution_date params are NULL.
        let join_clause =
            "LEFT JOIN history_ethereumtx et ON mt.ethereum_tx_id = et.tx_hash \
             LEFT JOIN history_ethereumblock eb ON et.block_id = eb.number";

        // Build the WHERE conditions using the NULL-parameter pattern.
        // Parameters:
        //  $1  = safe (bytea)
        //  $2  = trusted (bool or null)
        //  $3  = executed (bool or null)
        //  $4  = has_confirmations (bool or null)
        //  $5  = execution_date_gte (timestamptz or null)
        //  $6  = execution_date_lte (timestamptz or null)
        //  $7  = submission_date_gte (timestamptz or null)
        //  $8  = submission_date_lte (timestamptz or null)
        //  $9  = modified_gte (timestamptz or null)
        //  $10 = modified_lte (timestamptz or null)
        //  $11 = transaction_hash (bytea or null)
        //  $12 = safe_tx_hash (bytea or null)
        //  $13 = nonce (bigint or null)
        //  $14 = nonce_gte (bigint or null)
        //  $15 = nonce_lte (bigint or null)
        //  $16 = to (bytea or null)
        //  $17 = value (numeric or null)
        //  $18 = value_gt (numeric or null)
        //  $19 = value_lt (numeric or null)
        //  $20 = failed (bool or null)
        //  $21 = limit
        //  $22 = offset

        let where_clause = r#"
            WHERE mt.safe = $1
              AND ($2::boolean IS NULL OR mt.trusted = $2)
              AND ($3::boolean IS NULL OR (mt.ethereum_tx_id IS NOT NULL) = $3)
              AND ($4::boolean IS NULL OR
                   CASE WHEN $4::boolean = TRUE THEN
                       EXISTS (SELECT 1 FROM history_multisigconfirmation mc
                               WHERE mc.multisig_transaction_hash = mt.safe_tx_hash)
                   ELSE
                       NOT EXISTS (SELECT 1 FROM history_multisigconfirmation mc
                                   WHERE mc.multisig_transaction_hash = mt.safe_tx_hash)
                   END)
              AND ($5::timestamptz IS NULL OR eb.timestamp >= $5)
              AND ($6::timestamptz IS NULL OR eb.timestamp <= $6)
              AND ($7::timestamptz IS NULL OR mt.created >= $7)
              AND ($8::timestamptz IS NULL OR mt.created <= $8)
              AND ($9::timestamptz IS NULL OR mt.modified >= $9)
              AND ($10::timestamptz IS NULL OR mt.modified <= $10)
              AND ($11::bytea IS NULL OR mt.ethereum_tx_id = $11)
              AND ($12::bytea IS NULL OR mt.safe_tx_hash = $12)
              AND ($13::bigint IS NULL OR mt.nonce = $13)
              AND ($14::bigint IS NULL OR mt.nonce >= $14)
              AND ($15::bigint IS NULL OR mt.nonce <= $15)
              AND ($16::bytea IS NULL OR mt."to" = $16)
              AND ($17::numeric IS NULL OR mt.value = $17)
              AND ($18::numeric IS NULL OR mt.value > $18)
              AND ($19::numeric IS NULL OR mt.value < $19)
              AND ($20::boolean IS NULL OR mt.failed = $20)
        "#;

        let count_sql = format!(
            "SELECT COUNT(*) FROM history_multisigtransaction mt {} {}",
            join_clause, where_clause
        );
        let data_sql = format!(
            "SELECT mt.* FROM history_multisigtransaction mt {} {} ORDER BY {} LIMIT $21 OFFSET $22",
            join_clause, where_clause, order_clause
        );

        let (count,): (i64,) = sqlx::query_as(&count_sql)
            .bind(safe)                                     // $1
            .bind(filter.trusted)                           // $2
            .bind(filter.executed)                          // $3
            .bind(filter.has_confirmations)                 // $4
            .bind(filter.execution_date_gte)                // $5
            .bind(filter.execution_date_lte)                // $6
            .bind(filter.submission_date_gte)                // $7
            .bind(filter.submission_date_lte)                // $8
            .bind(filter.modified_gte)                      // $9
            .bind(filter.modified_lte)                      // $10
            .bind(&filter.transaction_hash)                 // $11
            .bind(&filter.safe_tx_hash)                     // $12
            .bind(filter.nonce)                             // $13
            .bind(filter.nonce_gte)                         // $14
            .bind(filter.nonce_lte)                         // $15
            .bind(&filter.to)                               // $16
            .bind(&filter.value)                            // $17
            .bind(&filter.value_gt)                         // $18
            .bind(&filter.value_lt)                         // $19
            .bind(filter.failed)                            // $20
            .fetch_one(self.pool)
            .await?;

        let rows = sqlx::query_as::<_, MultisigTransaction>(&data_sql)
            .bind(safe)                                     // $1
            .bind(filter.trusted)                           // $2
            .bind(filter.executed)                          // $3
            .bind(filter.has_confirmations)                 // $4
            .bind(filter.execution_date_gte)                // $5
            .bind(filter.execution_date_lte)                // $6
            .bind(filter.submission_date_gte)                // $7
            .bind(filter.submission_date_lte)                // $8
            .bind(filter.modified_gte)                      // $9
            .bind(filter.modified_lte)                      // $10
            .bind(&filter.transaction_hash)                 // $11
            .bind(&filter.safe_tx_hash)                     // $12
            .bind(filter.nonce)                             // $13
            .bind(filter.nonce_gte)                         // $14
            .bind(filter.nonce_lte)                         // $15
            .bind(&filter.to)                               // $16
            .bind(&filter.value)                            // $17
            .bind(&filter.value_gt)                         // $18
            .bind(&filter.value_lt)                         // $19
            .bind(filter.failed)                            // $20
            .bind(limit)                                    // $21
            .bind(offset)                                   // $22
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

    /// Returns the count of distinct nonces for trusted multisig transactions belonging to the
    /// given Safe. Used by the v2 multisig transaction list endpoint.
    pub async fn count_unique_nonce(&self, safe: &[u8]) -> Result<i64, AppError> {
        let (count,): (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(DISTINCT nonce)
            FROM history_multisigtransaction
            WHERE safe = $1
              AND trusted = true
            "#,
        )
        .bind(safe)
        .fetch_one(self.pool)
        .await?;

        Ok(count)
    }

    /// Returns the count of distinct nonces for multisig transactions belonging to the given
    /// Safe, applying the same filter set as `list_for_safe_filtered`.
    pub async fn count_unique_nonce_filtered(
        &self,
        safe: &[u8],
        filter: &MultisigTxQueryFilter,
    ) -> Result<i64, AppError> {
        let join_clause =
            "LEFT JOIN history_ethereumtx et ON mt.ethereum_tx_id = et.tx_hash \
             LEFT JOIN history_ethereumblock eb ON et.block_id = eb.number";

        let where_clause = r#"
            WHERE mt.safe = $1
              AND ($2::boolean IS NULL OR mt.trusted = $2)
              AND ($3::boolean IS NULL OR (mt.ethereum_tx_id IS NOT NULL) = $3)
              AND ($4::boolean IS NULL OR
                   CASE WHEN $4::boolean = TRUE THEN
                       EXISTS (SELECT 1 FROM history_multisigconfirmation mc
                               WHERE mc.multisig_transaction_hash = mt.safe_tx_hash)
                   ELSE
                       NOT EXISTS (SELECT 1 FROM history_multisigconfirmation mc
                                   WHERE mc.multisig_transaction_hash = mt.safe_tx_hash)
                   END)
              AND ($5::timestamptz IS NULL OR eb.timestamp >= $5)
              AND ($6::timestamptz IS NULL OR eb.timestamp <= $6)
              AND ($7::timestamptz IS NULL OR mt.created >= $7)
              AND ($8::timestamptz IS NULL OR mt.created <= $8)
              AND ($9::timestamptz IS NULL OR mt.modified >= $9)
              AND ($10::timestamptz IS NULL OR mt.modified <= $10)
              AND ($11::bytea IS NULL OR mt.ethereum_tx_id = $11)
              AND ($12::bytea IS NULL OR mt.safe_tx_hash = $12)
              AND ($13::bigint IS NULL OR mt.nonce = $13)
              AND ($14::bigint IS NULL OR mt.nonce >= $14)
              AND ($15::bigint IS NULL OR mt.nonce <= $15)
              AND ($16::bytea IS NULL OR mt."to" = $16)
              AND ($17::numeric IS NULL OR mt.value = $17)
              AND ($18::numeric IS NULL OR mt.value > $18)
              AND ($19::numeric IS NULL OR mt.value < $19)
              AND ($20::boolean IS NULL OR mt.failed = $20)
        "#;

        let sql = format!(
            "SELECT COUNT(DISTINCT mt.nonce) FROM history_multisigtransaction mt {} {}",
            join_clause, where_clause
        );

        let (count,): (i64,) = sqlx::query_as(&sql)
            .bind(safe)                           // $1
            .bind(filter.trusted)                 // $2
            .bind(filter.executed)                // $3
            .bind(filter.has_confirmations)       // $4
            .bind(filter.execution_date_gte)      // $5
            .bind(filter.execution_date_lte)      // $6
            .bind(filter.submission_date_gte)      // $7
            .bind(filter.submission_date_lte)      // $8
            .bind(filter.modified_gte)            // $9
            .bind(filter.modified_lte)            // $10
            .bind(&filter.transaction_hash)       // $11
            .bind(&filter.safe_tx_hash)           // $12
            .bind(filter.nonce)                   // $13
            .bind(filter.nonce_gte)               // $14
            .bind(filter.nonce_lte)               // $15
            .bind(&filter.to)                     // $16
            .bind(&filter.value)                  // $17
            .bind(&filter.value_gt)               // $18
            .bind(&filter.value_lt)               // $19
            .bind(filter.failed)                  // $20
            .fetch_one(self.pool)
            .await?;

        Ok(count)
    }

    /// Marks an untrusted transaction as trusted and updates its modified timestamp.
    /// Mirrors Django's `post_save` signal on MultisigConfirmation which auto-trusts
    /// the parent transaction when a confirmation is added.
    /// No-op if the transaction is already trusted.
    pub async fn mark_trusted(&self, safe_tx_hash: &[u8]) -> Result<(), AppError> {
        sqlx::query(
            r#"
            UPDATE history_multisigtransaction
            SET trusted = true, modified = NOW()
            WHERE safe_tx_hash = $1 AND trusted = false
            "#,
        )
        .bind(safe_tx_hash)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Deletes a multisig transaction by its safe_tx_hash.
    /// Returns true if a row was deleted, false if no row matched.
    pub async fn delete_by_hash(&self, safe_tx_hash: &[u8]) -> Result<bool, AppError> {
        let result = sqlx::query(
            "DELETE FROM history_multisigtransaction WHERE safe_tx_hash = $1",
        )
        .bind(safe_tx_hash)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Repository tests require a live PostgreSQL connection and are integration tests.
    /// Unit-level struct construction is tested in the model module.
    #[test]
    fn test_repo_is_importable() {
        // Verifies the module compiles and types resolve.
        let _ = std::marker::PhantomData::<super::MultisigTransactionRepo<'_>>;
    }

    #[test]
    fn test_validate_ordering_valid_fields() {
        assert_eq!(validate_ordering("nonce").unwrap(), "mt.nonce ASC");
        assert_eq!(validate_ordering("-nonce").unwrap(), "mt.nonce DESC");
        assert_eq!(validate_ordering("created").unwrap(), "mt.created ASC");
        assert_eq!(validate_ordering("-created").unwrap(), "mt.created DESC");
        assert_eq!(validate_ordering("modified").unwrap(), "mt.modified ASC");
        assert_eq!(validate_ordering("-modified").unwrap(), "mt.modified DESC");
    }

    #[test]
    fn test_validate_ordering_rejects_invalid() {
        assert!(validate_ordering("value").is_err());
        assert!(validate_ordering("-safe").is_err());
        assert!(validate_ordering("safe_tx_hash").is_err());
        assert!(validate_ordering("").is_err());
        assert!(validate_ordering("nonce; DROP TABLE").is_err());
    }

    #[test]
    fn test_build_order_clause_default() {
        let clause = build_order_clause(None).unwrap();
        assert_eq!(clause, "mt.nonce DESC, mt.created DESC");
    }

    #[test]
    fn test_build_order_clause_explicit() {
        let clause = build_order_clause(Some("-modified")).unwrap();
        assert_eq!(clause, "mt.modified DESC");
        let clause = build_order_clause(Some("created")).unwrap();
        assert_eq!(clause, "mt.created ASC");
    }

    #[test]
    fn test_build_order_clause_invalid_falls_back_to_default() {
        // Django DRF OrderingFilter silently ignores unknown fields and uses default ordering.
        // build_order_clause matches this behaviour: unknown fields are dropped and when
        // all fields are unknown the default "mt.nonce DESC, mt.created DESC" is returned.
        let clause = build_order_clause(Some("invalid")).unwrap();
        assert_eq!(clause, DEFAULT_ORDER);
    }

    #[test]
    fn test_query_filter_default() {
        let f = MultisigTxQueryFilter::default();
        assert!(f.trusted.is_none());
        assert!(f.executed.is_none());
        assert!(f.has_confirmations.is_none());
        assert!(f.nonce.is_none());
        assert!(f.ordering.is_none());
    }
}

// ── Standalone helpers ──────────────────────────────────────────────────────

/// Resolves `confirmationsRequired` using the same 3-tier fallback as Django:
///
///   1. `SafeStatus.threshold` at the given nonce (newest internal_tx_id)
///   2. `SafeLastStatus.threshold` (current state)
///   3. `COUNT(confirmations)` for the given `safe_tx_hash` (last-resort)
///
/// Returns `None` only if all three tiers produce no rows (shouldn't happen
/// for a persisted MultisigTransaction).
pub async fn load_confirmations_required(
    pool: &sqlx::PgPool,
    safe: &[u8],
    nonce: &BigDecimal,
    safe_tx_hash: &[u8],
) -> Option<i64> {
    // Tier 1: SafeStatus at this nonce (ordered by internal_tx_id DESC to get
    // the threshold *before* any threshold-changing tx at the same nonce)
    let from_status: Option<(Option<i64>,)> = sqlx::query_as(
        r#"
        SELECT threshold::bigint
        FROM history_safestatus
        WHERE address = $1 AND nonce = $2
        ORDER BY internal_tx_id DESC
        LIMIT 1
        "#,
    )
    .bind(safe)
    .bind(nonce)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    if let Some((Some(t),)) = from_status {
        return Some(t);
    }

    // Tier 2: SafeLastStatus (current threshold)
    let from_last: Option<(Option<i64>,)> = sqlx::query_as(
        r#"
        SELECT threshold::bigint
        FROM history_safelaststatus
        WHERE address = $1
        "#,
    )
    .bind(safe)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    if let Some((Some(t),)) = from_last {
        return Some(t);
    }

    // Tier 3: COUNT of confirmations as last-resort fallback
    // (matches Django's Coalesce(Subquery(Count(confirmations)), 0))
    let from_confs: Option<(i64,)> = sqlx::query_as(
        r#"
        SELECT COUNT(*)
        FROM history_multisigconfirmation
        WHERE multisig_transaction_hash = $1
        "#,
    )
    .bind(safe_tx_hash)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    from_confs.map(|(c,)| if c > 0 { c } else { 0 })
}
