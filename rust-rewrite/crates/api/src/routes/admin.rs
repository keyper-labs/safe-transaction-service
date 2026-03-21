use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};

use crate::address::parse_address;
use crate::errors::ApiError;
use crate::middleware::admin_auth::AdminAuth;
use crate::state::AppState;
use common::repositories::contract::{ContractAbiRepo, ContractRepo};
use common::repositories::indexing::IndexingRepo;
use common::repositories::token::TokenRepo;
use common::types::saturating_i32_from_i64;
use indexer::provider::RpcClient;

// ── Request / Response types ────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertContractBody {
    pub address: String,
    pub name: String,
    pub display_name: String,
    pub abi_id: Option<i32>,
    #[serde(default)]
    pub trusted_for_delegate_call: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateContractBody {
    pub name: Option<String>,
    pub display_name: Option<String>,
    pub abi_id: Option<Option<i32>>,
    pub trusted_for_delegate_call: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAbiBody {
    pub description: String,
    pub relevance: i16,
    pub abi: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAbiBody {
    pub description: Option<String>,
    pub relevance: Option<i16>,
    pub abi: Option<serde_json::Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedAbiResponse {
    pub id: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTokenBody {
    pub trusted: Option<bool>,
    pub spam: Option<bool>,
    pub events_bugged: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReindexBody {
    pub from_block: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReprocessBody {
    #[serde(default)]
    pub addresses: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillBody {
    pub batch_size: Option<usize>,
    pub from_block: Option<i64>,
    #[serde(default)]
    pub addresses: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckIndexProblemsBody {
    #[serde(default)]
    pub fix: bool,
    pub batch_size: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatusResponse {
    pub indexing: IndexingStatusJson,
    pub table_counts: TableCounts,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexingStatusJson {
    pub current_block_number: Option<i64>,
    pub erc20_block_number: Option<i64>,
    pub erc20_synced: bool,
    pub master_copies_block_number: Option<i64>,
    pub master_copies_synced: bool,
    pub synced: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCounts {
    pub safe_contracts: i64,
    pub multisig_transactions: i64,
    pub contracts: i64,
    pub contract_abis: i64,
    pub tokens: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsResponse {
    pub indexing: IndexingStatusJson,
    pub table_counts: TableCounts,
    pub config: ConfigSummary,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSummary {
    pub chain_id: String,
    pub eth_l2_network: bool,
    pub eth_reorg_blocks: u64,
    pub eth_events_block_process_limit: u64,
    pub eth_erc20_block_process_limit: u64,
    pub worker_shard_id: u64,
    pub total_shards: u64,
    pub debug: bool,
}

// ── Router ──────────────────────────────────────────────────────────────────

pub fn admin_router() -> Router<AppState> {
    Router::new()
        // Contract CRUD
        .route("/contracts", post(upsert_contract))
        .route("/contracts/{address}", put(update_contract))
        .route("/contracts/{address}", delete(delete_contract))
        // Contract ABI CRUD
        .route("/contract-abis", get(list_abis).post(create_abi))
        .route("/contract-abis/{id}", put(update_abi))
        .route("/contract-abis/{id}", delete(delete_abi))
        // Token management
        .route("/tokens", post(create_token))
        .route("/tokens/{address}", put(update_token))
        // Job control
        .route("/jobs", get(job_status))
        .route("/jobs/reindex-safe-events", post(reindex_safe_events))
        .route("/jobs/reindex-erc20", post(reindex_erc20))
        .route("/jobs/reprocess-safes", post(reprocess_safes))
        .route("/jobs/backfill-ethereum-tx", post(backfill_ethereum_tx))
        .route("/jobs/check-chainid", post(check_chainid))
        .route("/jobs/check-index-problems", post(check_index_problems))
        .route("/jobs/setup-status", get(setup_status))
        // Diagnostics
        .route("/diagnostics", get(diagnostics))
        .route("/indexers", get(indexers_detail))
        .route("/worker", get(worker_status))
        .route("/errors", get(recent_errors))
        .route("/rpc-health", get(rpc_health))
        // Database stats
        .route("/db-stats", get(db_stats))
        // Safe lookup
        .route("/safe/{address}", get(safe_lookup))
}

// ── Contract handlers ───────────────────────────────────────────────────────

async fn upsert_contract(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<UpsertContractBody>,
) -> impl IntoResponse {
    let address = match parse_address(&body.address) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    let repo = ContractRepo { pool: &state.db };
    match repo
        .upsert(
            &address,
            &body.name,
            &body.display_name,
            body.abi_id,
            body.trusted_for_delegate_call,
        )
        .await
    {
        Ok(()) => StatusCode::CREATED.into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn update_contract(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Path(addr): Path<String>,
    Json(body): Json<UpdateContractBody>,
) -> impl IntoResponse {
    let address = match parse_address(&addr) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    let repo = ContractRepo { pool: &state.db };
    match repo
        .update(
            &address,
            body.name.as_deref(),
            body.display_name.as_deref(),
            body.abi_id,
            body.trusted_for_delegate_call,
        )
        .await
    {
        Ok(rows) if rows == 0 => ApiError::not_found("Contract not found").into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn delete_contract(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Path(addr): Path<String>,
) -> impl IntoResponse {
    let address = match parse_address(&addr) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    let repo = ContractRepo { pool: &state.db };
    match repo.delete(&address).await {
        Ok(rows) if rows == 0 => ApiError::not_found("Contract not found").into_response(),
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

// ── ABI handlers ────────────────────────────────────────────────────────────

async fn list_abis(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let repo = ContractAbiRepo { pool: &state.db };
    match repo.all_ordered_by_relevance().await {
        Ok(abis) => {
            let items: Vec<serde_json::Value> = abis
                .iter()
                .map(|a| {
                    serde_json::json!({
                        "id": a.id,
                        "description": a.description,
                        "relevance": a.relevance,
                        "abi": a.abi,
                    })
                })
                .collect();
            Json(items).into_response()
        }
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn create_abi(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<CreateAbiBody>,
) -> impl IntoResponse {
    let repo = ContractAbiRepo { pool: &state.db };
    match repo.insert(&body.description, body.relevance, &body.abi).await {
        Ok(id) => (StatusCode::CREATED, Json(CreatedAbiResponse { id })).into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn update_abi(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i32>,
    Json(body): Json<UpdateAbiBody>,
) -> impl IntoResponse {
    let repo = ContractAbiRepo { pool: &state.db };
    match repo
        .update(
            id,
            body.description.as_deref(),
            body.relevance,
            body.abi.as_ref(),
        )
        .await
    {
        Ok(rows) if rows == 0 => ApiError::not_found("Contract ABI not found").into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn delete_abi(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> impl IntoResponse {
    let repo = ContractAbiRepo { pool: &state.db };
    match repo.delete(id).await {
        Ok(rows) if rows == 0 => ApiError::not_found("Contract ABI not found").into_response(),
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

// ── Token handlers ──────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateTokenBody {
    address: String,
    name: String,
    symbol: String,
    decimals: Option<i32>,
    logo_uri: Option<String>,
    trusted: Option<bool>,
    spam: Option<bool>,
}

async fn create_token(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<CreateTokenBody>,
) -> impl IntoResponse {
    let address = match parse_address(&body.address) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    let repo = TokenRepo { pool: &state.db };
    match repo
        .upsert(
            &address,
            &body.name,
            &body.symbol,
            body.decimals,
            body.logo_uri.as_deref(),
        )
        .await
    {
        Ok(_) => {
            // If trusted/spam flags provided, update them too
            if body.trusted.is_some() || body.spam.is_some() {
                let _ = repo
                    .update_flags(&address, body.trusted, body.spam, None)
                    .await;
            }
            StatusCode::CREATED.into_response()
        }
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn update_token(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Path(addr): Path<String>,
    Json(body): Json<UpdateTokenBody>,
) -> impl IntoResponse {
    let address = match parse_address(&addr) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    let repo = TokenRepo { pool: &state.db };
    match repo
        .update_flags(&address, body.trusted, body.spam, body.events_bugged)
        .await
    {
        Ok(rows) if rows == 0 => ApiError::not_found("Token not found").into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

// ── Job control handlers ────────────────────────────────────────────────────

async fn job_status(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let indexing_repo = IndexingRepo { pool: &state.db };
    let status = match indexing_repo
        .get_status(state.config.eth_reorg_blocks)
        .await
    {
        Ok(s) => s,
        Err(e) => return ApiError::internal(e.to_string()).into_response(),
    };

    let counts = match get_table_counts(&state.db).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(e.to_string()).into_response(),
    };

    Json(JobStatusResponse {
        indexing: IndexingStatusJson {
            current_block_number: status.current_block_number,
            erc20_block_number: status.erc20_block_number,
            erc20_synced: status.erc20_synced,
            master_copies_block_number: status.master_copies_block_number,
            master_copies_synced: status.master_copies_synced,
            synced: status.synced,
        },
        table_counts: counts,
    })
    .into_response()
}

async fn reindex_safe_events(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<ReindexBody>,
) -> impl IntoResponse {
    // indexing_type=1 is safe events
    match sqlx::query("UPDATE history_indexingstatus SET block_number = $1 WHERE indexing_type = 1")
        .bind(saturating_i32_from_i64(body.from_block))
        .execute(state.db.as_ref())
        .await
    {
        Ok(result) => {
            let msg = format!(
                "Reset safe events indexing to block {}. {} rows updated.",
                body.from_block,
                result.rows_affected()
            );
            (StatusCode::OK, Json(serde_json::json!({ "detail": msg }))).into_response()
        }
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn reindex_erc20(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<ReindexBody>,
) -> impl IntoResponse {
    // indexing_type=0 is ERC20
    match sqlx::query("UPDATE history_indexingstatus SET block_number = $1 WHERE indexing_type = 0")
        .bind(saturating_i32_from_i64(body.from_block))
        .execute(state.db.as_ref())
        .await
    {
        Ok(result) => {
            let msg = format!(
                "Reset ERC20 indexing to block {}. {} rows updated.",
                body.from_block,
                result.rows_affected()
            );
            (StatusCode::OK, Json(serde_json::json!({ "detail": msg }))).into_response()
        }
        Err(e) => ApiError::internal(e.to_string()).into_response(),
    }
}

async fn reprocess_safes(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<ReprocessBody>,
) -> impl IntoResponse {
    let pool = state.db.as_ref();

    if body.addresses.is_empty() {
        // Global reprocess: clear all safe status and mark decoded txs as unprocessed
        let mut tx = match pool.begin().await {
            Ok(tx) => tx,
            Err(e) => return ApiError::internal(e.to_string()).into_response(),
        };

        let queries = [
            "DELETE FROM history_safelaststatus",
            "DELETE FROM history_safestatus",
            "UPDATE history_internaltxdecoded SET processed = false",
        ];

        for sql in &queries {
            if let Err(e) = sqlx::query(sql).execute(&mut *tx).await {
                return ApiError::internal(e.to_string()).into_response();
            }
        }

        match tx.commit().await {
            Ok(()) => {
                let msg = "Global reprocess: cleared all SafeStatus/SafeLastStatus, marked decoded txs as unprocessed.";
                (StatusCode::OK, Json(serde_json::json!({ "detail": msg }))).into_response()
            }
            Err(e) => ApiError::internal(e.to_string()).into_response(),
        }
    } else {
        // Per-address reprocess
        let mut total_deleted = 0u64;
        for addr_str in &body.addresses {
            let address = match parse_address(addr_str) {
                Ok(a) => a,
                Err(e) => return e.into_response(),
            };

            let mut tx = match pool.begin().await {
                Ok(tx) => tx,
                Err(e) => return ApiError::internal(e.to_string()).into_response(),
            };

            // Delete SafeLastStatus for this address
            if let Err(e) = sqlx::query("DELETE FROM history_safelaststatus WHERE address = $1")
                .bind(address.as_slice())
                .execute(&mut *tx)
                .await
            {
                return ApiError::internal(e.to_string()).into_response();
            }

            // Delete SafeStatus for this address
            let result =
                match sqlx::query("DELETE FROM history_safestatus WHERE address = $1")
                    .bind(address.as_slice())
                    .execute(&mut *tx)
                    .await
                {
                    Ok(r) => r,
                    Err(e) => return ApiError::internal(e.to_string()).into_response(),
                };
            total_deleted += result.rows_affected();

            // Mark decoded txs as unprocessed for this address
            if let Err(e) = sqlx::query(
                r#"
                UPDATE history_internaltxdecoded SET processed = false
                WHERE internal_tx_id IN (
                    SELECT id FROM history_internaltx
                    WHERE _from = $1 OR "to" = $1
                )
                "#,
            )
            .bind(address.as_slice())
            .execute(&mut *tx)
            .await
            {
                return ApiError::internal(e.to_string()).into_response();
            }

            if let Err(e) = tx.commit().await {
                return ApiError::internal(e.to_string()).into_response();
            }
        }

        let msg = format!(
            "Reprocessed {} address(es). {} SafeStatus rows deleted.",
            body.addresses.len(),
            total_deleted
        );
        (StatusCode::OK, Json(serde_json::json!({ "detail": msg }))).into_response()
    }
}

// ── Backfill / Check / Setup handlers ────────────────────────────────────────

async fn backfill_ethereum_tx(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<BackfillBody>,
) -> impl IntoResponse {
    // Build the WHERE clause dynamically based on optional filters
    let mut conditions = vec![
        r#"(_from = '\x0000000000000000000000000000000000000000' OR "to" IS NULL)"#.to_string(),
    ];

    if let Some(from_block) = body.from_block {
        conditions.push(format!(
            "block_id IN (SELECT number FROM history_ethereumblock WHERE number >= {})",
            from_block
        ));
    }

    if !body.addresses.is_empty() {
        let placeholders: Vec<String> = body
            .addresses
            .iter()
            .filter_map(|a| {
                let hex = a.strip_prefix("0x").unwrap_or(a);
                hex::decode(hex).ok().map(|b| format!("'\\x{}'", hex::encode(b)))
            })
            .collect();

        if !placeholders.is_empty() {
            conditions.push(format!(
                "tx_hash IN (SELECT ethereum_tx_id FROM history_multisigtransaction WHERE safe IN ({}))",
                placeholders.join(", ")
            ));
        }
    }

    let where_clause = conditions.join(" AND ");
    let count_sql = format!(
        "SELECT COUNT(*) FROM history_ethereumtx WHERE {}",
        where_clause
    );

    let (count,): (i64,) = sqlx::query_as(&count_sql)
        .fetch_one(state.db.as_ref())
        .await
        .unwrap_or((0,));

    let batch_size = body.batch_size.unwrap_or(200);
    let msg = format!(
        "Found {} stub transactions to backfill (batch_size={}). Run `worker --backfill-ethereum-tx` to process.",
        count, batch_size
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({ "detail": msg, "stubCount": count, "batchSize": batch_size })),
    )
        .into_response()
}

async fn check_chainid(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let config_chain_id = &state.config.chain_id;

    // The history_chain table stores chain_id as bigint (i64)
    let db_chain: Option<(i64,)> = sqlx::query_as("SELECT chain_id FROM history_chain LIMIT 1")
        .fetch_optional(state.db.as_ref())
        .await
        .unwrap_or(None);

    let db_chain_str = db_chain.map(|(id,)| id.to_string());
    let matches = db_chain_str
        .as_ref()
        .map(|id| id == config_chain_id)
        .unwrap_or(false);

    let detail = if matches {
        format!("Chain ID {} matches", config_chain_id)
    } else if db_chain_str.is_none() {
        format!(
            "No chain ID in database yet. Config: {}",
            config_chain_id
        )
    } else {
        format!(
            "MISMATCH: config={}, db={}",
            config_chain_id,
            db_chain_str.as_deref().unwrap_or("?")
        )
    };

    Json(serde_json::json!({
        "configChainId": config_chain_id,
        "dbChainId": db_chain_str,
        "matches": matches,
        "detail": detail,
    }))
    .into_response()
}

async fn check_index_problems(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Json(body): Json<CheckIndexProblemsBody>,
) -> impl IntoResponse {
    let pool = state.db.as_ref();

    let (total_safes,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM history_safecontract")
        .fetch_one(pool)
        .await
        .unwrap_or((0,));

    let (safes_with_status,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM history_safelaststatus")
            .fetch_one(pool)
            .await
            .unwrap_or((0,));

    let safes_without_status = total_safes - safes_with_status;

    // In L2 mode, only Safes with nonce > 0 are checked
    let (safes_with_nonzero_nonce,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_safelaststatus WHERE nonce > 0",
    )
    .fetch_one(pool)
    .await
    .unwrap_or((0,));

    let batch_size = body.batch_size.unwrap_or(500);
    let fix_mode = body.fix;

    let detail = format!(
        "{} Safes total, {} with status ({} with nonce > 0), {} without status. \
         fix={}, batch_size={}. \
         Run `worker --check-index-problems{}` for full nonce verification.",
        total_safes,
        safes_with_status,
        safes_with_nonzero_nonce,
        safes_without_status,
        fix_mode,
        batch_size,
        if fix_mode { " --fix" } else { "" }
    );

    Json(serde_json::json!({
        "totalSafes": total_safes,
        "safesWithStatus": safes_with_status,
        "safesWithNonzeroNonce": safes_with_nonzero_nonce,
        "safesWithoutStatus": safes_without_status,
        "fix": fix_mode,
        "batchSize": batch_size,
        "detail": detail,
    }))
    .into_response()
}

async fn setup_status(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let pool = state.db.as_ref();

    let (mc_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM history_safemastercopy")
        .fetch_one(pool)
        .await
        .unwrap_or((0,));

    let (pf_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM history_proxyfactory")
        .fetch_one(pool)
        .await
        .unwrap_or((0,));

    let (cursor_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM history_indexingstatus")
        .fetch_one(pool)
        .await
        .unwrap_or((0,));

    // Check if history_chain has been initialized
    let (chain_initialized,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM history_chain")
        .fetch_one(pool)
        .await
        .unwrap_or((0,));

    let detail = format!(
        "{} master copies, {} proxy factories, {} indexing cursors seeded. Chain initialized: {}. \
         Run `worker --setup-service` to reseed.",
        mc_count,
        pf_count,
        cursor_count,
        chain_initialized > 0
    );

    Json(serde_json::json!({
        "masterCopies": mc_count,
        "proxyFactories": pf_count,
        "indexingCursors": cursor_count,
        "chainInitialized": chain_initialized > 0,
        "detail": detail,
    }))
    .into_response()
}

// ── Diagnostics handler ─────────────────────────────────────────────────────

async fn diagnostics(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let indexing_repo = IndexingRepo { pool: &state.db };
    let status = match indexing_repo
        .get_status(state.config.eth_reorg_blocks)
        .await
    {
        Ok(s) => s,
        Err(e) => return ApiError::internal(e.to_string()).into_response(),
    };

    let counts = match get_table_counts(&state.db).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(e.to_string()).into_response(),
    };

    Json(DiagnosticsResponse {
        indexing: IndexingStatusJson {
            current_block_number: status.current_block_number,
            erc20_block_number: status.erc20_block_number,
            erc20_synced: status.erc20_synced,
            master_copies_block_number: status.master_copies_block_number,
            master_copies_synced: status.master_copies_synced,
            synced: status.synced,
        },
        table_counts: counts,
        config: ConfigSummary {
            chain_id: state.config.chain_id.clone(),
            eth_l2_network: state.config.eth_l2_network,
            eth_reorg_blocks: state.config.eth_reorg_blocks,
            eth_events_block_process_limit: state.config.eth_events_block_process_limit,
            eth_erc20_block_process_limit: state.config.eth_erc20_block_process_limit,
            worker_shard_id: state.config.worker_shard_id,
            total_shards: state.config.total_shards,
            debug: state.config.debug,
        },
    })
    .into_response()
}

// ── Worker status handler (reads heartbeat from Redis) ──────────────────────

async fn worker_status(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let redis_url = &state.config.redis_url;
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => return ApiError::internal(format!("Redis connection failed: {e}")).into_response(),
    };
    let mut conn = match client.get_multiplexed_async_connection().await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(format!("Redis connection failed: {e}")).into_response(),
    };

    // Read all worker:job:* keys
    let job_keys: Vec<String> = redis::cmd("KEYS")
        .arg("worker:job:*")
        .query_async(&mut conn)
        .await
        .unwrap_or_default();

    let mut jobs: Vec<serde_json::Value> = Vec::new();
    for key in &job_keys {
        let value: Option<String> = redis::cmd("GET")
            .arg(key)
            .query_async(&mut conn)
            .await
            .unwrap_or(None);
        if let Some(v) = value {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&v) {
                jobs.push(parsed);
            }
        }
    }

    // Sort by job_name for stable ordering
    jobs.sort_by(|a, b| {
        let a_name = a.get("jobName").and_then(|v| v.as_str()).unwrap_or("").replace('_', " ");
        let b_name = b.get("jobName").and_then(|v| v.as_str()).unwrap_or("").replace('_', " ");
        a_name.cmp(&b_name)
    });

    // Read worker heartbeats
    let heartbeat_keys: Vec<String> = redis::cmd("KEYS")
        .arg("worker:heartbeat:*")
        .query_async(&mut conn)
        .await
        .unwrap_or_default();

    let mut heartbeats: Vec<serde_json::Value> = Vec::new();
    for key in &heartbeat_keys {
        let value: Option<String> = redis::cmd("GET")
            .arg(key)
            .query_async(&mut conn)
            .await
            .unwrap_or(None);
        let shard_id = key.strip_prefix("worker:heartbeat:").unwrap_or("?");
        heartbeats.push(serde_json::json!({
            "shardId": shard_id,
            "lastSeen": value,
            "alive": value.is_some(),
        }));
    }

    // Read adaptive batch limits from Redis
    let limit_keys: Vec<String> = redis::cmd("KEYS")
        .arg("indexer:adaptive_limit:*")
        .query_async(&mut conn)
        .await
        .unwrap_or_default();

    let mut adaptive_limits: Vec<serde_json::Value> = Vec::new();
    for key in &limit_keys {
        let value: Option<String> = redis::cmd("GET")
            .arg(key)
            .query_async(&mut conn)
            .await
            .unwrap_or(None);
        let indexer_name = key.strip_prefix("indexer:adaptive_limit:").unwrap_or("?");
        adaptive_limits.push(serde_json::json!({
            "indexer": indexer_name,
            "currentLimit": value.and_then(|v| v.parse::<u64>().ok()),
        }));
    }

    // Static schedule of all registered jobs (matches worker.rs build_monitor)
    let schedule = serde_json::json!([
        { "jobName": "index_safe_events", "schedule": "5s loop", "queue": "indexing", "type": "tokio::spawn" },
        { "jobName": "index_erc20_events", "schedule": "5s loop", "queue": "indexing", "type": "tokio::spawn" },
        { "jobName": "index_new_proxies", "schedule": "5s loop", "queue": "indexing", "type": "tokio::spawn" },
        { "jobName": "index_internal_txs", "schedule": "5s loop (L1 only)", "queue": "indexing", "type": "tokio::spawn" },
        { "jobName": "check_reorgs", "schedule": "every 60s", "queue": "indexing", "type": "cron" },
        { "jobName": "check_sync_status", "schedule": "every 10min", "queue": "indexing", "type": "cron" },
        { "jobName": "reindex_mastercopies_last_hours", "schedule": "every 2h at :00", "queue": "indexing", "type": "cron" },
        { "jobName": "reindex_erc20_last_hours", "schedule": "every 2h at :30", "queue": "indexing", "type": "cron" },
        { "jobName": "process_decoded_txs", "schedule": "every 10s", "queue": "processing", "type": "cron" },
        { "jobName": "remove_not_trusted_txs", "schedule": "hourly", "queue": "cleanup", "type": "cron" },
        { "jobName": "delete_expired_delegates", "schedule": "hourly", "queue": "cleanup", "type": "cron" },
        { "jobName": "update_token_info_from_list", "schedule": "daily midnight", "queue": "tokens", "type": "cron" },
        { "jobName": "fix_pool_tokens", "schedule": "hourly", "queue": "tokens", "type": "cron" },
        { "jobName": "retry_get_metadata", "schedule": "hourly", "queue": "tokens", "type": "cron" },
        { "jobName": "discover_tokens_from_transfers", "schedule": "every 10min", "queue": "tokens", "type": "cron" },
        { "jobName": "transactions_per_safe_app", "schedule": "weekly (Sunday)", "queue": "analytics", "type": "cron" },
    ]);

    Json(serde_json::json!({
        "schedule": schedule,
        "jobs": jobs,
        "heartbeats": heartbeats,
        "adaptiveLimits": adaptive_limits,
    }))
    .into_response()
}

// ── Recent errors handler ────────────────────────────────────────────────────

async fn recent_errors(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let redis_url = &state.config.redis_url;
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => return ApiError::internal(format!("Redis: {e}")).into_response(),
    };
    let mut conn = match client.get_multiplexed_async_connection().await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(format!("Redis: {e}")).into_response(),
    };

    // Read last 50 errors from the list
    let errors: Vec<String> = redis::cmd("LRANGE")
        .arg("worker:errors")
        .arg(0i64)
        .arg(49i64)
        .query_async(&mut conn)
        .await
        .unwrap_or_default();

    let parsed: Vec<serde_json::Value> = errors
        .iter()
        .filter_map(|e| serde_json::from_str(e).ok())
        .collect();

    Json(serde_json::json!({
        "count": parsed.len(),
        "errors": parsed,
    }))
    .into_response()
}

// ── RPC health handler ──────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcEndpointHealth {
    pub url: String,
    pub block_number: Option<u64>,
    pub latency_ms: u64,
    pub chain_id: Option<u64>,
    pub client_version: Option<String>,
    pub error: Option<String>,
    pub healthy: bool,
}

/// Mask an RPC URL to only show the domain part, hiding API keys.
/// E.g. `https://<subdomain>.sonic-mainnet.quiknode.pro/<api-key>`
/// becomes `quiknode.pro`.
fn mask_rpc_url(url: &str) -> String {
    // Try to parse host from URL
    if let Some(start) = url.find("://") {
        let after_scheme = &url[start + 3..];
        let host = after_scheme.split('/').next().unwrap_or(after_scheme);
        // Strip port if present
        let host = host.split(':').next().unwrap_or(host);
        // Extract registrable domain (last two parts)
        let parts: Vec<&str> = host.split('.').collect();
        if parts.len() >= 2 {
            return parts[parts.len() - 2..].join(".");
        }
        return host.to_string();
    }
    "unknown".to_string()
}

async fn rpc_health(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let rpc_url = match state.config.ethereum_node_url.as_deref() {
        Some(url) if !url.is_empty() => url.to_string(),
        _ => {
            return Json(serde_json::json!({
                "endpoints": [],
                "error": "No Ethereum node URL configured"
            }))
            .into_response();
        }
    };

    let urls: Vec<&str> = rpc_url.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();

    let mut handles = Vec::with_capacity(urls.len());
    for url in &urls {
        let url_owned = url.to_string();
        handles.push(tokio::spawn(async move {
            let client = RpcClient::new(&url_owned);
            let masked = mask_rpc_url(&url_owned);
            let start = std::time::Instant::now();

            // Call block_number (also serves as latency measurement)
            let block_result = client.block_number().await;
            let latency = start.elapsed().as_millis() as u64;

            // Call chain_id and client_version concurrently
            let (chain_id_result, version_result) =
                tokio::join!(client.chain_id(), client.client_version());

            match block_result {
                Ok(block_number) => RpcEndpointHealth {
                    url: masked,
                    block_number: Some(block_number),
                    latency_ms: latency,
                    chain_id: chain_id_result.ok(),
                    client_version: version_result.ok(),
                    error: None,
                    healthy: true,
                },
                Err(e) => RpcEndpointHealth {
                    url: masked,
                    block_number: None,
                    latency_ms: latency,
                    chain_id: chain_id_result.ok(),
                    client_version: version_result.ok(),
                    error: Some(e.to_string()),
                    healthy: false,
                },
            }
        }));
    }

    let mut endpoints = Vec::with_capacity(handles.len());
    for handle in handles {
        match handle.await {
            Ok(health) => endpoints.push(health),
            Err(e) => endpoints.push(RpcEndpointHealth {
                url: "unknown".to_string(),
                block_number: None,
                latency_ms: 0,
                chain_id: None,
                client_version: None,
                error: Some(format!("Task failed: {e}")),
                healthy: false,
            }),
        }
    }

    Json(serde_json::json!({ "endpoints": endpoints })).into_response()
}

// ── Indexers detail handler ──────────────────────────────────────────────────

async fn indexers_detail(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let pool = state.db.as_ref();

    // Indexing status cursors (type 0=ERC20, 1=SafeEvents)
    // Cast indexing_type from smallint to int to match Rust i32
    let indexing_rows: Vec<(i32, i64, i32)> = sqlx::query_as(
        "SELECT indexing_type::int, block_number::bigint, shard_id FROM history_indexingstatus ORDER BY indexing_type, shard_id"
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    // ProxyFactory scan progress
    let proxy_factories: Vec<(String, i32, Option<i32>)> = sqlx::query_as(
        "SELECT encode(address,'hex'), initial_block_number, tx_block_number FROM history_proxyfactory ORDER BY initial_block_number"
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    // Master copy scan progress
    let master_copies: Vec<(String, String, bool, i32, Option<i32>)> = sqlx::query_as(
        "SELECT encode(address,'hex'), version, l2, initial_block_number, tx_block_number FROM history_safemastercopy ORDER BY version"
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    // Chain head + block stats
    let (chain_head,): (Option<i64>,) = sqlx::query_as(
        "SELECT MAX(number::bigint) FROM history_ethereumblock"
    )
    .fetch_one(pool)
    .await
    .unwrap_or((None,));

    let (total_blocks,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_ethereumblock"
    )
    .fetch_one(pool)
    .await
    .unwrap_or((0,));

    // Reorg stats: unconfirmed blocks
    let (unconfirmed_blocks,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_ethereumblock WHERE confirmed = false"
    )
    .fetch_one(pool)
    .await
    .unwrap_or((0,));

    let (confirmed_blocks,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_ethereumblock WHERE confirmed = true"
    )
    .fetch_one(pool)
    .await
    .unwrap_or((0,));

    // Earliest unconfirmed block (reorg frontier)
    let (earliest_unconfirmed,): (Option<i64>,) = sqlx::query_as(
        "SELECT MIN(number::bigint) FROM history_ethereumblock WHERE confirmed = false"
    )
    .fetch_one(pool)
    .await
    .unwrap_or((None,));

    // Build response
    let cursors: Vec<serde_json::Value> = indexing_rows
        .iter()
        .map(|(itype, block, shard)| {
            let name = match itype {
                0 => "ERC20",
                1 => "SafeEvents",
                _ => "Unknown",
            };
            serde_json::json!({
                "name": name,
                "indexingType": itype,
                "blockNumber": block,
                "shardId": shard,
                "behind": chain_head.map(|h| h - block).unwrap_or(0),
            })
        })
        .collect();

    let factories: Vec<serde_json::Value> = proxy_factories
        .iter()
        .map(|(addr, initial, current)| {
            serde_json::json!({
                "address": format!("0x{addr}"),
                "initialBlock": initial,
                "currentBlock": current,
                "behind": current.and_then(|c| chain_head.map(|h| h - c as i64)).unwrap_or(0),
            })
        })
        .collect();

    let singletons: Vec<serde_json::Value> = master_copies
        .iter()
        .map(|(addr, version, l2, initial, current)| {
            serde_json::json!({
                "address": format!("0x{addr}"),
                "version": version,
                "l2": l2,
                "initialBlock": initial,
                "currentBlock": current,
                "behind": current.and_then(|c| chain_head.map(|h| h - c as i64)).unwrap_or(0),
            })
        })
        .collect();

    Json(serde_json::json!({
        "chainHead": chain_head,
        "indexingCursors": cursors,
        "proxyFactories": factories,
        "masterCopies": singletons,
        "blocks": {
            "total": total_blocks,
            "confirmed": confirmed_blocks,
            "unconfirmed": unconfirmed_blocks,
            "earliestUnconfirmed": earliest_unconfirmed,
            "reorgWindow": state.config.eth_reorg_blocks,
        }
    }))
    .into_response()
}

// ── Safe lookup handler ──────────────────────────────────────────────────────

async fn safe_lookup(
    _auth: AdminAuth,
    State(state): State<AppState>,
    Path(addr): Path<String>,
) -> impl IntoResponse {
    let address = match parse_address(&addr) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    let pool = state.db.as_ref();

    // SafeLastStatus
    let last_status: Option<(
        i64,                   // internal_tx_id
        Vec<Vec<u8>>,         // owners
        i64,                   // threshold
        i64,                   // nonce
        Vec<u8>,              // master_copy
        Option<Vec<u8>>,      // fallback_handler
        Option<Vec<u8>>,      // guard
        Option<Vec<Vec<u8>>>, // enabled_modules
    )> = sqlx::query_as(
        r#"
        SELECT internal_tx_id, owners, threshold, nonce, master_copy,
               fallback_handler, guard, enabled_modules
        FROM history_safelaststatus
        WHERE address = $1
        "#,
    )
    .bind(address.as_slice())
    .fetch_optional(pool)
    .await
    .unwrap_or(None);

    // SafeContract creation info
    let creation_info: Option<(
        chrono::DateTime<chrono::Utc>,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
    )> = sqlx::query_as(
        r#"
        SELECT sc.created, sc.ethereum_tx_id, sc.factory_address, sc.master_copy, sc.setup_data
        FROM history_safecontract sc
        WHERE sc.address = $1
        "#,
    )
    .bind(address.as_slice())
    .fetch_optional(pool)
    .await
    .unwrap_or(None);

    if last_status.is_none() && creation_info.is_none() {
        return ApiError::not_found("Safe not found").into_response();
    }

    // MultisigTransaction count
    let (multisig_tx_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_multisigtransaction WHERE safe = $1",
    )
    .bind(address.as_slice())
    .fetch_one(pool)
    .await
    .unwrap_or((0,));

    // ERC20 transfer count
    let (erc20_transfer_count,): (i64,) = sqlx::query_as(
        r#"SELECT COUNT(*) FROM history_erc20transfer WHERE _from = $1 OR "to" = $1"#,
    )
    .bind(address.as_slice())
    .fetch_one(pool)
    .await
    .unwrap_or((0,));

    // Last activity
    let (last_activity,): (Option<chrono::DateTime<chrono::Utc>>,) = sqlx::query_as(
        "SELECT MAX(modified) FROM history_multisigtransaction WHERE safe = $1",
    )
    .bind(address.as_slice())
    .fetch_one(pool)
    .await
    .unwrap_or((None,));

    // Build response
    let checksum = crate::address::to_checksum_hex(&address);

    let status_json = last_status.map(
        |(_, owners, threshold, nonce, master_copy, fallback, guard, modules)| {
            let owners_hex: Vec<String> = owners
                .iter()
                .map(|o| crate::address::to_checksum_hex(o))
                .collect();
            let modules_hex: Vec<String> = modules
                .unwrap_or_default()
                .iter()
                .map(|m| crate::address::to_checksum_hex(m))
                .collect();
            serde_json::json!({
                "nonce": nonce,
                "threshold": threshold,
                "owners": owners_hex,
                "modules": modules_hex,
                "masterCopy": crate::address::to_checksum_hex(&master_copy),
                "guard": guard.as_deref().map(crate::address::to_checksum_hex),
                "fallbackHandler": fallback.as_deref().map(crate::address::to_checksum_hex),
            })
        },
    );

    let creation_json = creation_info.map(
        |(created, tx_hash, factory, master_copy, setup_data)| {
            serde_json::json!({
                "created": created.to_rfc3339(),
                "transactionHash": tx_hash.as_deref().map(|h| format!("0x{}", hex::encode(h))),
                "factoryAddress": factory.as_deref().map(crate::address::to_checksum_hex),
                "masterCopy": master_copy.as_deref().map(crate::address::to_checksum_hex),
                "setupData": setup_data.as_deref().map(|d| format!("0x{}", hex::encode(d))),
            })
        },
    );

    Json(serde_json::json!({
        "safe": checksum,
        "status": status_json,
        "creation": creation_json,
        "activity": {
            "multisigTransactionCount": multisig_tx_count,
            "erc20TransferCount": erc20_transfer_count,
            "lastActivity": last_activity.map(|d| d.to_rfc3339()),
        }
    }))
    .into_response()
}

// ── Database stats handler ────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DbTableSize {
    name: String,
    total_bytes: i64,
    data_bytes: i64,
    index_bytes: i64,
    row_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DbStatsResponse {
    db_size: i64,
    active_connections: i64,
    tables: Vec<DbTableSize>,
}

async fn db_stats(
    _auth: AdminAuth,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let pool = state.db.as_ref();

    // Total database size
    let db_size: i64 = sqlx::query_as::<_, (i64,)>(
        "SELECT pg_database_size(current_database())"
    )
    .fetch_one(pool)
    .await
    .map(|r| r.0)
    .unwrap_or(0);

    // Active connections
    let active_connections: i64 = sqlx::query_as::<_, (i64,)>(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database()"
    )
    .fetch_one(pool)
    .await
    .map(|r| r.0)
    .unwrap_or(0);

    // Top 15 tables by total size
    let table_rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT relname::text, \
                pg_total_relation_size(relid)::bigint, \
                pg_relation_size(relid)::bigint, \
                n_live_tup::bigint \
         FROM pg_stat_user_tables \
         ORDER BY pg_total_relation_size(relid) DESC \
         LIMIT 15"
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let tables: Vec<DbTableSize> = table_rows
        .into_iter()
        .map(|(name, total_bytes, data_bytes, row_count)| DbTableSize {
            name,
            total_bytes,
            data_bytes,
            index_bytes: total_bytes - data_bytes,
            row_count,
        })
        .collect();

    Json(DbStatsResponse {
        db_size,
        active_connections,
        tables,
    })
    .into_response()
}

// ── Helpers ─────────────────────────────────────────────────────────────────

async fn get_table_counts(pool: &sqlx::PgPool) -> Result<TableCounts, common::errors::AppError> {
    let (safe_contracts,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM history_safecontract")
            .fetch_one(pool)
            .await?;

    let (multisig_transactions,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM history_multisigtransaction")
            .fetch_one(pool)
            .await?;

    let (contracts,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM contracts_contract")
            .fetch_one(pool)
            .await?;

    let (contract_abis,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM contracts_contractabi")
            .fetch_one(pool)
            .await?;

    let (tokens,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tokens_token")
        .fetch_one(pool)
        .await?;

    Ok(TableCounts {
        safe_contracts,
        multisig_transactions,
        contracts,
        contract_abis,
        tokens,
    })
}
