use axum::{
    extract::{Path, Query, RawQuery, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::types::BigDecimal;
use std::str::FromStr;

use crate::{
    address::{parse_address, to_checksum_hex},
    auth::{delete_request_eip712_hash, recover_signer},
    errors::{code_error, ApiError},
    routes::multisig_txs::{
        build_multisig_response, load_confirmations_required, load_exec_info,
        ConfirmationResponse, MultisigTxFilters, MultisigTxResponse,
    },
    routes::transactions::TransferResponse,
    state::AppState,
};
use common::events::SafeEvent;
use common::repositories::{
    multisig_confirmation::MultisigConfirmationRepo,
    multisig_transaction::{MultisigTransactionRepo, MultisigTxQueryFilter, validate_ordering},
};
use common::view_cache::{build_query_key, MULTISIG_TX_CACHE_TAG};

// ── V2 Response types ───────────────────────────────────────────────────────

/// V2 multisig transaction response.
/// Identical to v1 except nonce, baseGas, and safeTxGas are serialized as strings.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MultisigTxResponseV2 {
    pub safe: String,
    pub to: Option<String>,
    pub value: String,
    pub data: Option<String>,
    pub operation: i16,
    pub gas_token: Option<String>,
    pub safe_tx_gas: String,
    pub base_gas: String,
    pub gas_price: String,
    pub refund_receiver: Option<String>,
    pub nonce: String,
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

/// Convert a v1 MultisigTxResponse to v2 by stringifying nonce/baseGas/safeTxGas.
fn v1_to_v2(v1: MultisigTxResponse) -> MultisigTxResponseV2 {
    MultisigTxResponseV2 {
        safe: v1.safe,
        to: v1.to,
        value: v1.value,
        data: v1.data,
        operation: v1.operation,
        gas_token: v1.gas_token,
        safe_tx_gas: v1.safe_tx_gas.to_string(),
        base_gas: v1.base_gas.to_string(),
        gas_price: v1.gas_price,
        refund_receiver: v1.refund_receiver,
        nonce: v1.nonce.to_string(),
        submission_date: v1.submission_date,
        modified: v1.modified,
        execution_date: v1.execution_date,
        block_number: v1.block_number,
        transaction_hash: v1.transaction_hash,
        safe_tx_hash: v1.safe_tx_hash,
        executor: v1.executor,
        proposer: v1.proposer,
        proposed_by_delegate: v1.proposed_by_delegate,
        is_executed: v1.is_executed,
        is_successful: v1.is_successful,
        eth_gas_price: v1.eth_gas_price,
        max_fee_per_gas: v1.max_fee_per_gas,
        max_priority_fee_per_gas: v1.max_priority_fee_per_gas,
        gas_used: v1.gas_used,
        fee: v1.fee,
        origin: v1.origin,
        data_decoded: v1.data_decoded,
        confirmations_required: v1.confirmations_required,
        trusted: v1.trusted,
        signatures: v1.signatures,
        confirmations: v1.confirmations,
    }
}

// ── V2 Paginated response with countUniqueNonce ─────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultisigTxPageV2 {
    pub count: i64,
    pub count_unique_nonce: i64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub results: Vec<MultisigTxResponseV2>,
}

impl MultisigTxPageV2 {
    pub fn new(
        count: i64,
        count_unique_nonce: i64,
        results: Vec<MultisigTxResponseV2>,
        limit: i64,
        offset: i64,
        base_url: &str,
    ) -> Self {
        let next = if offset + limit < count {
            Some(format!(
                "{}?limit={}&offset={}",
                base_url,
                limit,
                offset + limit
            ))
        } else {
            None
        };
        let previous = if offset > 0 {
            let prev_offset = (offset - limit).max(0);
            Some(format!(
                "{}?limit={}&offset={}",
                base_url, limit, prev_offset
            ))
        } else {
            None
        };
        Self {
            count,
            count_unique_nonce,
            next,
            previous,
            results,
        }
    }
}

// ── V2 All-transactions types ───────────────────────────────────────────────

/// Multisig transaction response with transfers and txType for v2 all-transactions endpoint.
/// Uses v2 serialization (nonce/baseGas/safeTxGas as strings).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultisigTxWithTransfersResponseV2 {
    #[serde(flatten)]
    pub inner: MultisigTxResponseV2,
    pub transfers: Vec<TransferResponse>,
    pub tx_type: String,
}

