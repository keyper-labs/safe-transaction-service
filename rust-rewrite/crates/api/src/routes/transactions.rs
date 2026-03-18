use axum::{
    extract::{Path, Query, RawQuery, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sqlx::types::BigDecimal;
use std::str::FromStr;

use crate::{
    address::{parse_address, to_checksum_hex},
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    routes::multisig_txs::{build_multisig_response, load_confirmations_required, load_exec_info, MultisigTxResponse},
    state::AppState,
};
use common::repositories::{
    ethereum_tx::EthereumTxRepo,
    module_transaction::{ModuleTransactionRepo, ModuleTxQueryFilter},
    multisig_confirmation::MultisigConfirmationRepo,
    multisig_transaction::MultisigTransactionRepo,
    safe_relevant_transaction::SafeRelevantTransactionRepo,
    transfer::{TransferQueryFilter, TransferRepo},
};
use common::view_cache::{build_query_key, MODULE_TX_CACHE_TAG, TRANSFERS_CACHE_TAG};

// ── Transfer response ────────────────────────────────────────────────────────

#[derive(Serialize, Clone, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferResponse {
    #[serde(rename = "type")]
    #[schema(rename = "type")]
    pub transfer_type: String,
    pub execution_date: String,
    pub block_number: i32,
    pub transaction_hash: String,
    pub to: Option<String>,
    #[serde(rename = "from")]
    #[schema(rename = "from")]
    pub from: String,
    pub value: Option<String>,
    pub token_id: Option<String>,
    pub token_address: Option<String>,
    pub transfer_id: String,
    pub token_info: Option<TokenInfoResponse>,
}

fn transfer_id(
    transfer_type: &str,
    tx_hash: &[u8],
    log_index: Option<i32>,
    trace_address: Option<&str>,
) -> String {
    let hash_hex: String = tx_hash.iter().map(|b| format!("{b:02x}")).collect();
    if transfer_type == "ETHER_TRANSFER" {
        let trace = trace_address.unwrap_or("[]");
        format!("i{hash_hex}{trace}")
    } else {
        format!("e{hash_hex}{}", log_index.unwrap_or(0))
    }
}

pub fn transfer_row_to_response(
    row: &common::repositories::transfer::TransferRow,
) -> TransferResponse {
    transfer_row_to_response_with_token(row, None)
}

pub fn transfer_row_to_response_with_token(
    row: &common::repositories::transfer::TransferRow,
    token_info: Option<TokenInfoResponse>,
) -> TransferResponse {
    let tx_hash_hex: String = row.ethereum_tx_id.iter().map(|b| format!("{b:02x}")).collect();

    // Refine transfer type using token metadata (mirrors Django's
    // TransferWithTokenInfoResponseSerializer.get_type). ERC20 and ERC721
    // Transfer events share the same signature, so the DB classification
    // based on topic count can be wrong. When token info is available,
    // use `decimals` to decide: decimals=None → ERC721, decimals=Some → ERC20.
    let mut transfer_type = row.transfer_type.clone();
    let mut value = row.value.as_ref().map(|v| v.to_plain_string());
    let mut token_id = row.token_id.as_ref().map(|v| v.to_plain_string());

    if transfer_type == "ERC20_TRANSFER" || transfer_type == "ERC721_TRANSFER" {
        if let Some(ref ti) = token_info {
            if ti.decimals.is_none() {
                // NFT — force ERC721; swap value→token_id if needed
                transfer_type = "ERC721_TRANSFER".to_string();
                if token_id.is_none() {
                    std::mem::swap(&mut token_id, &mut value);
                }
            } else {
                // Fungible — force ERC20; swap token_id→value if needed
                transfer_type = "ERC20_TRANSFER".to_string();
                if value.is_none() {
                    std::mem::swap(&mut token_id, &mut value);
                }
            }
        }
    }

    let tid = transfer_id(
        &transfer_type,
        &row.ethereum_tx_id,
        row.log_index,
        row.trace_address.as_deref(),
    );
    TransferResponse {
        transfer_type,
        execution_date: row.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        block_number: row.block_number,
        transaction_hash: format!("0x{tx_hash_hex}"),
        to: row.to_addr.as_ref().map(|b| to_checksum_hex(b)),
        from: to_checksum_hex(&row.from_addr),
        value,
        token_id,
        token_address: row.token_address.as_ref().map(|b| to_checksum_hex(b)),
        transfer_id: tid,
        token_info,
    }
}

/// Batch-load token info for a set of transfer rows.
/// Returns a map from token address bytes to TokenInfoResponse.
///
/// Uses a single `WHERE address = ANY($1)` query to batch-load all token
/// metadata, avoiding the N+1 pattern of individual `find_by_address` calls.
pub async fn batch_load_token_info(
    pool: &sqlx::PgPool,
    rows: &[common::repositories::transfer::TransferRow],
    logo_base_uri: Option<&str>,
) -> std::collections::HashMap<Vec<u8>, TokenInfoResponse> {
    use std::collections::{HashMap, HashSet};

    // Collect unique token addresses
    let addrs: HashSet<&Vec<u8>> = rows
        .iter()
        .filter_map(|r| r.token_address.as_ref())
        .collect();

    if addrs.is_empty() {
        return HashMap::new();
    }

    let addr_list: Vec<Vec<u8>> = addrs.into_iter().cloned().collect();

    // Single batch query
    let tokens: Vec<common::models::token::Token> = sqlx::query_as(
        r#"SELECT address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price
           FROM tokens_token
           WHERE address = ANY($1)"#,
    )
    .bind(&addr_list)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let mut map = HashMap::with_capacity(tokens.len());
    for token in tokens {
        let logo_uri = token.get_full_logo_uri(logo_base_uri);
        let token_type = if token.decimals.is_some() {
            "ERC20".to_string()
        } else {
            "ERC721".to_string()
        };
        let addr = token.address.clone();
        map.insert(
            addr.clone(),
            TokenInfoResponse {
                token_type,
                address: to_checksum_hex(&addr),
                name: token.name,
                symbol: token.symbol,
                decimals: token.decimals,
                logo_uri,
                trusted: token.trusted,
            },
        );
    }
    map
}

// ── Transfer query filters ───────────────────────────────────────────────────

/// Query parameters for transfer endpoints, matching Django's TransferListFilter.
#[derive(Deserialize, Default, Debug)]
pub struct TransferFilters {
    // Pagination
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    // Address filters
    #[serde(rename = "_from")]
    pub from_addr: Option<String>,
    pub to: Option<String>,
    pub token_address: Option<String>,
    // Transaction / block filters
    pub transaction_hash: Option<String>,
    pub block_number: Option<i64>,
    pub block_number__gt: Option<i64>,
    pub block_number__lt: Option<i64>,
    // Execution date filters (ISO datetime strings)
    pub execution_date__gte: Option<String>,
    pub execution_date__lte: Option<String>,
    pub execution_date__gt: Option<String>,
    pub execution_date__lt: Option<String>,
    // Value filters (BigDecimal as string)
    pub value: Option<String>,
    pub value__gt: Option<String>,
    pub value__lt: Option<String>,
    // Type filters
    pub erc20: Option<bool>,
    pub erc721: Option<bool>,
    pub ether: Option<bool>,
}

/// Parse a hex address string to 20-byte Vec, or return None if invalid.
fn parse_filter_address(s: &str) -> Option<Vec<u8>> {
    parse_address(s).ok().map(|a| a.to_vec())
}

/// Parse a hex hash string (0x-prefixed, 64 hex chars) to 32-byte Vec.
fn parse_filter_hash(s: &str) -> Option<Vec<u8>> {
    let hex = s.strip_prefix("0x").unwrap_or(s);
    if hex.len() != 64 {
        return None;
    }
    let mut bytes = vec![0u8; 32];
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let byte_str = std::str::from_utf8(chunk).ok()?;
        bytes[i] = u8::from_str_radix(byte_str, 16).ok()?;
    }
    Some(bytes)
}

