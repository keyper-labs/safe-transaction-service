use chrono::{DateTime, Utc};
use sqlx::types::BigDecimal;

use crate::errors::AppError;

/// Unified transfer row from the UNION ALL of ERC20, ERC721, and Ether transfers.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TransferRow {
    pub transfer_type: String,              // "ERC20_TRANSFER", "ERC721_TRANSFER", "ETHER_TRANSFER"
    pub ethereum_tx_id: Vec<u8>,            // 32 bytes
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    pub from_addr: Vec<u8>,                 // 20 bytes
    pub to_addr: Option<Vec<u8>>,           // 20 bytes, nullable for internal txs
    pub token_address: Option<Vec<u8>>,     // 20 bytes, None for ether transfers
    pub value: Option<BigDecimal>,          // ERC20/ether value
    pub token_id: Option<BigDecimal>,       // ERC721 token id
    pub log_index: Option<i32>,             // for token transfers
    pub trace_address: Option<String>,      // for ether transfers from InternalTx
}

/// Transfer row with total count from `COUNT(*) OVER()` window function.
/// Used internally to avoid running the UNION query twice (once for count, once for data).
#[derive(Debug, Clone, sqlx::FromRow)]
struct TransferRowWithCount {
    pub transfer_type: String,
    pub ethereum_tx_id: Vec<u8>,
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    pub from_addr: Vec<u8>,
    pub to_addr: Option<Vec<u8>>,
    pub token_address: Option<Vec<u8>>,
    pub value: Option<BigDecimal>,
    pub token_id: Option<BigDecimal>,
    pub log_index: Option<i32>,
    pub trace_address: Option<String>,
    pub total_count: i64,
}

impl TransferRowWithCount {
    fn into_row(self) -> TransferRow {
        TransferRow {
            transfer_type: self.transfer_type,
            ethereum_tx_id: self.ethereum_tx_id,
            timestamp: self.timestamp,
            block_number: self.block_number,
            from_addr: self.from_addr,
            to_addr: self.to_addr,
            token_address: self.token_address,
            value: self.value,
            token_id: self.token_id,
            log_index: self.log_index,
            trace_address: self.trace_address,
        }
    }
}

/// Filter parameters for transfer queries, matching Django's TransferListFilter.
#[derive(Debug, Default)]
pub struct TransferQueryFilter {
    pub from_addr: Option<Vec<u8>>,
    pub to_addr: Option<Vec<u8>>,
    pub token_address: Option<Vec<u8>>,
    pub transaction_hash: Option<Vec<u8>>,
    pub block_number: Option<i64>,
    pub block_number_gt: Option<i64>,
    pub block_number_lt: Option<i64>,
    pub execution_date_gte: Option<DateTime<Utc>>,
    pub execution_date_lte: Option<DateTime<Utc>>,
    pub execution_date_gt: Option<DateTime<Utc>>,
    pub execution_date_lt: Option<DateTime<Utc>>,
    pub value: Option<BigDecimal>,
    pub value_gt: Option<BigDecimal>,
    pub value_lt: Option<BigDecimal>,
    pub erc20: Option<bool>,
    pub erc721: Option<bool>,
    pub ether: Option<bool>,
}

impl TransferQueryFilter {
    /// Returns true if no filters are set (all fields are None).
    pub fn is_empty(&self) -> bool {
        self.from_addr.is_none()
            && self.to_addr.is_none()
            && self.token_address.is_none()
            && self.transaction_hash.is_none()
            && self.block_number.is_none()
            && self.block_number_gt.is_none()
            && self.block_number_lt.is_none()
            && self.execution_date_gte.is_none()
            && self.execution_date_lte.is_none()
            && self.execution_date_gt.is_none()
            && self.execution_date_lt.is_none()
            && self.value.is_none()
            && self.value_gt.is_none()
            && self.value_lt.is_none()
            && self.erc20.is_none()
            && self.erc721.is_none()
            && self.ether.is_none()
    }