/// Polymorphic response for the v2 all-transactions endpoint.
/// Uses untagged serde so each variant serializes with its own field set.
#[derive(Serialize)]
#[serde(untagged)]
pub enum AllTxItemV2 {
    Multisig(MultisigTxWithTransfersResponseV2),
    Module(crate::routes::transactions::ModuleTxWithTransfersResponse),
    Ethereum(crate::routes::transactions::EthereumTxWithTransfersResponse),
}

// ── Helper: parse filters → MultisigTxQueryFilter ───────────────────────────

fn parse_query_filter(filters: &MultisigTxFilters) -> MultisigTxQueryFilter {
    use crate::routes::multisig_txs::{parse_datetime_pub, parse_hash_pub};

    // Python behavior: trusted=true or default → only trusted; trusted=false → show all
    let trusted_filter = match filters.trusted {
        Some(true) | None => Some(true),
        Some(false) => None,
    };

    let to_bytes = filters
        .to
        .as_deref()
        .and_then(|s| parse_address(s).ok().map(|b| b.to_vec()));
    let tx_hash_bytes = filters
        .transaction_hash
        .as_deref()
        .and_then(parse_hash_pub);
    let safe_tx_hash_bytes = filters.safe_tx_hash.as_deref().and_then(parse_hash_pub);

    let execution_date_gte = filters
        .execution_date__gte
        .as_deref()
        .and_then(parse_datetime_pub);
    let execution_date_lte = filters
        .execution_date__lte
        .as_deref()
        .and_then(parse_datetime_pub);
    let submission_date_gte = filters
        .submission_date__gte
        .as_deref()
        .and_then(parse_datetime_pub);
    let submission_date_lte = filters
        .submission_date__lte
        .as_deref()
        .and_then(parse_datetime_pub);
    let modified_gte = filters.modified__gte.as_deref().and_then(parse_datetime_pub);
    let modified_lte = filters.modified__lte.as_deref().and_then(parse_datetime_pub);

    let value_filter = filters
        .value
        .as_deref()
        .and_then(|s| BigDecimal::from_str(s).ok());
    let value_gt = filters
        .value__gt
        .as_deref()
        .and_then(|s| BigDecimal::from_str(s).ok());
    let value_lt = filters
        .value__lt
        .as_deref()
        .and_then(|s| BigDecimal::from_str(s).ok());

    MultisigTxQueryFilter {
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
        ordering: filters.ordering.clone(),
    }
}

// ── Hex decode helper ───────────────────────────────────────────────────────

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

// ── E-3a: GET /api/v2/safes/{address}/multisig-transactions/ ────────────────