/// Parse an ISO datetime string to DateTime<Utc>.
fn parse_filter_datetime(s: &str) -> Option<DateTime<chrono::Utc>> {
    // Try RFC 3339 first, then common formats
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&chrono::Utc));
    }
    // Try without timezone (assume UTC)
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return Some(ndt.and_utc());
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
        return Some(ndt.and_utc());
    }
    None
}

impl TransferFilters {
    /// Convert query params to repo-level filter struct.
    fn to_query_filter(&self) -> TransferQueryFilter {
        TransferQueryFilter {
            from_addr: self.from_addr.as_ref().and_then(|s| parse_filter_address(s)),
            to_addr: self.to.as_ref().and_then(|s| parse_filter_address(s)),
            token_address: self.token_address.as_ref().and_then(|s| parse_filter_address(s)),
            transaction_hash: self.transaction_hash.as_ref().and_then(|s| parse_filter_hash(s)),
            block_number: self.block_number,
            block_number_gt: self.block_number__gt,
            block_number_lt: self.block_number__lt,
            execution_date_gte: self.execution_date__gte.as_ref().and_then(|s| parse_filter_datetime(s)),
            execution_date_lte: self.execution_date__lte.as_ref().and_then(|s| parse_filter_datetime(s)),
            execution_date_gt: self.execution_date__gt.as_ref().and_then(|s| parse_filter_datetime(s)),
            execution_date_lt: self.execution_date__lt.as_ref().and_then(|s| parse_filter_datetime(s)),
            value: self.value.as_ref().and_then(|s| BigDecimal::from_str(s).ok()),
            value_gt: self.value__gt.as_ref().and_then(|s| BigDecimal::from_str(s).ok()),
            value_lt: self.value__lt.as_ref().and_then(|s| BigDecimal::from_str(s).ok()),
            erc20: self.erc20,
            erc721: self.erc721,
            ether: self.ether,
        }
    }

    /// Check if any SQL-level filters (beyond pagination and type selection) are set.
    ///
    /// Type filters (erc20/erc721/ether) are excluded because they only control
    /// which UNION ALL members to include — they don't need the NULL-coalescing
    /// filtered SQL path that prevents PostgreSQL from using indexes.
    fn has_sql_filters(&self) -> bool {
        self.from_addr.is_some()
            || self.to.is_some()
            || self.token_address.is_some()
            || self.transaction_hash.is_some()
            || self.block_number.is_some()
            || self.block_number__gt.is_some()
            || self.block_number__lt.is_some()
            || self.execution_date__gte.is_some()
            || self.execution_date__lte.is_some()
            || self.execution_date__gt.is_some()
            || self.execution_date__lt.is_some()
            || self.value.is_some()
            || self.value__gt.is_some()
            || self.value__lt.is_some()
    }

    /// Check if any type filters are set (erc20/erc721/ether).
    fn has_type_filters(&self) -> bool {
        self.erc20.is_some() || self.erc721.is_some() || self.ether.is_some()
    }
}

// ── Module transaction query filters ─────────────────────────────────────────

/// Query parameters for module transaction endpoint, matching Django's ModuleTransactionFilter.
#[derive(Deserialize, Default, Debug)]
pub struct ModuleTxFilters {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub module: Option<String>,
    pub to: Option<String>,
    pub operation: Option<i16>,
    pub failed: Option<bool>,
    pub transaction_hash: Option<String>,
    pub block_number: Option<i64>,
    pub block_number__gt: Option<i64>,
    pub block_number__lt: Option<i64>,
    pub ordering: Option<String>,
}

impl ModuleTxFilters {
    /// Convert query params to repo-level filter struct.
    fn to_query_filter(&self) -> ModuleTxQueryFilter {
        ModuleTxQueryFilter {
            module: self.module.as_ref().and_then(|s| parse_filter_address(s)),
            to: self.to.as_ref().and_then(|s| parse_filter_address(s)),
            operation: self.operation,
            failed: self.failed,
            transaction_hash: self.transaction_hash.as_ref().and_then(|s| parse_filter_hash(s)),
            block_number: self.block_number,
            block_number_gt: self.block_number__gt,
            block_number_lt: self.block_number__lt,
            ordering: self.ordering.clone(),
        }
    }

    /// Check if any filters (beyond pagination and ordering) are set.
    fn has_filters(&self) -> bool {
        self.module.is_some()
            || self.to.is_some()
            || self.operation.is_some()
            || self.failed.is_some()
            || self.transaction_hash.is_some()
            || self.block_number.is_some()
            || self.block_number__gt.is_some()
            || self.block_number__lt.is_some()
            || self.ordering.is_some()
    }
}