    /// Determine which transfer types to include based on the type filters.
    ///
    /// Logic:
    /// - If any type is set to `true`, only include those types.
    /// - If a type is set to `false`, exclude it.
    /// - If no type filters are set, include all.
    pub fn included_types(&self) -> (bool, bool, bool) {
        let any_true = self.erc20 == Some(true)
            || self.erc721 == Some(true)
            || self.ether == Some(true);

        if any_true {
            // Only include types explicitly set to true
            (
                self.erc20 == Some(true),
                self.erc721 == Some(true),
                self.ether == Some(true),
            )
        } else {
            // Include all except those explicitly set to false
            (
                self.erc20 != Some(false),
                self.erc721 != Some(false),
                self.ether != Some(false),
            )
        }
    }
}

/// Repository for unified transfer queries across ERC20, ERC721, and Ether transfers.
pub struct TransferRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

/// Build the base UNION ALL query with a per-type LIMIT.
///
/// Django applies `[:TX_SERVICE_ALL_TXS_ENDPOINT_LIMIT_TRANSFERS]` to each
/// queryset member before the UNION, capping each type independently.
///
/// When `types` is provided, only the specified transfer types are included
/// in the UNION (used for type-only filter requests like `?erc20=true`).
fn build_transfers_union_sql(per_type_limit: i64, types: Option<(bool, bool, bool)>) -> String {
    let (inc_erc20, inc_erc721, inc_ether) = types.unwrap_or((true, true, true));

    let mut members = Vec::new();

    if inc_erc20 {
        members.push(format!(
            r#"(SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE _from = $1 OR "to" = $1
    ORDER BY timestamp DESC, log_index DESC LIMIT {per_type_limit})"#
        ));
    }

    if inc_erc721 {
        members.push(format!(
            r#"(SELECT 'ERC721_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr, address AS token_address,
           NULL::numeric AS value, token_id::numeric AS token_id, log_index,
           NULL::text AS trace_address
    FROM history_erc721transfer
    WHERE _from = $1 OR "to" = $1
    ORDER BY timestamp DESC, log_index DESC LIMIT {per_type_limit})"#
        ));
    }

    if inc_ether {
        members.push(format!(
            r#"(SELECT 'ETHER_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr, NULL::bytea AS token_address,
           value::numeric AS value, NULL::numeric AS token_id, NULL::int4 AS log_index,
           trace_address
    FROM history_internaltx
    WHERE ("to" = $1 OR _from = $1) AND value > 0 AND tx_type = 0 AND call_type = 0
    ORDER BY timestamp DESC, trace_address DESC LIMIT {per_type_limit})"#
        ));
    }

    if members.is_empty() {
        // No types selected — return empty result set with correct columns
        return "SELECT NULL::text AS transfer_type, NULL::bytea AS ethereum_tx_id, \
                NULL::timestamptz AS timestamp, NULL::int8 AS block_number, \
                NULL::bytea AS from_addr, NULL::bytea AS to_addr, \
                NULL::bytea AS token_address, NULL::numeric AS value, \
                NULL::numeric AS token_id, NULL::int4 AS log_index, \
                NULL::text AS trace_address WHERE false".to_string();
    }

    format!(
        r#"SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    {}
) transfers
ORDER BY timestamp DESC, log_index DESC NULLS LAST, trace_address DESC NULLS LAST, ethereum_tx_id DESC
"#,
        members.join("\n    UNION ALL\n    ")
    )
}