#[utoipa::path(
    get,
    path = "/api/v2/safes/{address}/multisig-transactions/",
    tag = "v2-transactions",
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
        (status = 200, description = "Paginated v2 multisig transaction list with countUniqueNonce", body = Object),
        (status = 400, description = "Invalid ordering field"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_multisig_txs_v2(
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

    // Check view cache (use same tag as v1 — v2 is just a formatting difference,
    // but we prefix the key with "v2:" to avoid collisions).
    let query_key = format!("v2:{}", build_query_key(raw_query.as_deref()));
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

    let query_filter = parse_query_filter(&filters);

    let tx_repo = MultisigTransactionRepo { pool: &state.db };
    let (count, txs) = match tx_repo
        .list_for_safe_filtered(&addr_bytes, &query_filter, limit, offset)
        .await
    {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Count unique nonces (with same filters applied)
    let count_unique_nonce = match tx_repo
        .count_unique_nonce_filtered(&addr_bytes, &query_filter)
        .await
    {
        Ok(c) => c,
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
        let v1_resp = build_multisig_response(
            tx,
            confs,
            exec_info.as_ref(),
            conf_required,
            Some(&state.decoder),
        );
        results.push(v1_to_v2(v1_resp));
    }

    let base_url = format!("/api/v2/safes/{}/multisig-transactions/", address);
    let page = MultisigTxPageV2::new(count, count_unique_nonce, results, limit, offset, &base_url);

    // Store in view cache
    if let Some(ref vc) = state.view_cache {
        if let Ok(json_str) = serde_json::to_string(&page) {
            if let Err(e) = vc.set(MULTISIG_TX_CACHE_TAG, &address, &query_key, &json_str).await {
                tracing::warn!("Failed to set view cache for v2 multisig txs: {e}");
            }
        }
    }

    (StatusCode::OK, Json(page)).into_response()
}

// ── E-3b: GET /api/v2/multisig-transactions/{safe_tx_hash}/ ─────────────────

#[utoipa::path(
    get,
    path = "/api/v2/multisig-transactions/{safe_tx_hash}/",
    tag = "v2-transactions",
    params(
        ("safe_tx_hash" = String, Path, description = "Safe transaction hash"),
    ),
    responses(
        (status = 200, description = "V2 multisig transaction detail", body = MultisigTxResponseV2),
        (status = 404, description = "Transaction not found"),
        (status = 422, description = "Invalid hash"),
    )
)]
pub async fn get_multisig_tx_v2(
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
    let v1_resp = build_multisig_response(
        &tx,
        confs,
        exec_info.as_ref(),
        conf_required,
        Some(&state.decoder),
    );
    let v2_resp = v1_to_v2(v1_resp);
    (StatusCode::OK, Json(v2_resp)).into_response()
}

// ── E-3c: DELETE /api/v2/multisig-transactions/{safe_tx_hash}/ ──────────────

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTxBodyV2 {
    pub signature: String,
}

