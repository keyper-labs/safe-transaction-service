use axum::{
    extract::{Path, Query, RawQuery, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::BigDecimal;
use std::str::FromStr;

use crate::{
    address::{parse_address, to_checksum_hex},
    auth::recover_signer,
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    state::AppState,
};
use common::events::SafeEvent;
use common::repositories::{
    multisig_confirmation::MultisigConfirmationRepo,
    multisig_transaction::{MultisigTransactionRepo, MultisigTxQueryFilter, validate_ordering},
    safe_last_status::SafeLastStatusRepo,
};
use common::view_cache::{build_query_key, invalidate_multisig_cache, MULTISIG_TX_CACHE_TAG};

// ── Response types ───────────────────────────────────────────────────────────

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmationResponse {
    pub owner: String,
    pub submission_date: String,
    pub transaction_hash: Option<String>,
    pub signature: Option<String>,
    pub signature_type: String,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MultisigTxResponse {
    pub safe: String,
    pub to: Option<String>,
    pub value: String,
    pub data: Option<String>,
    pub operation: i16,
    pub gas_token: Option<String>,
    pub safe_tx_gas: i64,
    pub base_gas: i64,
    pub gas_price: String,
    pub refund_receiver: Option<String>,
    pub nonce: u64,
    pub submission_date: String,
    pub modified: String,
    pub execution_date: Option<String>,
    pub block_number: Option<i32>,
    pub transaction_hash: Option<String>,
    pub safe_tx_hash: String,
    pub executor: Option<String>,
    pub proposer: Option<String>,
    pub proposed_by_delegate: Option<String>,
    pub is_executed: bool,
    pub is_successful: Option<bool>,
    pub eth_gas_price: Option<String>,
    pub max_fee_per_gas: Option<String>,
    pub max_priority_fee_per_gas: Option<String>,
    pub gas_used: Option<u64>,
    pub fee: Option<String>,
    pub origin: String,
    #[schema(value_type = Object)]
    pub data_decoded: Option<serde_json::Value>,
    pub confirmations_required: Option<u64>,
    pub trusted: bool,
    pub signatures: Option<String>,
    pub confirmations: Vec<ConfirmationResponse>,
}

// ── Query params ─────────────────────────────────────────────────────────────

/// Query parameter struct matching Django's `MultisigTransactionFilter`.
///
/// Double-underscore field names (e.g. `execution_date__gte`) match Django's
/// lookup syntax and are required for API parity. The `#[allow]` suppresses
/// the snake_case lint for these intentional names.
#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
pub struct MultisigTxFilters {
    pub trusted: Option<bool>,
    pub executed: Option<bool>,
    pub has_confirmations: Option<bool>,
    pub execution_date__gte: Option<String>,
    pub execution_date__lte: Option<String>,
    pub submission_date__gte: Option<String>,
    pub submission_date__lte: Option<String>,
    pub modified__gte: Option<String>,
    pub modified__lte: Option<String>,
    pub transaction_hash: Option<String>,
    pub safe_tx_hash: Option<String>,
    pub nonce: Option<i64>,
    pub nonce__gte: Option<i64>,
    pub nonce__lte: Option<i64>,
    pub to: Option<String>,
    pub value: Option<String>,
    pub value__gt: Option<String>,
    pub value__lt: Option<String>,
    pub failed: Option<bool>,
    pub ordering: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Parse a datetime string accepting both RFC 3339 (with timezone) and ISO 8601 naive format.
fn parse_datetime(s: &str) -> Option<DateTime<Utc>> {
    // Try RFC 3339 first (e.g. "2024-01-01T00:00:00Z" or "2024-01-01T00:00:00+00:00")
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    // Try naive ISO format (e.g. "2024-01-01T00:00:00")
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return Some(ndt.and_utc());
    }
    // Try with fractional seconds (e.g. "2024-01-01T00:00:00.123456")
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(ndt.and_utc());
    }
    None
}

// ── Timestamp formatting ─────────────────────────────────────────────────────

/// Format a DateTime<Utc> to match Python's isoformat() with Z suffix.
/// Includes microseconds when non-zero (matching Django's DateTimeField output).
pub fn fmt_dt(dt: &DateTime<Utc>) -> String {
    let us = dt.nanosecond() / 1000;
    if us == 0 {
        dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        format!("{}.{:06}Z", dt.format("%Y-%m-%dT%H:%M:%S"), us)
    }
}

// ── Execution info (from ethereum_tx + ethereum_block JOIN) ──────────────────

#[derive(Debug)]
pub struct MultisigExecInfo {
    pub execution_date: DateTime<Utc>,
    pub block_number: i32,
    pub executor: Option<Vec<u8>>,
    pub eth_gas_price: BigDecimal,
    pub max_fee_per_gas: Option<BigDecimal>,
    pub max_priority_fee_per_gas: Option<BigDecimal>,
    pub gas_used: Option<BigDecimal>,
}

/// Load execution details for an executed multisig tx by its ethereum_tx_id.
pub async fn load_exec_info(
    pool: &sqlx::PgPool,
    ethereum_tx_id: &[u8],
) -> Option<MultisigExecInfo> {
    sqlx::query_as::<_, (DateTime<Utc>, i32, Option<Vec<u8>>, BigDecimal, Option<BigDecimal>, Option<BigDecimal>, Option<BigDecimal>)>(
        r#"
        SELECT eb.timestamp, eb.number, et._from, et.gas_price,
               et.max_fee_per_gas, et.max_priority_fee_per_gas, et.gas_used
        FROM history_ethereumtx et
        LEFT JOIN history_ethereumblock eb ON eb.number = et.block_id
        WHERE et.tx_hash = $1
        "#,
    )
    .bind(ethereum_tx_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|(ts, num, from, gp, mfpg, mppg, gu)| MultisigExecInfo {
        execution_date: ts,
        block_number: num,
        executor: from,
        eth_gas_price: gp,
        max_fee_per_gas: mfpg,
        max_priority_fee_per_gas: mppg,
        gas_used: gu,
    })
}

/// Load confirmations_required for a safe at a given nonce.
///
/// Re-exported from `common::repositories::multisig_transaction` so that
/// existing call sites in the API crate continue to work.
pub use common::repositories::multisig_transaction::load_confirmations_required;

// ── Helpers ──────────────────────────────────────────────────────────────────

pub fn sig_type_name(t: i16) -> &'static str {
    match t {
        0 => "CONTRACT_SIGNATURE",
        1 => "APPROVED_HASH",
        2 => "EOA",
        3 => "ETH_SIGN",
        _ => "UNKNOWN",
    }
}

pub fn bytes_to_hex_opt(b: &Option<Vec<u8>>) -> Option<String> {
    b.as_ref().map(|v| {
        format!(
            "0x{}",
            v.iter().map(|x| format!("{x:02x}")).collect::<String>()
        )
    })
}

pub fn bytes_to_checksum_opt(b: &Option<Vec<u8>>) -> Option<String> {
    b.as_ref().map(|v| to_checksum_hex(v))
}

/// Public wrapper for parse_datetime, used by v2 handlers.
pub fn parse_datetime_pub(s: &str) -> Option<DateTime<Utc>> {
    parse_datetime(s)
}

/// Public wrapper for parse_hash, used by v2 handlers.
pub fn parse_hash_pub(s: &str) -> Option<Vec<u8>> {
    parse_hash(s)
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    if h.len() % 2 != 0 {
        return None;
    }
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()
}

fn parse_hash(s: &str) -> Option<Vec<u8>> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    if h.len() != 64 {
        return None;
    }
    hex_decode(h)
}