fn build_incoming_transfers_union_sql(per_type_limit: i64, types: Option<(bool, bool, bool)>) -> String {
    let (inc_erc20, inc_erc721, inc_ether) = types.unwrap_or((true, true, true));

    let mut members = Vec::new();

    if inc_erc20 {
        members.push(format!(
            r#"(SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE "to" = $1
    ORDER BY timestamp DESC, log_index DESC LIMIT {per_type_limit})"#
        ));
    }

    if inc_erc721 {
        members.push(format!(
            r#"(SELECT 'ERC721_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr, address AS token_address,
           NULL::numeric AS value, token_id::numeric AS token_id, log_index,
           NULL::text AS trace_address
    FROM history_erc721transfer
    WHERE "to" = $1
    ORDER BY timestamp DESC, log_index DESC LIMIT {per_type_limit})"#
        ));
    }

    if inc_ether {
        members.push(format!(
            r#"(SELECT 'ETHER_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr, NULL::bytea AS token_address,
           value::numeric AS value, NULL::numeric AS token_id, NULL::int4 AS log_index,
           trace_address
    FROM history_internaltx
    WHERE "to" = $1 AND value > 0 AND tx_type = 0 AND call_type = 0
    ORDER BY timestamp DESC, trace_address DESC LIMIT {per_type_limit})"#
        ));
    }

    if members.is_empty() {
        return "SELECT NULL::text AS transfer_type, NULL::bytea AS ethereum_tx_id, \
                NULL::timestamptz AS timestamp, NULL::int8 AS block_number, \
                NULL::bytea AS from_addr, NULL::bytea AS to_addr, \
                NULL::bytea AS token_address, NULL::numeric AS value, \
                NULL::numeric AS token_id, NULL::int4 AS log_index, \
                NULL::text AS trace_address WHERE false".to_string();
    }

    format!(
        r#"SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    {}
) transfers
ORDER BY timestamp DESC, log_index DESC NULLS LAST, trace_address DESC NULLS LAST, ethereum_tx_id DESC
"#,
        members.join("\n    UNION ALL\n    ")
    )
}

const TRANSFERS_BY_TX_IDS_SQL: &str = r#"
SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE ethereum_tx_id = ANY($1::bytea[])
    UNION ALL
    SELECT 'ERC721_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", address,
           NULL::numeric, token_id::numeric, log_index, NULL::text
    FROM history_erc721transfer
    WHERE ethereum_tx_id = ANY($1::bytea[])
    UNION ALL
    SELECT 'ETHER_TRANSFER'::text,
           ethereum_tx_id, timestamp, block_number,
           _from, "to", NULL::bytea,
           value::numeric, NULL::numeric, NULL::int4, trace_address
    FROM history_internaltx
    WHERE ethereum_tx_id = ANY($1::bytea[]) AND value > 0 AND tx_type = 0 AND call_type = 0
) transfers
ORDER BY timestamp DESC, log_index DESC NULLS LAST, trace_address DESC NULLS LAST, ethereum_tx_id DESC
"#;