#[utoipa::path(
    delete,
    path = "/api/v2/multisig-transactions/{safe_tx_hash}/",
    tag = "v2-transactions",
    params(
        ("safe_tx_hash" = String, Path, description = "Safe transaction hash"),
    ),
    request_body = DeleteTxBodyV2,
    responses(
        (status = 204, description = "Transaction deleted"),
        (status = 400, description = "Cannot delete executed transaction or invalid proposer"),
        (status = 403, description = "Signer is not proposer or delegate for proposer"),
        (status = 404, description = "Transaction not found"),
        (status = 422, description = "Invalid input"),
    )
)]
pub async fn delete_multisig_tx_v2(
    State(state): State<AppState>,
    Path(safe_tx_hash): Path<String>,
    body: Option<Json<DeleteTxBodyV2>>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&safe_tx_hash) {
        Some(b) => b,
        None => {
            return code_error(1, "Invalid safe_tx_hash", vec![]).into_response()
        }
    };

    let tx_repo = MultisigTransactionRepo { pool: &state.db };
    let tx = match tx_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(t)) => t,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Cannot delete executed transactions
    if tx.ethereum_tx_id.is_some() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"detail": "Cannot delete executed transaction"})),
        )
            .into_response();
    }

    // Must have a proposer that is not the zero address
    let proposer = match &tx.proposer {
        Some(p) if p.iter().any(|&b| b != 0) => p.clone(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "detail": "Transaction must have a non-null proposer"
                })),
            )
                .into_response()
        }
    };

    // Require signature in body
    let auth = match body {
        Some(Json(b)) => b,
        None => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({"detail": "signature required"})),
            )
                .into_response()
        }
    };

    // Parse signature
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

    // Parse chain_id from config
    let chain_id: u64 = state
        .config
        .chain_id
        .parse()
        .unwrap_or(1);

    // Get the safe address from the tx
    let safe_address = &tx.safe;

    // Try EIP-712 recovery with current TOTP, then previous TOTP
    let mut recovered: Option<[u8; 20]> = None;
    for previous in [false, true] {
        let eip712_hash =
            delete_request_eip712_hash(safe_address, &hash_bytes, chain_id, previous);
        if let Ok(addr) = recover_signer(&eip712_hash, &sig_bytes) {
            recovered = Some(addr);
            break;
        }
    }

    let signer = match recovered {
        Some(addr) => addr,
        None => {
            return code_error(
                22,
                "Signature recovery failed for both current and previous TOTP",
                vec![],
            )
            .into_response()
        }
    };

    // Check: signer must be proposer OR a valid delegate for the proposer
    let signer_is_proposer = signer[..] == proposer[..];

    if !signer_is_proposer {
        // Check if signer is an authorized delegate for the proposer on this Safe.
        // Uses proper delegate validation: scoped to Safe (or global), not expired,
        // and delegator is the proposer.
        let delegate_repo = common::repositories::delegate::DelegateRepo { pool: &state.db };
        let proposer_vec = proposer.to_vec();
        let is_delegate = match delegate_repo
            .is_delegate_for_safe(safe_address, &signer, &[proposer_vec])
            .await
        {
            Ok(v) => v,
            Err(_) => false,
        };

        if !is_delegate {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "detail": "Signer is not the proposer or a delegate for the proposer"
                })),
            )
                .into_response();
        }
    }

    // Delete the transaction
    match tx_repo.delete_by_hash(&hash_bytes).await {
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

// ── E-4: GET /api/v2/safes/{address}/all-transactions/ ──────────────────────

/// Query params for v2 all-transactions. Only ordering by timestamp is allowed.
#[derive(Deserialize, Default)]
pub struct AllTransactionsV2Params {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub ordering: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v2/safes/{address}/all-transactions/",
    tag = "v2-transactions",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit (max 100, default 20)"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
        ("ordering" = Option<String>, Query, description = "Ordering: 'timestamp' or '-timestamp'"),
    ),
    responses(
        (status = 200, description = "Paginated list of all transaction types (v2)", body = Object),
        (status = 400, description = "Invalid ordering"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn all_transactions_v2(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Query(params): Query<AllTransactionsV2Params>,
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

    // Validate ordering: only "timestamp" and "-timestamp" allowed
    if let Some(ref ordering) = params.ordering {
        if ordering != "timestamp" && ordering != "-timestamp" {
            return code_error(
                1,
                "Ordering field is not valid, only [\"timestamp\", \"-timestamp\"] are allowed",
                vec![serde_json::Value::String(ordering.clone())],
            )
            .into_response();
        }
    }

    // SmallPagination: max 100, default 20
    let limit = params.limit.unwrap_or(20).min(100).max(1);
    let offset = params.offset.unwrap_or(0).max(0);

    let srt_repo =
        common::repositories::safe_relevant_transaction::SafeRelevantTransactionRepo {
            pool: &state.db,
        };
    let (count, page_items) = match srt_repo.list_for_safe(&addr_bytes, limit, offset).await {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let tx_ids: Vec<Vec<u8>> = page_items
        .iter()
        .map(|item| item.ethereum_tx_id.clone())
        .collect();

    // Batch-load multisig transactions
    let multisig_repo = MultisigTransactionRepo { pool: &state.db };
    let multisig_txs = multisig_repo
        .find_by_ethereum_tx_ids(&addr_bytes, &tx_ids)
        .await
        .unwrap_or_default();

    let mut multisig_by_tx: std::collections::HashMap<
        Vec<u8>,
        Vec<common::models::multisig_transaction::MultisigTransaction>,
    > = std::collections::HashMap::new();
    for mtx in multisig_txs {
        if let Some(ref etx_id) = mtx.ethereum_tx_id {
            multisig_by_tx.entry(etx_id.clone()).or_default().push(mtx);
        }
    }

    // Batch-load module transactions
    let module_repo = common::repositories::module_transaction::ModuleTransactionRepo {
        pool: &state.db,
    };
    let module_txs = module_repo
        .find_by_ethereum_tx_ids(&addr_bytes, &tx_ids)
        .await
        .unwrap_or_default();

    let internal_tx_ids: Vec<i64> = module_txs.iter().map(|mt| mt.internal_tx_id).collect();
    let itx_to_etx = module_repo
        .get_ethereum_tx_ids_for_internal_txs(&internal_tx_ids)
        .await
        .unwrap_or_default();

    let mut module_by_tx: std::collections::HashMap<
        Vec<u8>,
        Vec<common::models::module_transaction::ModuleTransactionWithTrace>,
    > = std::collections::HashMap::new();
    for mtx in module_txs {
        if let Some(etx_id) = itx_to_etx.get(&mtx.internal_tx_id) {
            module_by_tx
                .entry(etx_id.clone())
                .or_default()
                .push(mtx);
        }
    }

    // Batch-load transfers
    let transfer_repo = common::repositories::transfer::TransferRepo { pool: &state.db };
    let all_transfers = transfer_repo
        .list_by_tx_ids(&tx_ids)
        .await
        .unwrap_or_default();

    let logo_base_uri = Some(state.config.tokens_logo_base_uri.as_str());
    let token_map = crate::routes::transactions::batch_load_token_info(&state.db, &all_transfers, logo_base_uri).await;
    let mut transfers_by_tx: std::collections::HashMap<Vec<u8>, Vec<TransferResponse>> =
        std::collections::HashMap::new();
    for row in &all_transfers {
        let ti = row.token_address.as_ref().and_then(|a| token_map.get(a).cloned());
        transfers_by_tx
            .entry(row.ethereum_tx_id.clone())
            .or_default()
            .push(crate::routes::transactions::transfer_row_to_response_with_token(row, ti));
    }

    // Batch-load EthereumTx rows for populating ETHEREUM_TRANSACTION fields
    let eth_tx_repo = common::repositories::ethereum_tx::EthereumTxRepo { pool: &state.db };
    let eth_txs = eth_tx_repo.find_by_tx_hashes(&tx_ids).await.unwrap_or_default();
    let eth_tx_by_hash: std::collections::HashMap<Vec<u8>, common::models::ethereum_tx::EthereumTx> =
        eth_txs.into_iter().map(|etx| (etx.tx_hash.clone(), etx)).collect();

    let conf_repo = MultisigConfirmationRepo { pool: &state.db };

    let mut results: Vec<AllTxItemV2> = Vec::new();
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
                let conf_required =
                    load_confirmations_required(&state.db, &mtx.safe, &mtx.nonce, &mtx.safe_tx_hash).await;
                let v1_inner = build_multisig_response(
                    &mtx,
                    confs,
                    exec_info.as_ref(),
                    conf_required,
                    Some(&state.decoder),
                );
                let v2_inner = v1_to_v2(v1_inner);
                results.push(AllTxItemV2::Multisig(MultisigTxWithTransfersResponseV2 {
                    inner: v2_inner,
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
                    if d.is_empty() {
                        return None;
                    }
                    state
                        .decoder
                        .get_data_decoded(d, Some(&mtx.to))
                        .and_then(|dd| serde_json::to_value(dd).ok())
                });
                results.push(AllTxItemV2::Module(
                    crate::routes::transactions::ModuleTxWithTransfersResponse {
                        created: mtx.created.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                        execution_date: mtx.created.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                        block_number: None,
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
                    },
                ));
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
        results.push(AllTxItemV2::Ethereum(
            crate::routes::transactions::EthereumTxWithTransfersResponse {
                execution_date: item.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                from_addr: etx.and_then(|e| e._from.as_ref().map(|a| to_checksum_hex(a))),
                to: etx.and_then(|e| e.to.as_ref().map(|a| to_checksum_hex(a))),
                data: etx.and_then(|e| e.data.as_ref().map(|d| format!("0x{}", d.iter().map(|b| format!("{b:02x}")).collect::<String>()))),
                tx_hash: Some(format!("0x{tx_hash_hex}")),
                block_number: etx.and_then(|e| e.block_id),
                transfers: item_transfers,
                tx_type: "ETHEREUM_TRANSACTION".to_string(),
            },
        ));
    }

    let base_url = format!("/api/v2/safes/{address}/all-transactions/");
    let page = crate::pagination::Page::new(count, results, limit, offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::types::BigDecimal;

    #[test]
    fn v2_response_nonce_as_string() {
        let v1 = MultisigTxResponse {
            safe: "0x0000000000000000000000000000000000000000".to_string(),
            to: None,
            value: "0".to_string(),
            data: None,
            operation: 0,
            gas_token: None,
            safe_tx_gas: 21000,
            base_gas: 50000,
            gas_price: "0".to_string(),
            refund_receiver: None,
            nonce: 42,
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
            origin: "{}".to_string(),
            data_decoded: None,
            confirmations_required: None,
            trusted: false,
            signatures: None,
            confirmations: vec![],
        };

        let v2 = v1_to_v2(v1);

        // nonce, baseGas, safeTxGas must be strings
        assert_eq!(v2.nonce, "42");
        assert_eq!(v2.base_gas, "50000");
        assert_eq!(v2.safe_tx_gas, "21000");

        // Serialize and check JSON
        let json = serde_json::to_value(&v2).unwrap();
        assert!(json["nonce"].is_string(), "nonce must be a JSON string");
        assert_eq!(json["nonce"].as_str().unwrap(), "42");
        assert!(json["baseGas"].is_string(), "baseGas must be a JSON string");
        assert_eq!(json["baseGas"].as_str().unwrap(), "50000");
        assert!(
            json["safeTxGas"].is_string(),
            "safeTxGas must be a JSON string"
        );
        assert_eq!(json["safeTxGas"].as_str().unwrap(), "21000");
    }

    #[test]
    fn v2_page_includes_count_unique_nonce() {
        let page = MultisigTxPageV2::new(100, 42, vec![], 20, 0, "/api/v2/test/");
        let json = serde_json::to_value(&page).unwrap();
        assert_eq!(json["count"], 100);
        assert_eq!(json["countUniqueNonce"], 42);
        assert!(json["next"].is_string());
        assert!(json["previous"].is_null());
    }

    #[test]
    fn v2_page_pagination_next_and_previous() {
        let page = MultisigTxPageV2::new(100, 10, vec![], 20, 20, "/api/v2/test/");
        assert!(page.next.is_some());
        assert!(page.previous.is_some());
        assert!(page.next.unwrap().contains("offset=40"));
        assert!(page.previous.unwrap().contains("offset=0"));
    }

    #[test]
    fn v2_page_no_next_on_last_page() {
        let page = MultisigTxPageV2::new(10, 5, vec![], 20, 0, "/api/v2/test/");
        assert!(page.next.is_none());
    }

    #[test]
    fn v2_response_preserves_all_v1_fields() {
        let v1 = MultisigTxResponse {
            safe: "0xABCD000000000000000000000000000000001234".to_string(),
            to: Some("0x1234567890123456789012345678901234567890".to_string()),
            value: "1000000000000000000".to_string(),
            data: Some("0xdeadbeef".to_string()),
            operation: 1,
            gas_token: Some("0x0000000000000000000000000000000000000001".to_string()),
            safe_tx_gas: 100000,
            base_gas: 200000,
            gas_price: "20000000000".to_string(),
            refund_receiver: None,
            nonce: 7,
            submission_date: "2024-06-15T12:00:00Z".to_string(),
            modified: "2024-06-15T13:00:00Z".to_string(),
            execution_date: Some("2024-06-15T14:00:00Z".to_string()),
            block_number: Some(12345),
            transaction_hash: Some("0xabcd".to_string()),
            safe_tx_hash: "0x1111".to_string(),
            executor: Some("0x2222".to_string()),
            proposer: Some("0x3333".to_string()),
            proposed_by_delegate: None,
            is_executed: true,
            is_successful: Some(true),
            eth_gas_price: Some("15000000000".to_string()),
            max_fee_per_gas: None,
            max_priority_fee_per_gas: None,
            gas_used: Some(50000),
            fee: Some("750000000000000".to_string()),
            origin: "{\"url\":\"test\"}".to_string(),
            data_decoded: None,
            confirmations_required: Some(2),
            trusted: true,
            signatures: Some("0xaabb".to_string()),
            confirmations: vec![],
        };

        let v2 = v1_to_v2(v1);

        // Fields that change type
        assert_eq!(v2.nonce, "7");
        assert_eq!(v2.safe_tx_gas, "100000");
        assert_eq!(v2.base_gas, "200000");

        // Fields that stay the same
        assert_eq!(v2.safe, "0xABCD000000000000000000000000000000001234");
        assert_eq!(v2.value, "1000000000000000000");
        assert_eq!(v2.operation, 1);
        assert!(v2.is_executed);
        assert_eq!(v2.is_successful, Some(true));
        assert_eq!(v2.gas_used, Some(50000));
        assert!(v2.trusted);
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
}