// ── Transfer handlers ────────────────────────────────────────────────────────

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/transfers/",
    tag = "transfers",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
        ("_from" = Option<String>, Query, description = "Filter by sender address"),
        ("to" = Option<String>, Query, description = "Filter by recipient address"),
        ("token_address" = Option<String>, Query, description = "Filter by token contract address"),
        ("transaction_hash" = Option<String>, Query, description = "Filter by transaction hash"),
        ("block_number" = Option<i64>, Query, description = "Filter by exact block number"),
        ("block_number__gt" = Option<i64>, Query, description = "Filter by block number greater than"),
        ("block_number__lt" = Option<i64>, Query, description = "Filter by block number less than"),
        ("execution_date__gte" = Option<String>, Query, description = "Filter by execution date >= (ISO datetime)"),
        ("execution_date__lte" = Option<String>, Query, description = "Filter by execution date <= (ISO datetime)"),
        ("execution_date__gt" = Option<String>, Query, description = "Filter by execution date > (ISO datetime)"),
        ("execution_date__lt" = Option<String>, Query, description = "Filter by execution date < (ISO datetime)"),
        ("value" = Option<String>, Query, description = "Filter by exact value"),
        ("value__gt" = Option<String>, Query, description = "Filter by value greater than"),
        ("value__lt" = Option<String>, Query, description = "Filter by value less than"),
        ("erc20" = Option<bool>, Query, description = "Filter to ERC20 transfers only"),
        ("erc721" = Option<bool>, Query, description = "Filter to ERC721 transfers only"),
        ("ether" = Option<bool>, Query, description = "Filter to Ether transfers only"),
    ),
    responses(
        (status = 200, description = "Paginated transfer list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_transfers(
    State(state): State<AppState>,
    Path(address): Path<String>,
    RawQuery(raw_query): RawQuery,
    Query(filters): Query<TransferFilters>,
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
        if let Some(cached) = vc.get(TRANSFERS_CACHE_TAG, &address, &query_key).await {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&cached) {
                return (StatusCode::OK, Json(val)).into_response();
            }
        }
    }

    let limit = filters.limit.unwrap_or(100).min(200).max(1);
    let offset = filters.offset.unwrap_or(0).max(0);

    let repo = TransferRepo { pool: &state.db };

    let per_type_limit = state.config.tx_service_all_txs_endpoint_limit_transfers;
    let (count, rows) = if filters.has_sql_filters() {
        // Use the filtered SQL path (NULL-coalescing) only when real SQL filters exist
        let query_filter = filters.to_query_filter();
        match repo.list_for_safe_filtered(&addr_bytes, &query_filter, limit, offset, per_type_limit).await {
            Ok(r) => r,
            Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        }
    } else {
        // Use the fast unfiltered path; type filters control which UNION members to include
        let type_filter = if filters.has_type_filters() {
            Some(filters.to_query_filter())
        } else {
            None
        };
        match repo.list_for_safe(&addr_bytes, limit, offset, per_type_limit, type_filter.as_ref()).await {
            Ok(r) => r,
            Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        }
    };

    let logo_base_uri = Some(state.config.tokens_logo_base_uri.as_str());
    let token_map = batch_load_token_info(&state.db, &rows, logo_base_uri).await;
    let results: Vec<TransferResponse> = rows
        .iter()
        .map(|row| {
            let ti = row.token_address.as_ref().and_then(|a| token_map.get(a).cloned());
            transfer_row_to_response_with_token(row, ti)
        })
        .collect();
    let base_url = format!("/api/v1/safes/{address}/transfers/");
    let page = Page::new(count, results, limit, offset, &base_url);

    // Store in view cache
    if let Some(ref vc) = state.view_cache {
        if let Ok(json_str) = serde_json::to_string(&page) {
            if let Err(e) = vc.set(TRANSFERS_CACHE_TAG, &address, &query_key, &json_str).await {
                tracing::warn!("Failed to set view cache for transfers: {e}");
            }
        }
    }

    (StatusCode::OK, Json(page)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/incoming-transfers/",
    tag = "transfers",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
        ("_from" = Option<String>, Query, description = "Filter by sender address"),
        ("to" = Option<String>, Query, description = "Filter by recipient address"),
        ("token_address" = Option<String>, Query, description = "Filter by token contract address"),
        ("transaction_hash" = Option<String>, Query, description = "Filter by transaction hash"),
        ("block_number" = Option<i64>, Query, description = "Filter by exact block number"),
        ("block_number__gt" = Option<i64>, Query, description = "Filter by block number greater than"),
        ("block_number__lt" = Option<i64>, Query, description = "Filter by block number less than"),
        ("execution_date__gte" = Option<String>, Query, description = "Filter by execution date >= (ISO datetime)"),
        ("execution_date__lte" = Option<String>, Query, description = "Filter by execution date <= (ISO datetime)"),
        ("execution_date__gt" = Option<String>, Query, description = "Filter by execution date > (ISO datetime)"),
        ("execution_date__lt" = Option<String>, Query, description = "Filter by execution date < (ISO datetime)"),
        ("value" = Option<String>, Query, description = "Filter by exact value"),
        ("value__gt" = Option<String>, Query, description = "Filter by value greater than"),
        ("value__lt" = Option<String>, Query, description = "Filter by value less than"),
        ("erc20" = Option<bool>, Query, description = "Filter to ERC20 transfers only"),
        ("erc721" = Option<bool>, Query, description = "Filter to ERC721 transfers only"),
        ("ether" = Option<bool>, Query, description = "Filter to Ether transfers only"),
    ),
    responses(
        (status = 200, description = "Paginated incoming transfer list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_incoming_transfers(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Query(filters): Query<TransferFilters>,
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

    let limit = filters.limit.unwrap_or(100).min(200).max(1);
    let offset = filters.offset.unwrap_or(0).max(0);

    let repo = TransferRepo { pool: &state.db };
    let per_type_limit = state.config.tx_service_all_txs_endpoint_limit_transfers;

    let (count, rows) = if filters.has_sql_filters() {
        let query_filter = filters.to_query_filter();
        match repo.incoming_for_safe_filtered(&addr_bytes, &query_filter, limit, offset, per_type_limit).await {
            Ok(r) => r,
            Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        }
    } else {
        let type_filter = if filters.has_type_filters() {
            Some(filters.to_query_filter())
        } else {
            None
        };
        match repo.incoming_for_safe(&addr_bytes, limit, offset, per_type_limit, type_filter.as_ref()).await {
            Ok(r) => r,
            Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        }
    };

    let logo_base_uri = Some(state.config.tokens_logo_base_uri.as_str());
    let token_map = batch_load_token_info(&state.db, &rows, logo_base_uri).await;
    let results: Vec<TransferResponse> = rows
        .iter()
        .map(|row| {
            let ti = row.token_address.as_ref().and_then(|a| token_map.get(a).cloned());
            transfer_row_to_response_with_token(row, ti)
        })
        .collect();
    let base_url = format!("/api/v1/safes/{address}/incoming-transfers/");
    let page = Page::new(count, results, limit, offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

// ── Module transactions ───────────────────────────────────────────────────────

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModuleTransactionResponse {
    pub safe: String,
    pub module: String,
    pub to: String,
    pub value: String,
    pub data: Option<String>,
    pub operation: i16,
    pub is_successful: bool,
    pub execution_date: String,
    pub created: String,
    pub modified: String,
    pub block_number: Option<i64>,
    pub transaction_hash: Option<String>,
    pub module_transaction_id: Option<String>,
    pub data_decoded: Option<serde_json::Value>,
}

/// Enrichment data for module transactions fetched via a batch JOIN query.
#[derive(Debug, Clone, sqlx::FromRow)]
struct ModuleTxEnrichment {
    internal_tx_id: i64,
    ethereum_tx_id: Vec<u8>,
    trace_address: String,
    block_id: Option<i32>,
}

/// Batch-fetch enrichment data (tx_hash, block_number, trace_address) for a set of module txs.
async fn fetch_module_tx_enrichment(
    pool: &sqlx::PgPool,
    internal_tx_ids: &[i64],
) -> std::collections::HashMap<i64, ModuleTxEnrichment> {
    if internal_tx_ids.is_empty() {
        return std::collections::HashMap::new();
    }
    let rows: Vec<ModuleTxEnrichment> = sqlx::query_as(
        r#"
        SELECT it.id as internal_tx_id, it.ethereum_tx_id, it.trace_address, et.block_id
        FROM history_internaltx it
        JOIN history_ethereumtx et ON it.ethereum_tx_id = et.tx_hash
        WHERE it.id = ANY($1::bigint[])
        "#,
    )
    .bind(internal_tx_ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    rows.into_iter().map(|r| (r.internal_tx_id, r)).collect()
}

/// Build a ModuleTransactionResponse from a ModuleTransaction and optional enrichment data.
fn build_module_tx_response(
    tx: &common::models::module_transaction::ModuleTransaction,
    enrichment: Option<&ModuleTxEnrichment>,
) -> ModuleTransactionResponse {
    let data_hex = tx.data.as_ref().map(|d| {
        format!(
            "0x{}",
            d.iter().map(|b| format!("{b:02x}")).collect::<String>()
        )
    });
    let tx_hash_hex = enrichment.map(|e| {
        e.ethereum_tx_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    });
    ModuleTransactionResponse {
        safe: to_checksum_hex(&tx.safe),
        module: to_checksum_hex(&tx.module),
        to: to_checksum_hex(&tx.to),
        value: tx.value.to_plain_string(),
        data: data_hex,
        operation: tx.operation,
        is_successful: !tx.failed,
        execution_date: tx.created.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        created: tx.created.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        modified: tx.modified.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        block_number: enrichment.and_then(|e| e.block_id.map(|b| b as i64)),
        transaction_hash: tx_hash_hex.as_ref().map(|h| format!("0x{h}")),
        module_transaction_id: tx_hash_hex.as_ref().map(|h| {
            let trace = enrichment.map(|e| e.trace_address.as_str()).unwrap_or("");
            format!("i{h}{trace}")
        }),
        data_decoded: None, // TODO: decode data if tx_decoder is available
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/module-transactions/",
    tag = "transactions",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
        ("module" = Option<String>, Query, description = "Filter by module address"),
        ("to" = Option<String>, Query, description = "Filter by destination address"),
        ("operation" = Option<i16>, Query, description = "Filter by operation (0=CALL, 1=DELEGATE_CALL)"),
        ("failed" = Option<bool>, Query, description = "Filter by failed status"),
        ("transaction_hash" = Option<String>, Query, description = "Filter by transaction hash"),
        ("block_number" = Option<i64>, Query, description = "Filter by exact block number"),
        ("block_number__gt" = Option<i64>, Query, description = "Filter by block number greater than"),
        ("block_number__lt" = Option<i64>, Query, description = "Filter by block number less than"),
        ("ordering" = Option<String>, Query, description = "Ordering: 'created' (ASC) or '-created' (DESC, default)"),
    ),
    responses(
        (status = 200, description = "Paginated module transaction list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_module_txs(
    State(state): State<AppState>,
    Path(address): Path<String>,
    RawQuery(raw_query): RawQuery,
    Query(filters): Query<ModuleTxFilters>,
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
        if let Some(cached) = vc.get(MODULE_TX_CACHE_TAG, &address, &query_key).await {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&cached) {
                return (StatusCode::OK, Json(val)).into_response();
            }
        }
    }

    let limit = filters.limit.unwrap_or(100).min(200).max(1);
    let offset = filters.offset.unwrap_or(0).max(0);

    let repo = ModuleTransactionRepo { pool: &state.db };

    let (count, txs) = if filters.has_filters() {
        let query_filter = filters.to_query_filter();
        match repo.list_for_safe_filtered(&addr_bytes, &query_filter, limit, offset).await {
            Ok(r) => r,
            Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        }
    } else {
        match repo.list_for_safe(&addr_bytes, limit, offset).await {
            Ok(r) => r,
            Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        }
    };

    // Batch-fetch enrichment data (tx_hash, block_number, trace_address) for all module txs
    let internal_tx_ids: Vec<i64> = txs.iter().map(|tx| tx.internal_tx_id).collect();
    let enrichment_map = fetch_module_tx_enrichment(&state.db, &internal_tx_ids).await;

    let results: Vec<ModuleTransactionResponse> = txs
        .iter()
        .map(|tx| {
            let lookup = enrichment_map.get(&tx.internal_tx_id);
            build_module_tx_response(tx, lookup)
        })
        .collect();

    let base_url = format!("/api/v1/safes/{address}/module-transactions/");
    let page = Page::new(count, results, limit, offset, &base_url);

    // Store in view cache
    if let Some(ref vc) = state.view_cache {
        if let Ok(json_str) = serde_json::to_string(&page) {
            if let Err(e) = vc.set(MODULE_TX_CACHE_TAG, &address, &query_key, &json_str).await {
                tracing::warn!("Failed to set view cache for module txs: {e}");
            }
        }
    }

    (StatusCode::OK, Json(page)).into_response()
}

// ── All transactions ──────────────────────────────────────────────────────────

/// Multisig transaction response with transfers and txType for all-transactions endpoint.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultisigTxWithTransfersResponse {
    #[serde(flatten)]
    pub inner: MultisigTxResponse,
    pub transfers: Vec<TransferResponse>,
    pub tx_type: String,
}

/// Module transaction response with transfers and txType for all-transactions endpoint.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleTxWithTransfersResponse {
    pub created: String,
    pub execution_date: String,
    pub block_number: Option<i32>,
    pub is_successful: bool,
    pub transaction_hash: Option<String>,
    pub safe: String,
    pub module: String,
    pub to: String,
    pub value: String,
    pub data: Option<String>,
    pub operation: i16,
    pub data_decoded: Option<serde_json::Value>,
    pub module_transaction_id: String,
    pub transfers: Vec<TransferResponse>,
    pub tx_type: String,
}

/// Plain Ethereum transaction with transfers for all-transactions endpoint.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EthereumTxWithTransfersResponse {
    pub execution_date: String,
    #[serde(rename = "from")]
    pub from_addr: Option<String>,
    pub to: Option<String>,
    pub data: Option<String>,
    pub tx_hash: Option<String>,
    pub block_number: Option<i32>,
    pub transfers: Vec<TransferResponse>,
    pub tx_type: String,
}

/// Polymorphic response for the all-transactions endpoint.
/// Uses untagged serde so each variant serializes with its own field set.
#[derive(Serialize)]
#[serde(untagged)]
pub enum AllTxItem {
    Multisig(MultisigTxWithTransfersResponse),
    Module(ModuleTxWithTransfersResponse),
    Ethereum(EthereumTxWithTransfersResponse),
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/all-transactions/",
    tag = "transactions",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated list of all transaction types", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn all_transactions(
    State(state): State<AppState>,
    Path(address): Path<String>,
    lo: LimitOffset,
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

    // Use SmallPagination defaults: cap limit at 100
    let limit = lo.limit.min(100);
    let offset = lo.offset;

    let srt_repo = SafeRelevantTransactionRepo { pool: &state.db };
    let (count, page_items) = match srt_repo.list_for_safe(&addr_bytes, limit, offset).await {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let tx_ids: Vec<Vec<u8>> = page_items.iter().map(|item| item.ethereum_tx_id.clone()).collect();

    // Batch-load multisig transactions for these tx ids
    let multisig_repo = MultisigTransactionRepo { pool: &state.db };
    let multisig_txs = multisig_repo
        .find_by_ethereum_tx_ids(&addr_bytes, &tx_ids)
        .await
        .unwrap_or_default();

    // Index multisig txs by ethereum_tx_id
    let mut multisig_by_tx: std::collections::HashMap<Vec<u8>, Vec<common::models::multisig_transaction::MultisigTransaction>> =
        std::collections::HashMap::new();
    for mtx in multisig_txs {
        if let Some(ref etx_id) = mtx.ethereum_tx_id {
            multisig_by_tx
                .entry(etx_id.clone())
                .or_default()
                .push(mtx);
        }
    }

    // Batch-load module transactions for these tx ids
    let module_repo = ModuleTransactionRepo { pool: &state.db };
    let module_txs = module_repo
        .find_by_ethereum_tx_ids(&addr_bytes, &tx_ids)
        .await
        .unwrap_or_default();

    // Get internal_tx_id -> ethereum_tx_id mapping for module txs
    let internal_tx_ids: Vec<i64> = module_txs.iter().map(|mt| mt.internal_tx_id).collect();
    let itx_to_etx = module_repo
        .get_ethereum_tx_ids_for_internal_txs(&internal_tx_ids)
        .await
        .unwrap_or_default();

    // Index module txs by ethereum_tx_id
    let mut module_by_tx: std::collections::HashMap<Vec<u8>, Vec<common::models::module_transaction::ModuleTransactionWithTrace>> =
        std::collections::HashMap::new();
    for mtx in module_txs {
        if let Some(etx_id) = itx_to_etx.get(&mtx.internal_tx_id) {
            module_by_tx
                .entry(etx_id.clone())
                .or_default()
                .push(mtx);
        }
    }

    // Batch-load all transfers for the tx ids on this page
    let transfer_repo = TransferRepo { pool: &state.db };
    let all_transfers = transfer_repo
        .list_by_tx_ids(&tx_ids)
        .await
        .unwrap_or_default();

    // Batch-load token info for all transfers
    let logo_base_uri = Some(state.config.tokens_logo_base_uri.as_str());
    let token_map = batch_load_token_info(&state.db, &all_transfers, logo_base_uri).await;

    // Group transfers by ethereum_tx_id
    let mut transfers_by_tx: std::collections::HashMap<Vec<u8>, Vec<TransferResponse>> =
        std::collections::HashMap::new();
    for row in &all_transfers {
        let ti = row.token_address.as_ref().and_then(|a| token_map.get(a).cloned());
        transfers_by_tx
            .entry(row.ethereum_tx_id.clone())
            .or_default()
            .push(transfer_row_to_response_with_token(row, ti));
    }

    // Batch-load EthereumTx rows for populating ETHEREUM_TRANSACTION fields
    let eth_tx_repo = EthereumTxRepo { pool: &state.db };
    let eth_txs = eth_tx_repo.find_by_tx_hashes(&tx_ids).await.unwrap_or_default();
    let eth_tx_by_hash: std::collections::HashMap<Vec<u8>, common::models::ethereum_tx::EthereumTx> =
        eth_txs.into_iter().map(|etx| (etx.tx_hash.clone(), etx)).collect();

    // Batch-load confirmations for all multisig txs on this page
    let conf_repo = MultisigConfirmationRepo { pool: &state.db };

    let mut results: Vec<AllTxItem> = Vec::new();
    for item in &page_items {
        let item_transfers = transfers_by_tx
            .remove(&item.ethereum_tx_id)
            .unwrap_or_default();

        // Check if this ethereum_tx_id corresponds to a multisig tx
        if let Some(mut mtxs) = multisig_by_tx.remove(&item.ethereum_tx_id) {
            let exec_info = load_exec_info(&state.db, &item.ethereum_tx_id).await;
            for mtx in mtxs.drain(..) {
                let confs = conf_repo
                    .list_by_tx_hash(&mtx.safe_tx_hash)
                    .await
                    .unwrap_or_default();
                let conf_required = load_confirmations_required(&state.db, &mtx.safe, &mtx.nonce, &mtx.safe_tx_hash).await;
                let inner = build_multisig_response(&mtx, confs, exec_info.as_ref(), conf_required, Some(&state.decoder));
                results.push(AllTxItem::Multisig(MultisigTxWithTransfersResponse {
                    inner,
                    transfers: item_transfers.clone(),
                    tx_type: "MULTISIG_TRANSACTION".to_string(),
                }));
            }
            continue;
        }

        // Check if this ethereum_tx_id corresponds to a module tx
        if let Some(mut mtxs) = module_by_tx.remove(&item.ethereum_tx_id) {
            let tx_hash_hex: String = item
                .ethereum_tx_id
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            for mtx in mtxs.drain(..) {
                let data_hex = mtx.data.as_ref().map(|d| {
                    format!(
                        "0x{}",
                        d.iter().map(|b| format!("{b:02x}")).collect::<String>()
                    )
                });
                let mod_data_decoded = mtx.data.as_ref().and_then(|d| {
                    if d.is_empty() { return None; }
                    state.decoder.get_data_decoded(d, Some(&mtx.to))
                        .and_then(|dd| serde_json::to_value(dd).ok())
                });
                let mod_block = eth_tx_by_hash.get(&item.ethereum_tx_id)
                    .and_then(|etx| etx.block_id);
                results.push(AllTxItem::Module(ModuleTxWithTransfersResponse {
                    created: mtx.created.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                    execution_date: mtx.created.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                    block_number: mod_block,
                    is_successful: !mtx.failed,
                    transaction_hash: Some(format!("0x{tx_hash_hex}")),
                    safe: to_checksum_hex(&mtx.safe),
                    module: to_checksum_hex(&mtx.module),
                    to: to_checksum_hex(&mtx.to),
                    value: mtx.value.to_plain_string(),
                    data: data_hex,
                    operation: mtx.operation,
                    data_decoded: mod_data_decoded,
                    module_transaction_id: format!("i{tx_hash_hex}{}", mtx.trace_address),
                    transfers: item_transfers.clone(),
                    tx_type: "MODULE_TRANSACTION".to_string(),
                }));
            }
            continue;
        }

        // Fallback: plain Ethereum transaction — enrich from history_ethereumtx
        let tx_hash_hex: String = item
            .ethereum_tx_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let etx = eth_tx_by_hash.get(&item.ethereum_tx_id);
        results.push(AllTxItem::Ethereum(EthereumTxWithTransfersResponse {
            execution_date: item.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            from_addr: etx.and_then(|e| e._from.as_ref().map(|a| to_checksum_hex(a))),
            to: etx.and_then(|e| e.to.as_ref().map(|a| to_checksum_hex(a))),
            data: etx.and_then(|e| e.data.as_ref().map(|d| format!("0x{}", d.iter().map(|b| format!("{b:02x}")).collect::<String>()))),
            tx_hash: Some(format!("0x{tx_hash_hex}")),
            block_number: etx.and_then(|e| e.block_id),
            transfers: item_transfers,
            tx_type: "ETHEREUM_TRANSACTION".to_string(),
        }));
    }

    let base_url = format!("/api/v1/safes/{address}/all-transactions/");
    let page = Page::new(count, results, limit, offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

// ── Single transfer by ID ────────────────────────────────────────────────────

/// Token info embedded in transfer responses.
#[derive(Serialize, Clone, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TokenInfoResponse {
    #[serde(rename = "type")]
    #[schema(rename = "type")]
    pub token_type: String,
    pub address: String,
    pub name: String,
    pub symbol: String,
    pub decimals: Option<i32>,
    pub logo_uri: Option<String>,
    pub trusted: bool,
}

/// Response for a single transfer lookup, enriched with optional tokenInfo.
#[derive(Serialize, Clone, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SingleTransferResponse {
    #[serde(rename = "type")]
    #[schema(rename = "type")]
    pub transfer_type: String,
    pub execution_date: String,
    pub block_number: i32,
    pub transaction_hash: String,
    pub to: Option<String>,
    #[serde(rename = "from")]
    #[schema(rename = "from")]
    pub from: String,
    pub value: Option<String>,
    pub token_id: Option<String>,
    pub token_address: Option<String>,
    pub transfer_id: String,
    pub token_info: Option<TokenInfoResponse>,
}

/// Parsed transfer ID components.
enum ParsedTransferId {
    /// Token transfer: (tx_hash_bytes, log_index)
    Token(Vec<u8>, i32),
    /// Internal (ether) transfer: (tx_hash_bytes, trace_address)
    Internal(Vec<u8>, String),
}

/// Parse a transfer_id string into its components.
/// Token format:   `e{64 hex chars}{decimal log_index}`
/// Internal format: `i{64 hex chars}{trace_address}` where trace_address is digits optionally separated by commas
fn parse_transfer_id(id: &str) -> Option<ParsedTransferId> {
    if id.len() < 2 {
        return None;
    }
    let prefix = &id[0..1];
    let rest = &id[1..];

    match prefix {
        "e" => {
            // Regex pattern: ^[a-fA-F0-9]{64}\d+$
            if rest.len() < 65 {
                return None;
            }
            let hex_part = &rest[..64];
            let log_index_str = &rest[64..];
            // Validate hex
            if !hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            // Validate log index (non-empty digits)
            if log_index_str.is_empty() || !log_index_str.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let log_index: i32 = log_index_str.parse().ok()?;
            let tx_hash = parse_hex_bytes(hex_part)?;
            Some(ParsedTransferId::Token(tx_hash, log_index))
        }
        "i" => {
            // Regex pattern: ^[a-fA-F0-9]{64}.*$
            // Trace address can be: "", "0", "0,1", "[0]", "[0, 1]" etc.
            if rest.len() < 64 {
                return None;
            }
            let hex_part = &rest[..64];
            let trace_part = &rest[64..];
            // Validate hex
            if !hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            // Validate trace_address: allow digits, commas, brackets, spaces
            if !trace_part.is_empty()
                && !trace_part
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == ',' || c == '[' || c == ']' || c == ' ')
            {
                return None;
            }
            let tx_hash = parse_hex_bytes(hex_part)?;
            Some(ParsedTransferId::Internal(tx_hash, trace_part.to_string()))
        }
        _ => None,
    }
}

/// Parse a hex string (no 0x prefix) into a byte vector.
fn parse_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for chunk in hex.as_bytes().chunks(2) {
        let byte_str = std::str::from_utf8(chunk).ok()?;
        bytes.push(u8::from_str_radix(byte_str, 16).ok()?);
    }
    Some(bytes)
}