/// Build a filtered UNION ALL SQL for transfers.
///
/// Each UNION ALL member uses the NULL-coalescing pattern: `AND ($N::type IS NULL OR column op $N)`.
/// Filter params are bound as $2..$15 (shared across all members), with $1 = safe address.
/// The `incoming_only` flag controls whether the base WHERE uses `"to" = $1` (incoming)
/// or `_from = $1 OR "to" = $1` (all transfers).
fn build_filtered_union_sql(filter: &TransferQueryFilter, incoming_only: bool, per_type_limit: i64) -> String {
    let (include_erc20, include_erc721, include_ether) = filter.included_types();

    let safe_clause_both = if incoming_only {
        r#""to" = $1"#
    } else {
        r#"(_from = $1 OR "to" = $1)"#
    };

    let safe_clause_ether = if incoming_only {
        r#""to" = $1"#
    } else {
        r#"("to" = $1 OR _from = $1)"#
    };

    // Common filter clauses for address/date/block filters
    // $2 = from_addr, $3 = to_addr, $4 = token_address, $5 = transaction_hash
    // $6 = block_number, $7 = block_number_gt, $8 = block_number_lt
    // $9 = exec_date_gte, $10 = exec_date_lte, $11 = exec_date_gt, $12 = exec_date_lt
    // $13 = value, $14 = value_gt, $15 = value_lt
    let common_filters = r#"
      AND ($2::bytea IS NULL OR _from = $2)
      AND ($3::bytea IS NULL OR "to" = $3)
      AND ($5::bytea IS NULL OR ethereum_tx_id = $5)
      AND ($6::int8 IS NULL OR block_number = $6::int4)
      AND ($7::int8 IS NULL OR block_number > $7::int4)
      AND ($8::int8 IS NULL OR block_number < $8::int4)
      AND ($9::timestamptz IS NULL OR timestamp >= $9)
      AND ($10::timestamptz IS NULL OR timestamp <= $10)
      AND ($11::timestamptz IS NULL OR timestamp > $11)
      AND ($12::timestamptz IS NULL OR timestamp < $12)"#;

    // token_address filter for ERC20/ERC721 (column = address)
    let token_addr_filter = "\n      AND ($4::bytea IS NULL OR address = $4)";

    // value filters for ERC20 and ETHER (ERC721 has no value)
    let value_filters = r#"
      AND ($13::numeric IS NULL OR value::numeric = $13)
      AND ($14::numeric IS NULL OR value::numeric > $14)
      AND ($15::numeric IS NULL OR value::numeric < $15)"#;

    // No value filters placeholder (binds but always passes)
    let no_value_filters = r#"
      AND ($13::numeric IS NULL OR TRUE)
      AND ($14::numeric IS NULL OR TRUE)
      AND ($15::numeric IS NULL OR TRUE)"#;

    // No token_address filter for ETHER (bind but always passes)
    let no_token_addr_filter = "\n      AND ($4::bytea IS NULL OR TRUE)";

    let mut members = Vec::new();

    if include_erc20 {
        members.push(format!(
            r#"    (SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc20transfer
    WHERE {safe_clause_both}{common_filters}{token_addr_filter}{value_filters}
    ORDER BY timestamp DESC, log_index DESC LIMIT {per_type_limit})"#
        ));
    }

    if include_erc721 {
        members.push(format!(
            r#"    (SELECT 'ERC721_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           address AS token_address,
           NULL::numeric AS value,
           token_id::numeric AS token_id,
           log_index,
           NULL::text AS trace_address
    FROM history_erc721transfer
    WHERE {safe_clause_both}{common_filters}{token_addr_filter}{no_value_filters}
    ORDER BY timestamp DESC, log_index DESC LIMIT {per_type_limit})"#
        ));
    }

    if include_ether {
        members.push(format!(
            r#"    (SELECT 'ETHER_TRANSFER'::text AS transfer_type,
           ethereum_tx_id, timestamp, block_number,
           _from AS from_addr, "to" AS to_addr,
           NULL::bytea AS token_address,
           value::numeric AS value,
           NULL::numeric AS token_id,
           NULL::int4 AS log_index,
           trace_address
    FROM history_internaltx
    WHERE {safe_clause_ether} AND value > 0 AND tx_type = 0 AND call_type = 0{common_filters}{no_token_addr_filter}{value_filters}
    ORDER BY timestamp DESC, trace_address DESC LIMIT {per_type_limit})"#
        ));
    }

    if members.is_empty() {
        // No types selected — return an empty result set
        return r#"SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
    SELECT 'ERC20_TRANSFER'::text AS transfer_type,
           NULL::bytea AS ethereum_tx_id, NULL::timestamptz AS timestamp, NULL::int4 AS block_number,
           NULL::bytea AS from_addr, NULL::bytea AS to_addr,
           NULL::bytea AS token_address, NULL::numeric AS value, NULL::numeric AS token_id,
           NULL::int4 AS log_index, NULL::text AS trace_address
    WHERE FALSE
) transfers
ORDER BY timestamp DESC"#.to_string();
    }

    let union_body = members.join("\n    UNION ALL\n");
    format!(
        r#"SELECT transfer_type, ethereum_tx_id, timestamp, block_number, from_addr, to_addr,
       token_address, value, token_id, log_index, trace_address
FROM (
{union_body}
) transfers
ORDER BY timestamp DESC, log_index DESC NULLS LAST, trace_address DESC NULLS LAST, ethereum_tx_id DESC"#
    )
}

