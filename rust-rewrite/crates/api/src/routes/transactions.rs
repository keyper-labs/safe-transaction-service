use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Serialize;

use crate::{
    address::{parse_address, to_checksum_hex},
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    routes::multisig_txs::{build_multisig_response, load_confirmations_required, load_exec_info, MultisigTxResponse},
    state::AppState,
};
use common::repositories::{
    module_transaction::ModuleTransactionRepo,
    multisig_confirmation::MultisigConfirmationRepo,
    multisig_transaction::MultisigTransactionRepo,
    safe_relevant_transaction::SafeRelevantTransactionRepo,
    transfer::TransferRepo,
};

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

fn transfer_row_to_response(
    row: &common::repositories::transfer::TransferRow,
) -> TransferResponse {
    let tx_hash_hex: String = row.ethereum_tx_id.iter().map(|b| format!("{b:02x}")).collect();
    let tid = transfer_id(
        &row.transfer_type,
        &row.ethereum_tx_id,
        row.log_index,
        row.trace_address.as_deref(),
    );
    TransferResponse {
        transfer_type: row.transfer_type.clone(),
        execution_date: row.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        block_number: row.block_number,
        transaction_hash: format!("0x{tx_hash_hex}"),
        to: row.to_addr.as_ref().map(|b| to_checksum_hex(b)),
        from: to_checksum_hex(&row.from_addr),
        value: row.value.as_ref().map(|v| v.to_plain_string()),
        token_id: row.token_id.as_ref().map(|v| v.to_plain_string()),
        token_address: row.token_address.as_ref().map(|b| to_checksum_hex(b)),
        transfer_id: tid,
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
    ),
    responses(
        (status = 200, description = "Paginated transfer list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_transfers(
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

    let repo = TransferRepo { pool: &state.db };
    let (count, rows) = match repo.list_for_safe(&addr_bytes, lo.limit, lo.offset).await {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let results: Vec<TransferResponse> = rows.iter().map(transfer_row_to_response).collect();
    let base_url = format!("/api/v1/safes/{address}/transfers/");
    let page = Page::new(count, results, lo.limit, lo.offset, &base_url);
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
    ),
    responses(
        (status = 200, description = "Paginated incoming transfer list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_incoming_transfers(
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

    let repo = TransferRepo { pool: &state.db };
    let (count, rows) = match repo
        .incoming_for_safe(&addr_bytes, lo.limit, lo.offset)
        .await
    {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let results: Vec<TransferResponse> = rows.iter().map(transfer_row_to_response).collect();
    let base_url = format!("/api/v1/safes/{address}/incoming-transfers/");
    let page = Page::new(count, results, lo.limit, lo.offset, &base_url);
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
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/module-transactions/",
    tag = "transactions",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated module transaction list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_module_txs(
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

    let repo = ModuleTransactionRepo { pool: &state.db };
    let (count, txs) = match repo.list_for_safe(&addr_bytes, lo.limit, lo.offset).await {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let results: Vec<ModuleTransactionResponse> = txs
        .iter()
        .map(|tx| {
            let data_hex = tx.data.as_ref().map(|d| {
                format!(
                    "0x{}",
                    d.iter().map(|b| format!("{b:02x}")).collect::<String>()
                )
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
            }
        })
        .collect();

    let base_url = format!("/api/v1/safes/{address}/module-transactions/");
    let page = Page::new(count, results, lo.limit, lo.offset, &base_url);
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
    let mut module_by_tx: std::collections::HashMap<Vec<u8>, Vec<common::models::module_transaction::ModuleTransaction>> =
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

    // Group transfers by ethereum_tx_id
    let mut transfers_by_tx: std::collections::HashMap<Vec<u8>, Vec<TransferResponse>> =
        std::collections::HashMap::new();
    for row in &all_transfers {
        transfers_by_tx
            .entry(row.ethereum_tx_id.clone())
            .or_default()
            .push(transfer_row_to_response(row));
    }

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
                let conf_required = load_confirmations_required(&state.db, &mtx.safe, &mtx.nonce).await;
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
                results.push(AllTxItem::Module(ModuleTxWithTransfersResponse {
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
                    module_transaction_id: format!("i{tx_hash_hex}"),
                    transfers: item_transfers.clone(),
                    tx_type: "MODULE_TRANSACTION".to_string(),
                }));
            }
            continue;
        }

        // Fallback: plain Ethereum transaction
        let tx_hash_hex: String = item
            .ethereum_tx_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        results.push(AllTxItem::Ethereum(EthereumTxWithTransfersResponse {
            execution_date: item.timestamp.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            from_addr: None,
            to: None,
            data: None,
            tx_hash: Some(format!("0x{tx_hash_hex}")),
            block_number: None,
            transfers: item_transfers,
            tx_type: "ETHEREUM_TRANSACTION".to_string(),
        }));
    }

    let base_url = format!("/api/v1/safes/{address}/all-transactions/");
    let page = Page::new(count, results, limit, offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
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
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"executionDate\""));
        assert!(json.contains("\"blockNumber\""));
        assert!(json.contains("\"transactionHash\""));
        assert!(json.contains("\"tokenAddress\""));
        assert!(json.contains("\"transferId\""));
    }
}