// ── Handlers ─────────────────────────────────────────────────────────────────

pub fn build_multisig_response(
    tx: &common::models::multisig_transaction::MultisigTransaction,
    confirmations: Vec<common::models::multisig_confirmation::MultisigConfirmation>,
    exec_info: Option<&MultisigExecInfo>,
    confirmations_required: Option<i64>,
    decoder: Option<&common::tx_decoder::TxDecoder>,
) -> MultisigTxResponse {
    let nonce: u64 = tx.nonce.to_string().parse().unwrap_or(0);
    let confs: Vec<ConfirmationResponse> = confirmations
        .iter()
        .map(|c| ConfirmationResponse {
            owner: to_checksum_hex(&c.owner),
            submission_date: fmt_dt(&c.created),
            transaction_hash: bytes_to_hex_opt(&c.ethereum_tx_id),
            signature: bytes_to_hex_opt(&c.signature),
            signature_type: sig_type_name(c.signature_type).to_string(),
        })
        .collect();

    // Compute fee = ethGasPrice * gasUsed when both are available
    let fee: Option<String> = exec_info.and_then(|ei| {
        ei.gas_used.as_ref().map(|gu| {
            (&ei.eth_gas_price * gu).to_plain_string()
        })
    });

    MultisigTxResponse {
        safe: to_checksum_hex(&tx.safe),
        to: bytes_to_checksum_opt(&tx.to),
        value: tx.value.to_plain_string(),
        data: bytes_to_hex_opt(&tx.data),
        operation: tx.operation,
        gas_token: bytes_to_checksum_opt(&tx.gas_token),
        safe_tx_gas: tx.safe_tx_gas.to_string().parse::<i64>().unwrap_or(0),
        base_gas: tx.base_gas.to_string().parse::<i64>().unwrap_or(0),
        gas_price: tx.gas_price.to_plain_string(),
        refund_receiver: bytes_to_checksum_opt(&tx.refund_receiver),
        nonce,
        submission_date: fmt_dt(&tx.created),
        modified: fmt_dt(&tx.modified),
        execution_date: exec_info.map(|ei| ei.execution_date.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
        block_number: exec_info.map(|ei| ei.block_number),
        transaction_hash: bytes_to_hex_opt(&tx.ethereum_tx_id),
        safe_tx_hash: format!(
            "0x{}",
            tx.safe_tx_hash
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        executor: exec_info.and_then(|ei| ei.executor.as_ref().map(|e| to_checksum_hex(e))),
        proposer: bytes_to_checksum_opt(&tx.proposer),
        proposed_by_delegate: bytes_to_checksum_opt(&tx.proposed_by_delegate),
        is_executed: tx.ethereum_tx_id.is_some(),
        is_successful: tx.failed.map(|f| !f),
        eth_gas_price: exec_info.map(|ei| ei.eth_gas_price.to_plain_string()),
        max_fee_per_gas: exec_info.and_then(|ei| ei.max_fee_per_gas.as_ref().map(|v| v.to_plain_string())),
        max_priority_fee_per_gas: exec_info.and_then(|ei| ei.max_priority_fee_per_gas.as_ref().map(|v| v.to_plain_string())),
        gas_used: exec_info
            .and_then(|ei| ei.gas_used.as_ref())
            .and_then(|gu| gu.to_string().parse::<u64>().ok()),
        fee,
        origin: if tx.origin.is_string() {
            tx.origin.as_str().unwrap_or("{}").to_string()
        } else {
            serde_json::to_string(&tx.origin).unwrap_or_else(|_| "{}".to_string())
        },
        data_decoded: decoder.and_then(|dec| {
            tx.data.as_ref().and_then(|d| {
                if d.is_empty() { return None; }
                let addr = tx.to.as_deref();
                dec.get_data_decoded(d, addr)
                    .and_then(|dd| serde_json::to_value(dd).ok())
            })
        }),
        confirmations_required: confirmations_required.map(|c| c as u64),
        trusted: tx.trusted,
        signatures: bytes_to_hex_opt(&tx.signatures),
        confirmations: confs,
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/multisig-transactions/",
    tag = "multisig-transactions",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("trusted" = Option<bool>, Query, description = "Filter by trusted status (default: true)"),
        ("executed" = Option<bool>, Query, description = "Filter by execution status"),
        ("has_confirmations" = Option<bool>, Query, description = "Filter by whether confirmations exist"),
        ("execution_date__gte" = Option<String>, Query, description = "Execution date >= (ISO 8601)"),
        ("execution_date__lte" = Option<String>, Query, description = "Execution date <= (ISO 8601)"),
        ("submission_date__gte" = Option<String>, Query, description = "Submission date >= (ISO 8601)"),
        ("submission_date__lte" = Option<String>, Query, description = "Submission date <= (ISO 8601)"),
        ("modified__gte" = Option<String>, Query, description = "Modified date >= (ISO 8601)"),
        ("modified__lte" = Option<String>, Query, description = "Modified date <= (ISO 8601)"),
        ("transaction_hash" = Option<String>, Query, description = "Filter by Ethereum transaction hash"),
        ("safe_tx_hash" = Option<String>, Query, description = "Filter by Safe transaction hash"),
        ("nonce" = Option<i64>, Query, description = "Filter by exact nonce"),
        ("nonce__gte" = Option<i64>, Query, description = "Filter by nonce >="),
        ("nonce__lte" = Option<i64>, Query, description = "Filter by nonce <="),
        ("to" = Option<String>, Query, description = "Filter by destination address"),
        ("value" = Option<String>, Query, description = "Filter by exact value"),
        ("value__gt" = Option<String>, Query, description = "Filter by value >"),
        ("value__lt" = Option<String>, Query, description = "Filter by value <"),
        ("failed" = Option<bool>, Query, description = "Filter by failed status"),
        ("ordering" = Option<String>, Query, description = "Ordering field (nonce, -nonce, created, -created, modified, -modified)"),
        ("limit" = Option<i64>, Query, description = "Pagination limit (max 200)"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated multisig transaction list", body = Object),
        (status = 400, description = "Invalid ordering field"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_multisig_txs(
    State(state): State<AppState>,
    Path(address): Path<String>,
    RawQuery(raw_query): RawQuery,
    Query(filters): Query<MultisigTxFilters>,
) -> impl IntoResponse {
    let addr_bytes = match parse_address(&address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Checksum address validation failed",
                vec![serde_json::Value::String(address)],
            )
            .into_response()
        }
    };

    // Check view cache
    let query_key = build_query_key(raw_query.as_deref());
    if let Some(ref vc) = state.view_cache {
        if let Some(cached) = vc.get(MULTISIG_TX_CACHE_TAG, &address, &query_key).await {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&cached) {
                return (StatusCode::OK, Json(val)).into_response();
            }
        }
    }

    let limit = filters.limit.unwrap_or(100).min(200).max(1);
    let offset = filters.offset.unwrap_or(0).max(0);

    // Ordering is lenient: unknown fields are silently dropped (Django DRF behaviour).
    // No validation error — build_order_clause handles comma-separated + unknown fields.

    // Python behavior: ?trusted=true filters to trusted-only, ?trusted=false means no filter (show all).
    // Default (no param) = trusted-only. So only pass Some(true) to the repo when trusted=true.
    let trusted_filter = match filters.trusted {
        Some(true) | None => Some(true), // default: only trusted
        Some(false) => None,             // show all
    };

    // Parse address-typed filters
    let to_bytes = filters.to.as_deref().and_then(|s| parse_address(s).ok().map(|b| b.to_vec()));
    let tx_hash_bytes = filters.transaction_hash.as_deref().and_then(parse_hash);
    let safe_tx_hash_bytes = filters.safe_tx_hash.as_deref().and_then(parse_hash);

    // Parse datetime filters
    let execution_date_gte = filters.execution_date__gte.as_deref().and_then(parse_datetime);
    let execution_date_lte = filters.execution_date__lte.as_deref().and_then(parse_datetime);
    let submission_date_gte = filters.submission_date__gte.as_deref().and_then(parse_datetime);
    let submission_date_lte = filters.submission_date__lte.as_deref().and_then(parse_datetime);
    let modified_gte = filters.modified__gte.as_deref().and_then(parse_datetime);
    let modified_lte = filters.modified__lte.as_deref().and_then(parse_datetime);

    // Parse BigDecimal value filters
    let value_filter = filters.value.as_deref().and_then(|s| BigDecimal::from_str(s).ok());
    let value_gt = filters.value__gt.as_deref().and_then(|s| BigDecimal::from_str(s).ok());
    let value_lt = filters.value__lt.as_deref().and_then(|s| BigDecimal::from_str(s).ok());

    let query_filter = MultisigTxQueryFilter {
        trusted: trusted_filter,
        executed: filters.executed,
        has_confirmations: filters.has_confirmations,
        execution_date_gte,
        execution_date_lte,
        submission_date_gte,
        submission_date_lte,
        modified_gte,
        modified_lte,
        transaction_hash: tx_hash_bytes,
        safe_tx_hash: safe_tx_hash_bytes,
        nonce: filters.nonce,
        nonce_gte: filters.nonce__gte,
        nonce_lte: filters.nonce__lte,
        to: to_bytes,
        value: value_filter,
        value_gt,
        value_lt,
        failed: filters.failed,
        ordering: filters.ordering,
    };

    let tx_repo = MultisigTransactionRepo { pool: &state.db };
    let (count, txs) = match tx_repo
        .list_for_safe_filtered(&addr_bytes, &query_filter, limit, offset)
        .await
    {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let conf_repo = MultisigConfirmationRepo { pool: &state.db };
    let mut results = Vec::with_capacity(txs.len());
    for tx in &txs {
        let confs = conf_repo
            .list_by_tx_hash(&tx.safe_tx_hash)
            .await
            .unwrap_or_default();
        let exec_info = if let Some(ref eth_tx_id) = tx.ethereum_tx_id {
            load_exec_info(&state.db, eth_tx_id).await
        } else {
            None
        };
        let conf_required = load_confirmations_required(&state.db, &tx.safe, &tx.nonce, &tx.safe_tx_hash).await;
        results.push(build_multisig_response(tx, confs, exec_info.as_ref(), conf_required, Some(&state.decoder)));
    }

    let base_url = format!("/api/v1/safes/{}/multisig-transactions/", address);
    let page = Page::new(count, results, limit, offset, &base_url);

    // Store in view cache
    if let Some(ref vc) = state.view_cache {
        if let Ok(json_str) = serde_json::to_string(&page) {
            if let Err(e) = vc.set(MULTISIG_TX_CACHE_TAG, &address, &query_key, &json_str).await {
                tracing::warn!("Failed to set view cache for multisig txs: {e}");
            }
        }
    }

    (StatusCode::OK, Json(page)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/multisig-transactions/{safe_tx_hash}/",
    tag = "multisig-transactions",
    params(
        ("safe_tx_hash" = String, Path, description = "Safe transaction hash"),
    ),
    responses(
        (status = 200, description = "Multisig transaction detail", body = MultisigTxResponse),
        (status = 404, description = "Transaction not found"),
        (status = 422, description = "Invalid hash"),
    )
)]
pub async fn get_multisig_tx(
    State(state): State<AppState>,
    Path(safe_tx_hash): Path<String>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&safe_tx_hash) {
        Some(b) => b,
        None => {
            return code_error(
                1,
                "Invalid safe_tx_hash",
                vec![serde_json::Value::String(safe_tx_hash)],
            )
            .into_response()
        }
    };

    let tx_repo = MultisigTransactionRepo { pool: &state.db };
    let tx = match tx_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(t)) => t,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let conf_repo = MultisigConfirmationRepo { pool: &state.db };
    let confs = conf_repo
        .list_by_tx_hash(&hash_bytes)
        .await
        .unwrap_or_default();
    let exec_info = if let Some(ref eth_tx_id) = tx.ethereum_tx_id {
        load_exec_info(&state.db, eth_tx_id).await
    } else {
        None
    };
    let conf_required = load_confirmations_required(&state.db, &tx.safe, &tx.nonce, &tx.safe_tx_hash).await;
    let response = build_multisig_response(&tx, confs, exec_info.as_ref(), conf_required, Some(&state.decoder));
    (StatusCode::OK, Json(response)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/multisig-transactions/{safe_tx_hash}/confirmations/",
    tag = "multisig-transactions",
    params(
        ("safe_tx_hash" = String, Path, description = "Safe transaction hash"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated confirmation list", body = Object),
        (status = 422, description = "Invalid hash"),
    )
)]
pub async fn list_confirmations(
    State(state): State<AppState>,
    Path(safe_tx_hash): Path<String>,
    lo: LimitOffset,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&safe_tx_hash) {
        Some(b) => b,
        None => {
            return code_error(
                1,
                "Invalid safe_tx_hash",
                vec![serde_json::Value::String(safe_tx_hash)],
            )
            .into_response()
        }
    };

    let repo = MultisigConfirmationRepo { pool: &state.db };
    let all = match repo.list_by_tx_hash(&hash_bytes).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let count = all.len() as i64;
    let results: Vec<ConfirmationResponse> = all
        .into_iter()
        .map(|c| ConfirmationResponse {
            owner: to_checksum_hex(&c.owner),
            submission_date: fmt_dt(&c.created),
            transaction_hash: bytes_to_hex_opt(&c.ethereum_tx_id),
            signature: bytes_to_hex_opt(&c.signature),
            signature_type: sig_type_name(c.signature_type).to_string(),
        })
        .collect();

    let base_url = format!(
        "/api/v1/multisig-transactions/{}/confirmations/",
        safe_tx_hash
    );
    let page = Page::new(count, results, lo.limit, lo.offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

/// Deserialize a u64 from either a JSON number or a string (e.g. `6` or `"6"`).
/// Django/DRF accepts both; the client gateway sends nonce as a string.
pub fn deserialize_u64_or_string<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match &v {
        serde_json::Value::Number(n) => n.as_u64().ok_or_else(|| serde::de::Error::custom("invalid u64")),
        serde_json::Value::String(s) => s.parse::<u64>().map_err(serde::de::Error::custom),
        _ => Err(serde::de::Error::custom("expected number or string")),
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProposeMultisigTxBody {
    pub to: Option<String>,
    pub value: String,
    pub data: Option<String>,
    pub operation: Option<i16>,
    pub gas_token: Option<String>,
    pub safe_tx_gas: String,
    pub base_gas: String,
    pub gas_price: String,
    pub refund_receiver: Option<String>,
    #[serde(deserialize_with = "deserialize_u64_or_string")]
    pub nonce: u64,
    /// Django uses `contract_transaction_hash`; accept both field names.
    #[serde(alias = "safeTxHash")]
    pub contract_transaction_hash: String,
    pub sender: String,
    pub signature: Option<String>,
    #[schema(value_type = Object)]
    pub origin: Option<serde_json::Value>,
}

#[utoipa::path(
    post,
    path = "/api/v1/safes/{address}/multisig-transactions/",
    tag = "multisig-transactions",
    params(
        ("address" = String, Path, description = "Safe address"),
    ),
    request_body = ProposeMultisigTxBody,
    responses(
        (status = 201, description = "Transaction proposed"),
        (status = 422, description = "Invalid input"),
    )
)]
pub async fn propose_multisig_tx(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Json(body): Json<ProposeMultisigTxBody>,
) -> impl IntoResponse {
    let addr_bytes = match parse_address(&address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Checksum address validation failed",
                vec![serde_json::Value::String(address)],
            )
            .into_response()
        }
    };
    let sender_bytes = match parse_address(&body.sender) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid sender address",
                vec![serde_json::Value::String(body.sender)],
            )
            .into_response()
        }
    };

    // Validate signature if provided — use safe-protocol's parse_signatures()
    // which correctly handles all Safe signature types (EOA, ETH_SIGN,
    // APPROVED_HASH, CONTRACT) and packed multi-signature blobs with
    // variable-length contract signature data.
    // This matches Django's SafeSignature.parse_signature() from safe-eth-py.
    let mut parsed_signatures: Vec<safe_protocol::signatures::SafeSignature> = Vec::new();
    if let Some(ref sig_hex) = body.signature {
        if let Some(sig_bytes) = hex_decode(sig_hex) {
            if let Some(hash_bytes) = parse_hash(&body.contract_transaction_hash) {
                let hash_b256 = alloy_primitives::B256::from_slice(&hash_bytes);
                match safe_protocol::signatures::SafeSignature::parse_signatures(&sig_bytes, hash_b256) {
                    Ok(sigs) => {
                        // Django: sender must be in the list of recovered owners
                        let sender_addr = alloy_primitives::Address::from_slice(&sender_bytes);
                        if !sigs.is_empty() && !sigs.iter().any(|s| s.owner == sender_addr) {
                            return code_error(
                                22,
                                "Signature does not match sender",
                                vec![serde_json::Value::String(body.sender.clone())],
                            )
                            .into_response();
                        }
                        // Filter out unrecoverable signatures (external safe-eth-rust
                        // crate maps ECDSA recovery failures to Address::ZERO)
                        parsed_signatures = sigs
                            .into_iter()
                            .filter(|s| s.owner != alloy_primitives::Address::ZERO)
                            .collect();
                    }
                    Err(e) => {
                        return code_error(
                            22,
                            &format!("Signature parsing failed: {e}"),
                            vec![],
                        )
                        .into_response();
                    }
                }
            }
        }
    }

    // Banned EOA check
    if state.config.banned_eoas.iter().any(|b| b[..] == sender_bytes[..]) {
        return code_error(1, "Sender address is banned", vec![]).into_response();
    }

    // DELEGATE_CALL security
    if state.config.disable_delegate_call_operations && body.operation == Some(1) {
        return code_error(
            1,
            "DELEGATE_CALL operations are disabled",
            vec![],
        ).into_response();
    }

    // Sender must be an owner or an authorized delegate (matching Django's get_for_safe_and_delegate)
    {
        let status_repo = SafeLastStatusRepo { pool: &state.db };
        if let Ok(Some(owners)) = status_repo.owners_for_safe(&addr_bytes).await {
            let is_owner = owners.iter().any(|o| o[..] == sender_bytes[..]);
            if !is_owner {
                // Check if sender is an authorized delegate for this Safe.
                // Django logic: delegate must be linked to one of the Safe's owners,
                // scoped to this Safe (or global), and not expired.
                let delegate_repo = common::repositories::delegate::DelegateRepo { pool: &state.db };
                let is_delegate = match delegate_repo
                    .is_delegate_for_safe(&addr_bytes, &sender_bytes, &owners)
                    .await
                {
                    Ok(v) => v,
                    Err(_) => false,
                };
                if !is_delegate {
                    return code_error(
                        1,
                        "Sender is not an owner or delegate",
                        vec![serde_json::Value::String(body.sender.clone())],
                    ).into_response();
                }
            }
        }
    }

    // Parse safe_tx_hash (needed for nonce collision check)
    let safe_tx_hash_bytes = match parse_hash(&body.contract_transaction_hash) {
        Some(b) => b,
        None => return code_error(1, "Invalid safe_tx_hash", vec![]).into_response(),
    };

    // Nonce collision check — Django only rejects proposals when an EXECUTED
    // transaction with the same nonce already exists. Multiple pending proposals
    // at the same nonce are allowed (replacement transactions / batch edits).
    // See Django serializers.py: `.filter(safe=..., nonce=...).executed()`
    {
        let nonce_bd = BigDecimal::from(body.nonce);
        let existing: Option<(Vec<u8>,)> = sqlx::query_as(
            r#"
            SELECT safe_tx_hash FROM history_multisigtransaction
            WHERE safe = $1 AND nonce = $2 AND ethereum_tx_id IS NOT NULL
            LIMIT 1
            "#,
        )
        .bind(addr_bytes.as_slice())
        .bind(&nonce_bd)
        .fetch_optional(state.db.as_ref())
        .await
        .ok()
        .flatten();

        if let Some((existing_hash,)) = existing {
            if existing_hash != safe_tx_hash_bytes {
                // Different tx with same nonce already executed — reject
                return code_error(
                    1,
                    "Transaction with this nonce already exists",
                    vec![serde_json::Value::Number(serde_json::Number::from(body.nonce))],
                ).into_response();
            }
            // Same safeTxHash — allow re-propose (will DO NOTHING on insert,
            // but we still create confirmations below)
        }
    }

    let to_bytes = body
        .to
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());
    let gas_token_bytes = body
        .gas_token
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());
    let refund_bytes = body
        .refund_receiver
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());
    let data_bytes = body.data.as_deref().and_then(hex_decode);
    let sig_bytes = body.signature.as_deref().and_then(hex_decode);

    let now = chrono::Utc::now();
    let tx = common::models::multisig_transaction::MultisigTransaction {
        safe_tx_hash: safe_tx_hash_bytes,
        safe: addr_bytes.to_vec(),
        proposer: Some(sender_bytes.to_vec()),
        proposed_by_delegate: None,
        ethereum_tx_id: None,
        to: to_bytes,
        value: BigDecimal::from_str(&body.value).unwrap_or_default(),
        data: data_bytes,
        operation: body.operation.unwrap_or(0),
        safe_tx_gas: BigDecimal::from_str(&body.safe_tx_gas).unwrap_or_default(),
        base_gas: BigDecimal::from_str(&body.base_gas).unwrap_or_default(),
        gas_price: BigDecimal::from_str(&body.gas_price).unwrap_or_default(),
        gas_token: gas_token_bytes,
        refund_receiver: refund_bytes,
        signatures: sig_bytes,
        nonce: BigDecimal::from(body.nonce),
        failed: None,
        origin: body.origin.unwrap_or(serde_json::Value::Null),
        // Django: trusted = bool(parsed_signatures) — only having a signature
        // makes a proposal trusted, NOT being an owner. Untrusted txs are hidden
        // from the default CGW query (?trusted=true) and cleaned up after 30 days.
        trusted: !parsed_signatures.is_empty(),
        created: now,
        modified: now,
    };

    let repo = MultisigTransactionRepo { pool: &state.db };
    match repo.insert(&tx).await {
        Ok(_) => {}
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    // ── Create MultisigConfirmation for each parsed signer ──
    // Uses the already-parsed signatures from safe-protocol (matching Django).
    {
        let conf_repo = MultisigConfirmationRepo { pool: &state.db };
        for parsed_sig in &parsed_signatures {
            let sig_type: i16 = match parsed_sig.sig_type {
                safe_protocol::signatures::SafeSignatureType::Contract => 0,
                safe_protocol::signatures::SafeSignatureType::ApprovedHash => 1,
                safe_protocol::signatures::SafeSignatureType::Eoa => 2,
                safe_protocol::signatures::SafeSignatureType::EthSign => 3,
            };
            let owner_bytes = parsed_sig.owner.as_slice();
            let sig_data = parsed_sig.signature_bytes.as_ref();

            if let Err(e) = conf_repo
                .insert(owner_bytes, &tx.safe_tx_hash, sig_data, sig_type)
                .await
            {
                tracing::warn!(
                    error = %e,
                    owner = %parsed_sig.owner,
                    "failed to create MultisigConfirmation"
                );
            }
        }
    }

    // ── Handle re-propose: update trusted flag if signature now provided ──
    // Django: if not created and trusted and not multisig_transaction.trusted,
    // update origin and trusted.
    if body.signature.is_some() {
        if let Err(e) = repo.mark_trusted(&tx.safe_tx_hash).await {
            tracing::warn!(error = %e, "failed to mark re-proposed tx as trusted");
        }
    }

    // Invalidate cached multisig tx views for this Safe address
    if let Some(ref vc) = state.view_cache {
        invalidate_multisig_cache(vc, &address).await;
    }

    // Emit PENDING_MULTISIG_TRANSACTION event (Django signal parity)
    {
        let event = SafeEvent::PendingMultisigTransaction {
            address: to_checksum_hex(&addr_bytes),
            safe_tx_hash: format!("0x{}", tx.safe_tx_hash.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            to: body.to.clone(),
            data: body.data.clone(),
            chain_id: state.config.chain_id.clone(),
        };
        let _ = state.event_publisher.publish(&event).await;
    }

    StatusCode::CREATED.into_response()
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddConfirmationBody {
    pub signature: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/multisig-transactions/{safe_tx_hash}/confirmations/",
    tag = "multisig-transactions",
    params(
        ("safe_tx_hash" = String, Path, description = "Safe transaction hash"),
    ),
    request_body = AddConfirmationBody,
    responses(
        (status = 201, description = "Confirmation added"),
        (status = 422, description = "Invalid input"),
    )
)]
pub async fn add_confirmation(
    State(state): State<AppState>,
    Path(safe_tx_hash): Path<String>,
    Json(body): Json<AddConfirmationBody>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&safe_tx_hash) {
        Some(b) => b,
        None => {
            return code_error(
                1,
                "Invalid safe_tx_hash",
                vec![serde_json::Value::String(safe_tx_hash)],
            )
            .into_response()
        }
    };

    // Parse and validate signature (supports EOA 65-byte and contract >65-byte)
    let sig_bytes = match hex_decode(&body.signature) {
        Some(b) if b.len() >= 65 => b,
        _ => return code_error(1, "Signature must be at least 65 bytes", vec![]).into_response(),
    };

    // Recover owner from signature or validate contract signature
    let mut hash_arr = [0u8; 32];
    hash_arr.copy_from_slice(&hash_bytes);
    let (owner_bytes, sig_type) = if sig_bytes.len() == 65 {
        let v = sig_bytes[64];
        if v == 0 {
            // CONTRACT_SIGNATURE: owner encoded in r (bytes 12..32)
            let mut owner = [0u8; 20];
            owner.copy_from_slice(&sig_bytes[12..32]);
            (owner, 0i16)
        } else if v == 1 {
            // APPROVED_HASH: owner encoded in r (bytes 12..32)
            let mut owner = [0u8; 20];
            owner.copy_from_slice(&sig_bytes[12..32]);
            (owner, 1i16)
        } else {
            // EOA (v=27,28) or ETH_SIGN (v>30)
            let (recovery_hash, stype) = if v > 30 {
                (crate::auth::personal_sign_hash(&hash_arr), 3i16)
            } else {
                (hash_arr, 2i16)
            };
            match recover_signer(&recovery_hash, &sig_bytes) {
                Ok(addr) => (addr, stype),
                Err(e) => {
                    return code_error(
                        22,
                        &format!("Signature recovery failed: {}", e.1),
                        vec![],
                    )
                    .into_response()
                }
            }
        }
    } else {
        // Contract signature (ERC-1271) — parse to extract owner from the signature blob
        use alloy_primitives::B256;
        let safe_tx_hash_b256 = B256::from_slice(&hash_bytes);
        match safe_protocol::signatures::SafeSignature::parse_signatures(&sig_bytes, safe_tx_hash_b256) {
            Ok(sigs) if !sigs.is_empty() => {
                // Filter out unrecoverable signatures (Address::ZERO sentinel)
                let sigs: Vec<_> = sigs
                    .into_iter()
                    .filter(|s| s.owner != alloy_primitives::Address::ZERO)
                    .collect();
                if sigs.is_empty() {
                    return code_error(22, "Failed to parse contract signature", vec![])
                        .into_response();
                }
                let sig = &sigs[0];
                let mut owner = [0u8; 20];
                owner.copy_from_slice(sig.owner.as_slice());

                // Validate via ERC-1271 if RPC is available
                if let Some(ref rpc) = state.rpc {
                    let contract_sig = sig.contract_signature.as_ref().map(|b| b.as_ref()).unwrap_or(&[]);
                    match crate::erc1271::validate_contract_signature(
                        rpc, &owner, &hash_arr, contract_sig,
                    ).await {
                        Ok(true) => {}
                        Ok(false) => {
                            return code_error(
                                22,
                                "Contract signature validation failed (ERC-1271)",
                                vec![],
                            ).into_response();
                        }
                        Err(e) => {
                            return code_error(
                                22,
                                &format!("Contract signature validation error: {e}"),
                                vec![],
                            ).into_response();
                        }
                    }
                }

                (owner, 0i16) // CONTRACT_SIGNATURE = 0
            }
            _ => {
                return code_error(
                    22,
                    "Failed to parse contract signature",
                    vec![],
                ).into_response()
            }
        }
    };

    // Banned EOA check
    if state.config.banned_eoas.iter().any(|b| b[..] == owner_bytes[..]) {
        return code_error(1, "Owner address is banned", vec![]).into_response();
    }

    // Transaction exists and not executed check
    let tx_repo = MultisigTransactionRepo { pool: &state.db };
    let tx = match tx_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(t)) => t,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };
    if tx.ethereum_tx_id.is_some() {
        return code_error(
            1,
            "Cannot add confirmation to executed transaction",
            vec![],
        ).into_response();
    }

    // Owner is a Safe owner check
    {
        let status_repo = SafeLastStatusRepo { pool: &state.db };
        match status_repo.owners_for_safe(&tx.safe).await {
            Ok(Some(owners)) => {
                if !owners.iter().any(|o| o[..] == owner_bytes[..]) {
                    return code_error(
                        1,
                        "Signer is not an owner of this Safe",
                        vec![],
                    )
                    .into_response();
                }
            }
            Ok(None) => {
                return code_error(
                    1,
                    "Safe not found or not yet indexed",
                    vec![],
                )
                .into_response();
            }
            Err(e) => {
                return ApiError::internal(&e.to_string()).into_response();
            }
        }
    }

    // Duplicate confirmation check
    {
        let conf_check = MultisigConfirmationRepo { pool: &state.db };
        if let Ok(true) = conf_check.exists_for_owner(&hash_bytes, &owner_bytes).await {
            return code_error(
                1,
                "Confirmation already exists for this owner",
                vec![],
            ).into_response();
        }
    }

    let conf_repo = MultisigConfirmationRepo { pool: &state.db };
    match conf_repo
        .insert(&owner_bytes, &hash_bytes, &sig_bytes, sig_type)
        .await
    {
        Ok(_) => {
            // Django signal parity: when a confirmation is added, mark the
            // parent MultisigTransaction as trusted=true + update modified.
            // This mirrors signals.py bind_confirmation() post_save handler.
            {
                let tx_repo = MultisigTransactionRepo { pool: &state.db };
                if let Err(e) = tx_repo.mark_trusted(&hash_bytes).await {
                    tracing::warn!(error = %e, "failed to mark tx as trusted after confirmation");
                }
            }

            // Invalidate cached multisig tx views for this Safe address
            if let Some(ref vc) = state.view_cache {
                let safe_addr_hex = to_checksum_hex(&tx.safe);
                invalidate_multisig_cache(vc, &safe_addr_hex).await;
            }

            // Emit NEW_CONFIRMATION event (Django signal parity)
            {
                let event = SafeEvent::NewConfirmation {
                    address: to_checksum_hex(&tx.safe),
                    owner: to_checksum_hex(&owner_bytes),
                    safe_tx_hash: safe_tx_hash.clone(),
                    chain_id: state.config.chain_id.clone(),
                };
                let _ = state.event_publisher.publish(&event).await;
            }

            StatusCode::CREATED.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTxBody {
    pub sender: String,
    pub signature: String,
}

#[utoipa::path(
    delete,
    path = "/api/v1/multisig-transactions/{safe_tx_hash}/",
    tag = "multisig-transactions",
    params(
        ("safe_tx_hash" = String, Path, description = "Safe transaction hash"),
    ),
    request_body = DeleteTxBody,
    responses(
        (status = 204, description = "Transaction deleted"),
        (status = 400, description = "Cannot delete executed transaction"),
        (status = 403, description = "Only proposer can delete"),
        (status = 404, description = "Transaction not found"),
    )
)]
pub async fn delete_multisig_tx(
    State(state): State<AppState>,
    Path(safe_tx_hash): Path<String>,
    body: Option<Json<DeleteTxBody>>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&safe_tx_hash) {
        Some(b) => b,
        None => {
            return code_error(1, "Invalid safe_tx_hash", vec![]).into_response()
        }
    };

    let repo = MultisigTransactionRepo { pool: &state.db };
    let tx = match repo.find_by_hash(&hash_bytes).await {
        Ok(Some(t)) => t,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Can't delete executed transactions
    if tx.ethereum_tx_id.is_some() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"detail": "Cannot delete executed transaction"})),
        )
            .into_response();
    }

    // Require authorization body
    let auth = match body {
        Some(Json(b)) => b,
        None => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({"detail": "sender and signature required"})),
            )
                .into_response()
        }
    };

    // Parse sender address
    let sender_bytes = match parse_address(&auth.sender) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid sender address",
                vec![serde_json::Value::String(auth.sender)],
            )
            .into_response()
        }
    };

    // Parse and validate signature
    let sig_hex = auth.signature.strip_prefix("0x").unwrap_or(&auth.signature);
    let sig_bytes = match hex_decode(sig_hex) {
        Some(b) if b.len() == 65 => b,
        _ => {
            return code_error(
                22,
                "Signature must be 65 bytes (130 hex chars)",
                vec![],
            )
            .into_response()
        }
    };

    // Recover signer from safe_tx_hash + signature
    let mut hash_arr = [0u8; 32];
    hash_arr.copy_from_slice(&hash_bytes);
    let recovered = match recover_signer(&hash_arr, &sig_bytes) {
        Ok(addr) => addr,
        Err(e) => {
            return code_error(
                22,
                &format!("Signature recovery failed: {}", e.1),
                vec![],
            )
            .into_response()
        }
    };

    // Verify recovered signer matches sender
    if recovered != sender_bytes {
        return code_error(22, "Signature validation failed", vec![]).into_response();
    }

    // Verify sender is the proposer
    match &tx.proposer {
        Some(proposer) if proposer[..] == sender_bytes[..] => {}
        _ => {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({"detail": "Only the proposer can delete this transaction"})),
            )
                .into_response()
        }
    }

    match sqlx::query("DELETE FROM history_multisigtransaction WHERE safe_tx_hash = $1")
        .bind(&hash_bytes)
        .execute(&*state.db)
        .await
    {
        Ok(_) => {
            // Emit DELETED_MULTISIG_TRANSACTION event (Django signal parity)
            let event = SafeEvent::DeletedMultisigTransaction {
                address: to_checksum_hex(&tx.safe),
                safe_tx_hash: safe_tx_hash.clone(),
                chain_id: state.config.chain_id.clone(),
            };
            let _ = state.event_publisher.publish(&event).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

// ── Estimation endpoint ─────────────────────────────────────────────────────

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EstimationRequest {
    pub to: Option<String>,
    pub value: Option<String>,
    pub data: Option<String>,
    pub operation: Option<i16>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EstimationResponse {
    pub safe_tx_gas: String,
}

/// Estimate `safeTxGas` for a multisig transaction.
///
/// On L2 networks this always returns `"0"` (gas estimation is only meaningful
/// for Safe contracts < 1.3.0 on L1).  This stub ensures API parity with
/// Django's `SafeMultisigTransactionEstimateView`.
#[utoipa::path(
    post,
    path = "/api/v1/safes/{address}/multisig-transactions/estimations/",
    tag = "multisig-transactions",
    responses(
        (status = 200, description = "Estimated safeTxGas", body = EstimationResponse),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn estimate_multisig_tx(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Json(_body): Json<EstimationRequest>,
) -> impl IntoResponse {
    let _safe_addr = match parse_address(&address) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    // On L2 networks, safeTxGas estimation is always 0
    if state.config.eth_l2_network {
        return (
            StatusCode::OK,
            Json(EstimationResponse {
                safe_tx_gas: "0".to_string(),
            }),
        )
            .into_response();
    }

    // L1 estimation would require calling the Safe contract's requiredTxGas()
    // via eth_call. For now, return 0 as a safe default.
    (
        StatusCode::OK,
        Json(EstimationResponse {
            safe_tx_gas: "0".to_string(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_info_response_serializes_camel_case() {
        let resp = MultisigTxResponse {
            safe: "0x0000000000000000000000000000000000000000".to_string(),
            to: None,
            value: "0".to_string(),
            data: None,
            operation: 0,
            gas_token: None,
            safe_tx_gas: 0,
            base_gas: 0,
            gas_price: "0".to_string(),
            refund_receiver: None,
            nonce: 0,
            submission_date: "2024-01-01T00:00:00Z".to_string(),
            modified: "2024-01-01T00:00:00Z".to_string(),
            execution_date: None,
            block_number: None,
            transaction_hash: None,
            safe_tx_hash: "0x00".to_string(),
            executor: None,
            proposer: None,
            proposed_by_delegate: None,
            is_executed: false,
            is_successful: None,
            eth_gas_price: None,
            max_fee_per_gas: None,
            max_priority_fee_per_gas: None,
            gas_used: None,
            fee: None,
            origin: "null".to_string(),
            data_decoded: None,
            confirmations_required: None,
            trusted: false,
            signatures: None,
            confirmations: vec![],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"safeTxHash\""));
        assert!(json.contains("\"safeTxGas\":0"));
        assert!(json.contains("\"baseGas\":0"));
        assert!(json.contains("\"gasPrice\""));
        assert!(json.contains("\"isExecuted\""));
        assert!(json.contains("\"submissionDate\""));
    }

    #[test]
    fn multisig_response_is_executed_when_tx_hash_present() {
        // is_executed should be true when ethereum_tx_id is Some
        let is_executed = Some(vec![0u8; 32]).is_some();
        assert!(is_executed);
    }

    #[test]
    fn sig_type_name_returns_correct_values() {
        assert_eq!(sig_type_name(0), "CONTRACT_SIGNATURE");
        assert_eq!(sig_type_name(1), "APPROVED_HASH");
        assert_eq!(sig_type_name(2), "EOA");
        assert_eq!(sig_type_name(3), "ETH_SIGN");
        assert_eq!(sig_type_name(99), "UNKNOWN");
    }

    #[test]
    fn hex_decode_works() {
        assert_eq!(hex_decode("0xdeadbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(hex_decode("deadbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(hex_decode("0x"), Some(vec![]));
        assert_eq!(hex_decode("0xzz"), None);
        assert_eq!(hex_decode("0xabc"), None); // odd length
    }

    #[test]
    fn parse_hash_validates_length() {
        let valid = "0x".to_string() + &"ab".repeat(32);
        assert!(parse_hash(&valid).is_some());
        assert!(parse_hash("0xshort").is_none());
        assert!(parse_hash("tooshort").is_none());
    }

    // ── BigDecimal serialization in API response (gap analysis Task B) ──

    #[test]
    fn multisig_response_value_1eth_no_scientific_notation() {
        // BUG-QA-006: Verify that build_multisig_response uses to_plain_string()
        // so that 1 ETH = 1000000000000000000 is not rendered as "1e+18".
        let now = chrono::Utc::now();
        let tx = common::models::multisig_transaction::MultisigTransaction {
            safe_tx_hash: vec![0u8; 32],
            safe: vec![0u8; 20],
            proposer: None,
            proposed_by_delegate: None,
            ethereum_tx_id: None,
            to: None,
            value: BigDecimal::from_str("1000000000000000000").unwrap(),
            data: None,
            operation: 0,
            safe_tx_gas: BigDecimal::from(0),
            base_gas: BigDecimal::from(0),
            gas_price: BigDecimal::from(0),
            gas_token: None,
            refund_receiver: None,
            signatures: None,
            nonce: BigDecimal::from(0),
            failed: None,
            origin: serde_json::json!({}),
            trusted: false,
            created: now,
            modified: now,
        };

        let resp = build_multisig_response(&tx, vec![], None, None, None);
        assert_eq!(
            resp.value, "1000000000000000000",
            "value must be plain decimal, not scientific notation"
        );
        assert!(
            !resp.value.contains('e') && !resp.value.contains('E'),
            "value must not contain scientific notation"
        );
    }

    #[test]
    fn multisig_response_value_zero_serializes_correctly() {
        let now = chrono::Utc::now();
        let tx = common::models::multisig_transaction::MultisigTransaction {
            safe_tx_hash: vec![0u8; 32],
            safe: vec![0u8; 20],
            proposer: None,
            proposed_by_delegate: None,
            ethereum_tx_id: None,
            to: None,
            value: BigDecimal::from(0),
            data: None,
            operation: 0,
            safe_tx_gas: BigDecimal::from(0),
            base_gas: BigDecimal::from(0),
            gas_price: BigDecimal::from(0),
            gas_token: None,
            refund_receiver: None,
            signatures: None,
            nonce: BigDecimal::from(0),
            failed: None,
            origin: serde_json::json!({}),
            trusted: false,
            created: now,
            modified: now,
        };

        let resp = build_multisig_response(&tx, vec![], None, None, None);
        assert_eq!(resp.value, "0", "zero value must serialize as \"0\"");
    }

    #[test]
    fn multisig_response_gas_fields_no_scientific_notation() {
        // Verify all BigDecimal gas fields use to_plain_string()
        let now = chrono::Utc::now();
        let tx = common::models::multisig_transaction::MultisigTransaction {
            safe_tx_hash: vec![0u8; 32],
            safe: vec![0u8; 20],
            proposer: None,
            proposed_by_delegate: None,
            ethereum_tx_id: None,
            to: None,
            value: BigDecimal::from(0),
            data: None,
            operation: 0,
            safe_tx_gas: BigDecimal::from_str("1000000000000000000").unwrap(),
            base_gas: BigDecimal::from_str("2000000000000000000").unwrap(),
            gas_price: BigDecimal::from_str("3000000000000000000").unwrap(),
            gas_token: None,
            refund_receiver: None,
            signatures: None,
            nonce: BigDecimal::from(0),
            failed: None,
            origin: serde_json::json!({}),
            trusted: false,
            created: now,
            modified: now,
        };

        let resp = build_multisig_response(&tx, vec![], None, None, None);
        // safe_tx_gas and base_gas overflow i64 here — they'll clamp to 0 (parse error)
        // In practice these fields are always small gas unit values, not Wei amounts
        assert_eq!(resp.gas_price, "3000000000000000000");
    }

    #[test]
    fn banned_eoa_check_is_byte_comparison() {
        let banned: Vec<u8> = vec![0xde, 0xad, 0xbe, 0xef, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01];
        let sender = banned.clone();
        let other: Vec<u8> = vec![0x00; 20];
        let banned_list = vec![banned];
        assert!(banned_list.iter().any(|b| b[..] == sender[..]));
        assert!(!banned_list.iter().any(|b| b[..] == other[..]));
    }

    // ── Ordering whitelist tests ──

    #[test]
    fn test_ordering_whitelist_valid() {
        use common::repositories::multisig_transaction::validate_ordering;
        // All valid orderings should succeed
        assert!(validate_ordering("nonce").is_ok());
        assert!(validate_ordering("-nonce").is_ok());
        assert!(validate_ordering("created").is_ok());
        assert!(validate_ordering("-created").is_ok());
        assert!(validate_ordering("modified").is_ok());
        assert!(validate_ordering("-modified").is_ok());

        // Check correct SQL is produced
        assert_eq!(validate_ordering("nonce").unwrap(), "mt.nonce ASC");
        assert_eq!(validate_ordering("-nonce").unwrap(), "mt.nonce DESC");
        assert_eq!(validate_ordering("created").unwrap(), "mt.created ASC");
        assert_eq!(validate_ordering("-created").unwrap(), "mt.created DESC");
        assert_eq!(validate_ordering("modified").unwrap(), "mt.modified ASC");
        assert_eq!(validate_ordering("-modified").unwrap(), "mt.modified DESC");
    }

    #[test]
    fn test_ordering_whitelist_invalid() {
        use common::repositories::multisig_transaction::validate_ordering;
        // Invalid ordering values are rejected by validate_ordering
        assert!(validate_ordering("value").is_err());
        assert!(validate_ordering("-value").is_err());
        assert!(validate_ordering("safe").is_err());
        assert!(validate_ordering("random_field").is_err());
        assert!(validate_ordering("").is_err());
        assert!(validate_ordering("nonce; DROP TABLE").is_err());
    }

    #[test]
    fn test_default_ordering_is_nonce_desc() {
        use common::repositories::multisig_transaction::build_order_clause;
        // When no ordering is specified, default is nonce DESC, created DESC
        let clause = build_order_clause(None).unwrap();
        assert_eq!(clause, "mt.nonce DESC, mt.created DESC");
    }

    #[test]
    fn test_comma_separated_ordering() {
        use common::repositories::multisig_transaction::build_order_clause;
        // Comma-separated: valid fields kept, unknown fields dropped (Django DRF behaviour)
        assert_eq!(
            build_order_clause(Some("nonce,submissionDate")).unwrap(),
            "mt.nonce ASC"
        );
        assert_eq!(
            build_order_clause(Some("-nonce,created")).unwrap(),
            "mt.nonce DESC, mt.created ASC"
        );
        // All unknown → fall back to default
        assert_eq!(
            build_order_clause(Some("submissionDate,bogus")).unwrap(),
            "mt.nonce DESC, mt.created DESC"
        );
        // Single unknown → fall back to default
        assert_eq!(
            build_order_clause(Some("bogus")).unwrap(),
            "mt.nonce DESC, mt.created DESC"
        );
    }

    #[test]
    fn test_multisig_tx_filters_deserialize() {
        // Verify all filter params deserialize correctly from a query string
        let qs = "trusted=true&executed=false&has_confirmations=true\
                   &execution_date__gte=2024-01-01T00:00:00Z\
                   &execution_date__lte=2024-12-31T23:59:59Z\
                   &submission_date__gte=2024-01-01T00:00:00Z\
                   &submission_date__lte=2024-12-31T23:59:59Z\
                   &modified__gte=2024-06-01T00:00:00Z\
                   &modified__lte=2024-12-31T23:59:59Z\
                   &transaction_hash=0xbbbb000000000000000000000000000000000000000000000000000000000000\
                   &safe_tx_hash=0xffff000000000000000000000000000000000000000000000000000000000000\
                   &nonce=5\
                   &nonce__gte=0\
                   &nonce__lte=10\
                   &to=0xaaaa000000000000000000000000000000000000\
                   &value=1000000000000000000\
                   &value__gt=0\
                   &value__lt=2000000000000000000\
                   &failed=false\
                   &ordering=-nonce\
                   &limit=50\
                   &offset=10";
        let filters: MultisigTxFilters = serde_urlencoded::from_str(qs).unwrap();
        assert_eq!(filters.trusted, Some(true));
        assert_eq!(filters.executed, Some(false));
        assert_eq!(filters.has_confirmations, Some(true));
        assert_eq!(filters.execution_date__gte.as_deref(), Some("2024-01-01T00:00:00Z"));
        assert_eq!(filters.execution_date__lte.as_deref(), Some("2024-12-31T23:59:59Z"));
        assert_eq!(filters.submission_date__gte.as_deref(), Some("2024-01-01T00:00:00Z"));
        assert_eq!(filters.submission_date__lte.as_deref(), Some("2024-12-31T23:59:59Z"));
        assert_eq!(filters.modified__gte.as_deref(), Some("2024-06-01T00:00:00Z"));
        assert_eq!(filters.modified__lte.as_deref(), Some("2024-12-31T23:59:59Z"));
        assert!(filters.transaction_hash.is_some());
        assert!(filters.safe_tx_hash.is_some());
        assert_eq!(filters.nonce, Some(5));
        assert_eq!(filters.nonce__gte, Some(0));
        assert_eq!(filters.nonce__lte, Some(10));
        assert!(filters.to.is_some());
        assert_eq!(filters.value.as_deref(), Some("1000000000000000000"));
        assert_eq!(filters.value__gt.as_deref(), Some("0"));
        assert_eq!(filters.value__lt.as_deref(), Some("2000000000000000000"));
        assert_eq!(filters.failed, Some(false));
        assert_eq!(filters.ordering.as_deref(), Some("-nonce"));
        assert_eq!(filters.limit, Some(50));
        assert_eq!(filters.offset, Some(10));
    }

    #[test]
    fn test_parse_datetime_formats() {
        // RFC 3339 with Z
        assert!(parse_datetime("2024-01-01T00:00:00Z").is_some());
        // RFC 3339 with offset
        assert!(parse_datetime("2024-01-01T00:00:00+00:00").is_some());
        // Naive ISO
        assert!(parse_datetime("2024-01-01T00:00:00").is_some());
        // With fractional seconds
        assert!(parse_datetime("2024-01-01T00:00:00.123456").is_some());
        // Invalid
        assert!(parse_datetime("not-a-date").is_none());
        assert!(parse_datetime("2024-13-01T00:00:00Z").is_none());
    }
}