/// Row returned from a single ERC20 transfer lookup.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Erc20TransferRow {
    pub ethereum_tx_id: Vec<u8>,
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    #[sqlx(rename = "_from")]
    pub from_addr: Vec<u8>,
    pub to: Option<Vec<u8>>,
    pub address: Vec<u8>,       // token address
    pub log_index: i32,
    pub value: BigDecimal,
}

/// Row returned from a single ERC721 transfer lookup.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Erc721TransferRow {
    pub ethereum_tx_id: Vec<u8>,
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    #[sqlx(rename = "_from")]
    pub from_addr: Vec<u8>,
    pub to: Option<Vec<u8>>,
    pub address: Vec<u8>,       // token address
    pub log_index: i32,
    pub token_id: BigDecimal,
}

/// Row returned from a single ether transfer (InternalTx) lookup.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EtherTransferRow {
    pub ethereum_tx_id: Vec<u8>,
    pub timestamp: DateTime<Utc>,
    pub block_number: i32,
    #[sqlx(rename = "_from")]
    pub from_addr: Vec<u8>,
    pub to: Option<Vec<u8>>,
    pub value: BigDecimal,
    pub trace_address: String,
}

impl<'a> TransferRepo<'a> {
    /// Returns paginated transfers (ERC20 + ERC721 + Ether) for a Safe address.
    ///
    /// `per_type_limit` caps each UNION member independently (matching Django's
    /// `TX_SERVICE_ALL_TXS_ENDPOINT_LIMIT_TRANSFERS`).
    ///
    /// When `type_filter` is provided, only the specified transfer types are
    /// included in the UNION (e.g., `?erc20=true` only includes ERC20 members).
    /// This avoids the slow NULL-coalescing filtered SQL path.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
        per_type_limit: i64,
        type_filter: Option<&TransferQueryFilter>,
    ) -> Result<(i64, Vec<TransferRow>), AppError> {
        let types = type_filter.map(|f| f.included_types());
        let union_sql = build_transfers_union_sql(per_type_limit, types);

        // Single query: COUNT(*) OVER() embeds total count in each row,
        // avoiding a separate COUNT query that re-executes the entire UNION.
        let sql = format!(
            "SELECT *, COUNT(*) OVER() AS total_count FROM ({union_sql}) _t LIMIT $2 OFFSET $3"
        );

        let rows_with_count = sqlx::query_as::<_, TransferRowWithCount>(&sql)
            .bind(safe)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        let count = rows_with_count.first().map(|r| r.total_count).unwrap_or(0);
        let rows: Vec<TransferRow> = rows_with_count.into_iter().map(|r| r.into_row()).collect();

        Ok((count, rows))
    }

    /// Returns paginated transfers with filters applied.
    ///
    /// Filters are applied inside each UNION ALL member using the NULL-coalescing
    /// pattern (`$N::type IS NULL OR column op $N`).
    ///
    /// Returns `(total_count, rows)`.
    pub async fn list_for_safe_filtered(
        &self,
        safe: &[u8],
        filter: &TransferQueryFilter,
        limit: i64,
        offset: i64,
        per_type_limit: i64,
    ) -> Result<(i64, Vec<TransferRow>), AppError> {
        let union_sql = build_filtered_union_sql(filter, false, per_type_limit);

        let count_sql = format!("SELECT COUNT(*) FROM ({}) AS counted", union_sql);

        let (count,): (i64,) = sqlx::query_as(&count_sql)
            .bind(safe)
            .bind(&filter.from_addr)
            .bind(&filter.to_addr)
            .bind(&filter.token_address)
            .bind(&filter.transaction_hash)
            .bind(&filter.block_number)
            .bind(&filter.block_number_gt)
            .bind(&filter.block_number_lt)
            .bind(&filter.execution_date_gte)
            .bind(&filter.execution_date_lte)
            .bind(&filter.execution_date_gt)
            .bind(&filter.execution_date_lt)
            .bind(&filter.value)
            .bind(&filter.value_gt)
            .bind(&filter.value_lt)
            .fetch_one(self.pool)
            .await?;

        let paginated_sql = format!("{} LIMIT $16 OFFSET $17", union_sql);

        let rows = sqlx::query_as::<_, TransferRow>(&paginated_sql)
            .bind(safe)
            .bind(&filter.from_addr)
            .bind(&filter.to_addr)
            .bind(&filter.token_address)
            .bind(&filter.transaction_hash)
            .bind(&filter.block_number)
            .bind(&filter.block_number_gt)
            .bind(&filter.block_number_lt)
            .bind(&filter.execution_date_gte)
            .bind(&filter.execution_date_lte)
            .bind(&filter.execution_date_gt)
            .bind(&filter.execution_date_lt)
            .bind(&filter.value)
            .bind(&filter.value_gt)
            .bind(&filter.value_lt)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok((count, rows))
    }

    /// Returns paginated incoming transfers with filters applied.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn incoming_for_safe_filtered(
        &self,
        safe: &[u8],
        filter: &TransferQueryFilter,
        limit: i64,
        offset: i64,
        per_type_limit: i64,
    ) -> Result<(i64, Vec<TransferRow>), AppError> {
        let union_sql = build_filtered_union_sql(filter, true, per_type_limit);

        let count_sql = format!("SELECT COUNT(*) FROM ({}) AS counted", union_sql);

        let (count,): (i64,) = sqlx::query_as(&count_sql)
            .bind(safe)
            .bind(&filter.from_addr)
            .bind(&filter.to_addr)
            .bind(&filter.token_address)
            .bind(&filter.transaction_hash)
            .bind(&filter.block_number)
            .bind(&filter.block_number_gt)
            .bind(&filter.block_number_lt)
            .bind(&filter.execution_date_gte)
            .bind(&filter.execution_date_lte)
            .bind(&filter.execution_date_gt)
            .bind(&filter.execution_date_lt)
            .bind(&filter.value)
            .bind(&filter.value_gt)
            .bind(&filter.value_lt)
            .fetch_one(self.pool)
            .await?;

        let paginated_sql = format!("{} LIMIT $16 OFFSET $17", union_sql);

        let rows = sqlx::query_as::<_, TransferRow>(&paginated_sql)
            .bind(safe)
            .bind(&filter.from_addr)
            .bind(&filter.to_addr)
            .bind(&filter.token_address)
            .bind(&filter.transaction_hash)
            .bind(&filter.block_number)
            .bind(&filter.block_number_gt)
            .bind(&filter.block_number_lt)
            .bind(&filter.execution_date_gte)
            .bind(&filter.execution_date_lte)
            .bind(&filter.execution_date_gt)
            .bind(&filter.execution_date_lt)
            .bind(&filter.value)
            .bind(&filter.value_gt)
            .bind(&filter.value_lt)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok((count, rows))
    }

    /// Returns all transfers matching any of the given transaction IDs.
    pub async fn list_by_tx_ids(&self, tx_ids: &[Vec<u8>]) -> Result<Vec<TransferRow>, AppError> {
        if tx_ids.is_empty() {
            return Ok(vec![]);
        }

        let rows = sqlx::query_as::<_, TransferRow>(TRANSFERS_BY_TX_IDS_SQL)
            .bind(tx_ids)
            .fetch_all(self.pool)
            .await?;

        Ok(rows)
    }

    /// Returns paginated incoming transfers (to = safe) for a Safe address.
    ///
    /// Returns `(total_count, rows)`.
    pub async fn incoming_for_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
        per_type_limit: i64,
        type_filter: Option<&TransferQueryFilter>,
    ) -> Result<(i64, Vec<TransferRow>), AppError> {
        let types = type_filter.map(|f| f.included_types());
        let union_sql = build_incoming_transfers_union_sql(per_type_limit, types);

        let sql = format!(
            "SELECT *, COUNT(*) OVER() AS total_count FROM ({union_sql}) _t LIMIT $2 OFFSET $3"
        );

        let rows_with_count = sqlx::query_as::<_, TransferRowWithCount>(&sql)
            .bind(safe)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        let count = rows_with_count.first().map(|r| r.total_count).unwrap_or(0);
        let rows: Vec<TransferRow> = rows_with_count.into_iter().map(|r| r.into_row()).collect();

        Ok((count, rows))
    }

    /// Finds a single ERC20 transfer by transaction hash and log index.
    pub async fn find_erc20_by_tx_and_log(
        &self,
        tx_hash: &[u8],
        log_index: i32,
    ) -> Result<Option<Erc20TransferRow>, AppError> {
        let row = sqlx::query_as::<_, Erc20TransferRow>(
            r#"
            SELECT ethereum_tx_id, timestamp, block_number, _from, "to", address, log_index, value
            FROM history_erc20transfer
            WHERE ethereum_tx_id = $1 AND log_index = $2
            "#,
        )
        .bind(tx_hash)
        .bind(log_index)
        .fetch_optional(self.pool)
        .await?;
        Ok(row)
    }

    /// Finds a single ERC721 transfer by transaction hash and log index.
    pub async fn find_erc721_by_tx_and_log(
        &self,
        tx_hash: &[u8],
        log_index: i32,
    ) -> Result<Option<Erc721TransferRow>, AppError> {
        let row = sqlx::query_as::<_, Erc721TransferRow>(
            r#"
            SELECT ethereum_tx_id, timestamp, block_number, _from, "to", address, log_index, token_id
            FROM history_erc721transfer
            WHERE ethereum_tx_id = $1 AND log_index = $2
            "#,
        )
        .bind(tx_hash)
        .bind(log_index)
        .fetch_optional(self.pool)
        .await?;
        Ok(row)
    }

    /// Finds a single ether transfer (InternalTx) by transaction hash and trace address.
    /// Only returns rows where value > 0, tx_type = 0, and call_type = 0.
    pub async fn find_ether_by_tx_and_trace(
        &self,
        tx_hash: &[u8],
        trace_address: &str,
    ) -> Result<Option<EtherTransferRow>, AppError> {
        let row = sqlx::query_as::<_, EtherTransferRow>(
            r#"
            SELECT ethereum_tx_id, timestamp, block_number, _from, "to", value, trace_address
            FROM history_internaltx
            WHERE ethereum_tx_id = $1
              AND trace_address = $2
              AND value > 0
              AND tx_type = 0
              AND call_type = 0
            "#,
        )
        .bind(tx_hash)
        .bind(trace_address)
        .fetch_optional(self.pool)
        .await?;
        Ok(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::TransferRepo<'_>>;
    }

    #[test]
    fn test_transfer_row_struct() {
        let row = super::TransferRow {
            transfer_type: "ERC20_TRANSFER".to_string(),
            ethereum_tx_id: vec![0u8; 32],
            timestamp: chrono::Utc::now(),
            block_number: 100,
            from_addr: vec![1u8; 20],
            to_addr: Some(vec![2u8; 20]),
            token_address: Some(vec![3u8; 20]),
            value: Some(sqlx::types::BigDecimal::from(1000)),
            token_id: None,
            log_index: Some(0),
            trace_address: None,
        };
        assert_eq!(row.transfer_type, "ERC20_TRANSFER");
        assert_eq!(row.ethereum_tx_id.len(), 32);
    }

    #[test]
    fn test_transfer_query_filter_default_is_empty() {
        let filter = TransferQueryFilter::default();
        assert!(filter.is_empty());
    }

    #[test]
    fn test_transfer_query_filter_not_empty_with_from() {
        let filter = TransferQueryFilter {
            from_addr: Some(vec![1u8; 20]),
            ..Default::default()
        };
        assert!(!filter.is_empty());
    }

    #[test]
    fn test_included_types_defaults_to_all() {
        let filter = TransferQueryFilter::default();
        let (erc20, erc721, ether) = filter.included_types();
        assert!(erc20);
        assert!(erc721);
        assert!(ether);
    }

    #[test]
    fn test_included_types_erc20_true_excludes_others() {
        let filter = TransferQueryFilter {
            erc20: Some(true),
            ..Default::default()
        };
        let (erc20, erc721, ether) = filter.included_types();
        assert!(erc20);
        assert!(!erc721);
        assert!(!ether);
    }

    #[test]
    fn test_included_types_erc20_false_excludes_erc20() {
        let filter = TransferQueryFilter {
            erc20: Some(false),
            ..Default::default()
        };
        let (erc20, erc721, ether) = filter.included_types();
        assert!(!erc20);
        assert!(erc721);
        assert!(ether);
    }

    #[test]
    fn test_included_types_multiple_true() {
        let filter = TransferQueryFilter {
            erc20: Some(true),
            ether: Some(true),
            ..Default::default()
        };
        let (erc20, erc721, ether) = filter.included_types();
        assert!(erc20);
        assert!(!erc721);
        assert!(ether);
    }

    #[test]
    fn test_build_filtered_union_sql_all_types() {
        let filter = TransferQueryFilter::default();
        let sql = build_filtered_union_sql(&filter, false, 1000);
        assert!(sql.contains("ERC20_TRANSFER"), "must include ERC20");
        assert!(sql.contains("ERC721_TRANSFER"), "must include ERC721");
        assert!(sql.contains("ETHER_TRANSFER"), "must include ETHER");
        assert!(sql.contains("UNION ALL"), "must have UNION ALL");
    }

    #[test]
    fn test_build_filtered_union_sql_erc20_only() {
        let filter = TransferQueryFilter {
            erc20: Some(true),
            ..Default::default()
        };
        let sql = build_filtered_union_sql(&filter, false, 1000);
        assert!(sql.contains("ERC20_TRANSFER"), "must include ERC20");
        assert!(!sql.contains("ERC721_TRANSFER"), "must NOT include ERC721");
        assert!(!sql.contains("ETHER_TRANSFER"), "must NOT include ETHER");
        assert!(!sql.contains("UNION ALL"), "no UNION ALL with single type");
    }

    #[test]
    fn test_build_filtered_union_sql_ether_only() {
        let filter = TransferQueryFilter {
            ether: Some(true),
            ..Default::default()
        };
        let sql = build_filtered_union_sql(&filter, false, 1000);
        assert!(!sql.contains("ERC20_TRANSFER"), "must NOT include ERC20");
        assert!(!sql.contains("ERC721_TRANSFER"), "must NOT include ERC721");
        assert!(sql.contains("ETHER_TRANSFER"), "must include ETHER");
    }

    #[test]
    fn test_build_filtered_union_sql_incoming_only() {
        let filter = TransferQueryFilter::default();
        let sql = build_filtered_union_sql(&filter, true, 1000);
        // incoming_only uses "to" = $1 instead of (_from = $1 OR "to" = $1)
        // The ERC20/ERC721 member should use "to" = $1
        assert!(sql.contains(r#""to" = $1"#), "incoming must use to = $1");
    }

    #[test]
    fn test_build_filtered_union_sql_no_types_selected() {
        let filter = TransferQueryFilter {
            erc20: Some(false),
            erc721: Some(false),
            ether: Some(false),
            ..Default::default()
        };
        let sql = build_filtered_union_sql(&filter, false, 1000);
        assert!(sql.contains("WHERE FALSE"), "empty result set when no types");
    }
}