#[utoipa::path(
    get,
    path = "/api/v1/transfer/{transfer_id}/",
    tag = "transfers",
    params(
        ("transfer_id" = String, Path, description = "Transfer ID (e{hash}{logIndex} or i{hash}{traceAddr})"),
    ),
    responses(
        (status = 200, description = "Single transfer", body = SingleTransferResponse),
        (status = 400, description = "Invalid transfer_id format"),
        (status = 404, description = "Transfer not found"),
    )
)]
pub async fn get_transfer(
    State(state): State<AppState>,
    Path(transfer_id): Path<String>,
) -> impl IntoResponse {
    let parsed = match parse_transfer_id(&transfer_id) {
        Some(p) => p,
        None => {
            return ApiError::bad_request(format!(
                "Invalid transfer_id format: {transfer_id}"
            ))
            .into_response()
        }
    };

    let repo = TransferRepo { pool: &state.db };
    let token_repo = common::repositories::token::TokenRepo { pool: &state.db };
    let logo_base_uri = Some(state.config.tokens_logo_base_uri.as_str());

    match parsed {
        ParsedTransferId::Token(tx_hash, log_index) => {
            // Try ERC20 first
            match repo.find_erc20_by_tx_and_log(&tx_hash, log_index).await {
                Ok(Some(row)) => {
                    let token_info = load_token_info(&token_repo, &row.address, logo_base_uri).await;
                    let tx_hash_hex: String =
                        row.ethereum_tx_id.iter().map(|b| format!("{b:02x}")).collect();
                    let resp = SingleTransferResponse {
                        transfer_type: "ERC20_TRANSFER".to_string(),
                        execution_date: row.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                        block_number: row.block_number,
                        transaction_hash: format!("0x{tx_hash_hex}"),
                        to: row.to.as_ref().map(|b| to_checksum_hex(b)),
                        from: to_checksum_hex(&row.from_addr),
                        value: Some(row.value.to_plain_string()),
                        token_id: None,
                        token_address: Some(to_checksum_hex(&row.address)),
                        transfer_id: transfer_id.clone(),
                        token_info,
                    };
                    return (StatusCode::OK, Json(resp)).into_response();
                }
                Ok(None) => {} // fall through to try ERC721
                Err(e) => return ApiError::internal(&e.to_string()).into_response(),
            }

            // Try ERC721
            match repo.find_erc721_by_tx_and_log(&tx_hash, log_index).await {
                Ok(Some(row)) => {
                    let token_info = load_token_info(&token_repo, &row.address, logo_base_uri).await;
                    let tx_hash_hex: String =
                        row.ethereum_tx_id.iter().map(|b| format!("{b:02x}")).collect();
                    let resp = SingleTransferResponse {
                        transfer_type: "ERC721_TRANSFER".to_string(),
                        execution_date: row.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                        block_number: row.block_number,
                        transaction_hash: format!("0x{tx_hash_hex}"),
                        to: row.to.as_ref().map(|b| to_checksum_hex(b)),
                        from: to_checksum_hex(&row.from_addr),
                        value: None,
                        token_id: Some(row.token_id.to_plain_string()),
                        token_address: Some(to_checksum_hex(&row.address)),
                        transfer_id: transfer_id.clone(),
                        token_info,
                    };
                    return (StatusCode::OK, Json(resp)).into_response();
                }
                Ok(None) => {
                    return ApiError::not_found("Transfer not found").into_response();
                }
                Err(e) => return ApiError::internal(&e.to_string()).into_response(),
            }
        }
        ParsedTransferId::Internal(tx_hash, trace_address) => {
            match repo.find_ether_by_tx_and_trace(&tx_hash, &trace_address).await {
                Ok(Some(row)) => {
                    let tx_hash_hex: String =
                        row.ethereum_tx_id.iter().map(|b| format!("{b:02x}")).collect();
                    let resp = SingleTransferResponse {
                        transfer_type: "ETHER_TRANSFER".to_string(),
                        execution_date: row.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                        block_number: row.block_number,
                        transaction_hash: format!("0x{tx_hash_hex}"),
                        to: row.to.as_ref().map(|b| to_checksum_hex(b)),
                        from: to_checksum_hex(&row.from_addr),
                        value: Some(row.value.to_plain_string()),
                        token_id: None,
                        token_address: None,
                        transfer_id: transfer_id.clone(),
                        token_info: None,
                    };
                    return (StatusCode::OK, Json(resp)).into_response();
                }
                Ok(None) => {
                    return ApiError::not_found("Transfer not found").into_response();
                }
                Err(e) => return ApiError::internal(&e.to_string()).into_response(),
            }
        }
    }
}

