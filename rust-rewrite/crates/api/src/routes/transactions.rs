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
    state::AppState,
};
use common::repositories::{
    module_transaction::ModuleTransactionRepo, safe_relevant_transaction::SafeRelevantTransactionRepo,
    transfer::TransferRepo,
};

// ── Transfer response ────────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferResponse {
    #[serde(rename = "type")]
    pub transfer_type: String,
    pub execution_date: String,
    pub block_number: i32,
    pub transaction_hash: String,
    pub to: Option<String>,
    #[serde(rename = "from")]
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
        execution_date: row.timestamp.to_rfc3339(),
        block_number: row.block_number,
        transaction_hash: format!("0x{tx_hash_hex}"),
        to: row.to_addr.as_ref().map(|b| to_checksum_hex(b)),
        from: to_checksum_hex(&row.from_addr),
        value: row.value.as_ref().map(|v| v.to_string()),
        token_id: row.token_id.as_ref().map(|v| v.to_string()),
        token_address: row.token_address.as_ref().map(|b| to_checksum_hex(b)),
        transfer_id: tid,
    }
}

// ── Transfer handlers ────────────────────────────────────────────────────────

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

#[derive(Serialize)]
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
                value: tx.value.to_string(),
                data: data_hex,
                operation: tx.operation,
                is_successful: !tx.failed,
                execution_date: tx.created.to_rfc3339(),
                created: tx.created.to_rfc3339(),
                modified: tx.modified.to_rfc3339(),
            }
        })
        .collect();

    let base_url = format!("/api/v1/safes/{address}/module-transactions/");
    let page = Page::new(count, results, lo.limit, lo.offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

// ── All transactions ──────────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllTxItem {
    pub tx_type: String,
    pub execution_date: Option<String>,
    pub transaction_hash: Option<String>,
    pub block_number: Option<i32>,
    pub transfers: Vec<TransferResponse>,
    pub safe: Option<String>,
    pub nonce: Option<u64>,
    pub is_executed: Option<bool>,
    pub module: Option<String>,
    #[serde(rename = "from")]
    pub from_addr: Option<String>,
    pub to: Option<String>,
}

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
    // list_for_safe returns Vec<SafeRelevantTransaction> without count
    let page_items = match srt_repo.list_for_safe(&addr_bytes, limit, offset).await {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // For each SafeRelevantTransaction, load transfers matching the ethereum_tx
    let transfer_repo = TransferRepo { pool: &state.db };
    let mut results = Vec::new();

    for item in &page_items {
        let tx_hash_hex: String = item
            .ethereum_tx_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        // Load all transfers for this safe and filter by matching tx hash
        let all_transfers = transfer_repo
            .list_for_safe(&addr_bytes, 100, 0)
            .await
            .map(|(_, rows)| {
                rows.into_iter()
                    .filter(|r| r.ethereum_tx_id == item.ethereum_tx_id)
                    .map(|ref r| transfer_row_to_response(r))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        results.push(AllTxItem {
            tx_type: "ETHEREUM_TRANSACTION".to_string(),
            execution_date: Some(item.timestamp.to_rfc3339()),
            transaction_hash: Some(format!("0x{tx_hash_hex}")),
            block_number: None,
            transfers: all_transfers,
            safe: Some(to_checksum_hex(&item.safe)),
            nonce: None,
            is_executed: None,
            module: None,
            from_addr: None,
            to: None,
        });
    }

    // Use the number of returned items as a lower-bound count
    // (SafeRelevantTransactionRepo doesn't return a total count)
    let count = if page_items.len() < limit as usize {
        offset + page_items.len() as i64
    } else {
        // There may be more pages; signal that by returning a count larger than offset + limit
        offset + limit + 1
    };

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