/// Load token info from the tokens_token table for enrichment.
async fn load_token_info(
    token_repo: &common::repositories::token::TokenRepo<'_>,
    token_address: &[u8],
    logo_base_uri: Option<&str>,
) -> Option<TokenInfoResponse> {
    match token_repo.find_by_address(token_address).await {
        Ok(Some(token)) => {
            let logo_uri = token.get_full_logo_uri(logo_base_uri);
            let token_type = if token.decimals.is_some() {
                "ERC20".to_string()
            } else {
                "ERC721".to_string()
            };
            Some(TokenInfoResponse {
                token_type,
                address: to_checksum_hex(token_address),
                name: token.name,
                symbol: token.symbol,
                decimals: token.decimals,
                logo_uri,
                trusted: token.trusted,
            })
        }
        _ => None,
    }
}

// ── Single module transaction by ID ──────────────────────────────────────────

/// Parsed module transaction ID components: (tx_hash_bytes, trace_address)
struct ParsedModuleTxId {
    tx_hash: Vec<u8>,
    trace_address: String,
}

/// Parse a module_transaction_id string.
/// Format: `i{64 hex chars}{trace_address}` (same as internal transfer ID)
fn parse_module_tx_id(id: &str) -> Option<ParsedModuleTxId> {
    if id.len() < 2 || !id.starts_with('i') {
        return None;
    }
    let rest = &id[1..];
    if rest.len() < 64 {
        return None;
    }
    let hex_part = &rest[..64];
    let trace_part = &rest[64..];
    if !hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    // Validate trace_address: allow digits, commas, brackets, spaces
    if !trace_part.is_empty()
        && !trace_part
            .chars()
            .all(|c| c.is_ascii_digit() || c == ',' || c == '[' || c == ']' || c == ' ')
    {
        return None;
    }
    let tx_hash = parse_hex_bytes(hex_part)?;
    Some(ParsedModuleTxId {
        tx_hash,
        trace_address: trace_part.to_string(),
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/module-transaction/{module_transaction_id}/",
    tag = "transactions",
    params(
        ("module_transaction_id" = String, Path, description = "Module transaction ID (i{hash}{traceAddr})"),
    ),
    responses(
        (status = 200, description = "Single module transaction", body = ModuleTransactionResponse),
        (status = 400, description = "Invalid module_transaction_id format"),
        (status = 404, description = "Module transaction not found"),
    )
)]
pub async fn get_module_tx(
    State(state): State<AppState>,
    Path(module_transaction_id): Path<String>,
) -> impl IntoResponse {
    let parsed = match parse_module_tx_id(&module_transaction_id) {
        Some(p) => p,
        None => {
            return ApiError::bad_request(format!(
                "Invalid module_transaction_id format: {module_transaction_id}"
            ))
            .into_response()
        }
    };

    let repo = ModuleTransactionRepo { pool: &state.db };

    match repo
        .find_by_internal_tx(&parsed.tx_hash, &parsed.trace_address)
        .await
    {
        Ok(Some(tx)) => {
            let enrichment_map = fetch_module_tx_enrichment(&state.db, &[tx.internal_tx_id]).await;
            let lookup = enrichment_map.get(&tx.internal_tx_id);
            let resp = build_module_tx_response(&tx, lookup);
            (StatusCode::OK, Json(resp)).into_response()
        }
        Ok(None) => ApiError::not_found("Module transaction not found").into_response(),
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_id_ether_uses_i_prefix() {
        let tx_hash = vec![0xabu8; 32];
        let tid = transfer_id("ETHER_TRANSFER", &tx_hash, None, Some("0"));
        assert!(tid.starts_with('i'));
    }

    #[test]
    fn transfer_id_erc20_uses_e_prefix() {
        let tx_hash = vec![0xabu8; 32];
        let tid = transfer_id("ERC20_TRANSFER", &tx_hash, Some(5), None);
        assert!(tid.starts_with('e'));
        assert!(tid.ends_with('5'));
    }

    #[test]
    fn transfer_response_serializes_camel_case() {
        let resp = TransferResponse {
            transfer_type: "ETHER_TRANSFER".to_string(),
            execution_date: "2024-01-01T00:00:00Z".to_string(),
            block_number: 100,
            transaction_hash: "0xabc".to_string(),
            to: Some("0x0000000000000000000000000000000000000001".to_string()),
            from: "0x0000000000000000000000000000000000000002".to_string(),
            value: Some("1000".to_string()),
            token_id: None,
            token_address: None,
            transfer_id: "iabc123".to_string(),
            token_info: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"executionDate\""));
        assert!(json.contains("\"blockNumber\""));
        assert!(json.contains("\"transactionHash\""));
        assert!(json.contains("\"tokenAddress\""));
        assert!(json.contains("\"transferId\""));
    }

    // ── TransferFilters deserialization tests ─────────────────────────────────

    #[test]
    fn transfer_filters_deserializes_from_json() {
        let json = r#"{"limit":10,"offset":5,"erc20":true,"block_number":100}"#;
        let filters: TransferFilters = serde_json::from_str(json).unwrap();
        assert_eq!(filters.limit, Some(10));
        assert_eq!(filters.offset, Some(5));
        assert_eq!(filters.erc20, Some(true));
        assert_eq!(filters.block_number, Some(100));
    }

    #[test]
    fn transfer_filters_from_addr_uses_underscore_from() {
        let json = r#"{"_from":"0xAAAA000000000000000000000000000000000000"}"#;
        let filters: TransferFilters = serde_json::from_str(json).unwrap();
        assert!(filters.from_addr.is_some());
        assert!(filters.from_addr.unwrap().contains("0xAAAA"));
    }

    #[test]
    fn transfer_filters_has_sql_filters_false_when_only_pagination() {
        let filters = TransferFilters {
            limit: Some(10),
            offset: Some(5),
            ..Default::default()
        };
        assert!(!filters.has_sql_filters());
        assert!(!filters.has_type_filters());
    }

    #[test]
    fn transfer_filters_type_only_not_sql_filter() {
        // Type filters should NOT trigger the slow SQL-filtered path
        let filters = TransferFilters {
            erc20: Some(true),
            ..Default::default()
        };
        assert!(!filters.has_sql_filters());
        assert!(filters.has_type_filters());
    }

    #[test]
    fn transfer_filters_address_is_sql_filter() {
        let filters = TransferFilters {
            from_addr: Some("0xAAAA000000000000000000000000000000000000".to_string()),
            ..Default::default()
        };
        assert!(filters.has_sql_filters());
    }

    #[test]
    fn transfer_filters_to_query_filter_parses_address() {
        let filters = TransferFilters {
            from_addr: Some("0xAAAA000000000000000000000000000000000000".to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert!(qf.from_addr.is_some());
        assert_eq!(qf.from_addr.unwrap().len(), 20);
    }

    #[test]
    fn transfer_filters_to_query_filter_parses_hash() {
        let hash = "0xbbbb000000000000000000000000000000000000000000000000000000000001";
        let filters = TransferFilters {
            transaction_hash: Some(hash.to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert!(qf.transaction_hash.is_some());
        assert_eq!(qf.transaction_hash.unwrap().len(), 32);
    }

    #[test]
    fn transfer_filters_to_query_filter_parses_value() {
        let filters = TransferFilters {
            value: Some("1000000000000000000".to_string()),
            value__gt: Some("500".to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert!(qf.value.is_some());
        assert!(qf.value_gt.is_some());
    }

    #[test]
    fn transfer_filters_to_query_filter_parses_datetime() {
        let filters = TransferFilters {
            execution_date__gte: Some("2024-01-01T00:00:00Z".to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert!(qf.execution_date_gte.is_some());
    }

    #[test]
    fn transfer_filters_invalid_address_becomes_none() {
        let filters = TransferFilters {
            from_addr: Some("invalid_addr".to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert!(qf.from_addr.is_none());
    }

    // ── ModuleTxFilters deserialization tests ─────────────────────────────────

    #[test]
    fn module_tx_filters_deserializes_from_json() {
        let json = r#"{"limit":10,"offset":5,"failed":true,"operation":0}"#;
        let filters: ModuleTxFilters = serde_json::from_str(json).unwrap();
        assert_eq!(filters.limit, Some(10));
        assert_eq!(filters.offset, Some(5));
        assert_eq!(filters.failed, Some(true));
        assert_eq!(filters.operation, Some(0));
    }

    #[test]
    fn module_tx_filters_has_filters_false_when_only_pagination() {
        let filters = ModuleTxFilters {
            limit: Some(10),
            offset: Some(5),
            ..Default::default()
        };
        assert!(!filters.has_filters());
    }

    #[test]
    fn module_tx_filters_has_filters_true_with_ordering() {
        let filters = ModuleTxFilters {
            ordering: Some("created".to_string()),
            ..Default::default()
        };
        assert!(filters.has_filters());
    }

    #[test]
    fn module_tx_filters_to_query_filter_parses_address() {
        let filters = ModuleTxFilters {
            module: Some("0x3333000000000000000000000000000000000000".to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert!(qf.module.is_some());
        assert_eq!(qf.module.unwrap().len(), 20);
    }

    #[test]
    fn module_tx_filters_to_query_filter_ordering_passthrough() {
        let filters = ModuleTxFilters {
            ordering: Some("-created".to_string()),
            ..Default::default()
        };
        let qf = filters.to_query_filter();
        assert_eq!(qf.ordering.as_deref(), Some("-created"));
    }

    // ── Helper function tests ─────────────────────────────────────────────────

    #[test]
    fn parse_filter_address_valid() {
        let result = parse_filter_address("0xAAAA000000000000000000000000000000000000");
        assert!(result.is_some());
        assert_eq!(result.unwrap().len(), 20);
    }

    #[test]
    fn parse_filter_address_invalid() {
        assert!(parse_filter_address("0xinvalid").is_none());
        assert!(parse_filter_address("short").is_none());
    }

    #[test]
    fn parse_filter_hash_valid() {
        let hash = "0xbbbb000000000000000000000000000000000000000000000000000000000001";
        let result = parse_filter_hash(hash);
        assert!(result.is_some());
        assert_eq!(result.unwrap().len(), 32);
    }

    #[test]
    fn parse_filter_hash_invalid_length() {
        assert!(parse_filter_hash("0x1234").is_none());
    }

    #[test]
    fn parse_filter_hash_no_prefix() {
        let hash = "bbbb000000000000000000000000000000000000000000000000000000000001";
        let result = parse_filter_hash(hash);
        assert!(result.is_some());
    }

    #[test]
    fn parse_filter_datetime_rfc3339() {
        let result = parse_filter_datetime("2024-01-01T00:00:00Z");
        assert!(result.is_some());
    }

    #[test]
    fn parse_filter_datetime_without_tz() {
        let result = parse_filter_datetime("2024-01-01T00:00:00");
        assert!(result.is_some());
    }

    #[test]
    fn parse_filter_datetime_with_offset() {
        let result = parse_filter_datetime("2024-01-01T00:00:00+00:00");
        assert!(result.is_some());
    }

    #[test]
    fn parse_filter_datetime_invalid() {
        assert!(parse_filter_datetime("not-a-date").is_none());
    }

    // ── Transfer ID parsing tests ─────────────────────────────────────────────

    #[test]
    fn parse_transfer_id_erc20_valid() {
        let hash_hex = "aa".repeat(32); // 64 hex chars
        let id = format!("e{hash_hex}42");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Token(tx_hash, log_index) => {
                assert_eq!(tx_hash.len(), 32);
                assert_eq!(log_index, 42);
            }
            _ => panic!("expected Token variant"),
        }
    }

    #[test]
    fn parse_transfer_id_erc20_log_index_zero() {
        let hash_hex = "bb".repeat(32);
        let id = format!("e{hash_hex}0");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Token(_, log_index) => assert_eq!(log_index, 0),
            _ => panic!("expected Token variant"),
        }
    }

    #[test]
    fn parse_transfer_id_erc20_missing_log_index() {
        let hash_hex = "aa".repeat(32);
        let id = format!("e{hash_hex}"); // no log index
        assert!(parse_transfer_id(&id).is_none());
    }

    #[test]
    fn parse_transfer_id_ether_valid_simple() {
        let hash_hex = "cc".repeat(32);
        let id = format!("i{hash_hex}0");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Internal(tx_hash, trace) => {
                assert_eq!(tx_hash.len(), 32);
                assert_eq!(trace, "0");
            }
            _ => panic!("expected Internal variant"),
        }
    }

    #[test]
    fn parse_transfer_id_ether_valid_comma_separated() {
        let hash_hex = "dd".repeat(32);
        let id = format!("i{hash_hex}0,1");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Internal(_, trace) => {
                assert_eq!(trace, "0,1");
            }
            _ => panic!("expected Internal variant"),
        }
    }

    #[test]
    fn parse_transfer_id_ether_empty_trace() {
        let hash_hex = "ee".repeat(32);
        let id = format!("i{hash_hex}");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Internal(_, trace) => {
                assert_eq!(trace, "");
            }
            _ => panic!("expected Internal variant"),
        }
    }

    #[test]
    fn parse_transfer_id_invalid_prefix() {
        let hash_hex = "aa".repeat(32);
        let id = format!("x{hash_hex}0");
        assert!(parse_transfer_id(&id).is_none());
    }

    #[test]
    fn parse_transfer_id_too_short() {
        assert!(parse_transfer_id("e").is_none());
        assert!(parse_transfer_id("i").is_none());
        assert!(parse_transfer_id("eaabb").is_none());
    }

    #[test]
    fn parse_transfer_id_invalid_hex() {
        let id = format!("e{}42", "zz".repeat(32));
        assert!(parse_transfer_id(&id).is_none());
    }

    #[test]
    fn parse_transfer_id_ether_with_brackets() {
        let hash_hex = "aa".repeat(32);
        let id = format!("i{hash_hex}[0]");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Internal(_, trace) => {
                assert_eq!(trace, "[0]");
            }
            _ => panic!("expected Internal variant"),
        }
    }

    #[test]
    fn parse_transfer_id_ether_with_bracket_comma() {
        let hash_hex = "aa".repeat(32);
        let id = format!("i{hash_hex}[0, 1]");
        let result = parse_transfer_id(&id);
        assert!(result.is_some());
        match result.unwrap() {
            ParsedTransferId::Internal(_, trace) => {
                assert_eq!(trace, "[0, 1]");
            }
            _ => panic!("expected Internal variant"),
        }
    }

    #[test]
    fn parse_transfer_id_ether_invalid_chars() {
        let hash_hex = "aa".repeat(32);
        let id = format!("i{hash_hex}abc");
        assert!(parse_transfer_id(&id).is_none());
    }

    // ── Module TX ID parsing tests ────────────────────────────────────────────

    #[test]
    fn parse_module_tx_id_valid() {
        let hash_hex = "ff".repeat(32);
        let id = format!("i{hash_hex}0,1");
        let result = parse_module_tx_id(&id);
        assert!(result.is_some());
        let parsed = result.unwrap();
        assert_eq!(parsed.tx_hash.len(), 32);
        assert_eq!(parsed.trace_address, "0,1");
    }

    #[test]
    fn parse_module_tx_id_empty_trace() {
        let hash_hex = "ab".repeat(32);
        let id = format!("i{hash_hex}");
        let result = parse_module_tx_id(&id);
        assert!(result.is_some());
        assert_eq!(result.unwrap().trace_address, "");
    }

    #[test]
    fn parse_module_tx_id_wrong_prefix() {
        let hash_hex = "aa".repeat(32);
        let id = format!("e{hash_hex}0");
        assert!(parse_module_tx_id(&id).is_none());
    }

    #[test]
    fn parse_module_tx_id_too_short() {
        assert!(parse_module_tx_id("i").is_none());
        assert!(parse_module_tx_id("iaabb").is_none());
    }

    #[test]
    fn parse_module_tx_id_invalid_hex() {
        let id = format!("i{}0", "zz".repeat(32));
        assert!(parse_module_tx_id(&id).is_none());
    }
}
