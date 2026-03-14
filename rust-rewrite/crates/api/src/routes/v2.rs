use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};

use std::collections::HashMap;

use crate::{
    address::{parse_address, to_checksum_hex},
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    routes::safes::{BalanceResponse, BalanceTokenInfo},
    state::AppState,
};
use common::repositories::{
    safe_contract::SafeContractRepo, safe_last_status::SafeLastStatusRepo, token::TokenRepo,
};

// ── Response types ──────────────────────────────────────────────────────────

/// Full Safe info from SafeLastStatus, used in v2 paginated responses.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeLastStatusResponse {
    pub address: String,
    pub owners: Vec<String>,
    pub threshold: i64,
    pub nonce: i64,
    pub master_copy: String,
    pub fallback_handler: String,
    pub guard: Option<String>,
    pub enabled_modules: Vec<String>,
}

/// Paginated response wrapper for OpenAPI schema documentation.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageSafeLastStatusResponse {
    pub count: i64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub results: Vec<SafeLastStatusResponse>,
}

/// Paginated response wrapper for balance responses (OpenAPI schema).
#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageBalanceResponse {
    pub count: i64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub results: Vec<BalanceResponse>,
}

// ── Query params ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct BalanceQueryParams {
    pub trusted: Option<bool>,
    pub exclude_spam: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

// ── Helper: convert SafeLastStatus model to response ────────────────────────

fn status_to_response(
    s: &common::models::safe_last_status::SafeLastStatus,
) -> SafeLastStatusResponse {
    let zero_addr = [0u8; 20];
    SafeLastStatusResponse {
        address: to_checksum_hex(&s.address),
        owners: s.owners.iter().map(|o| to_checksum_hex(o)).collect(),
        threshold: s
            .threshold
            .to_string()
            .parse::<i64>()
            .unwrap_or(0),
        nonce: s
            .nonce
            .to_string()
            .parse::<i64>()
            .unwrap_or(0),
        master_copy: to_checksum_hex(&s.master_copy),
        fallback_handler: to_checksum_hex(&s.fallback_handler),
        guard: s.guard.as_deref().and_then(|g| {
            if g == zero_addr {
                None
            } else {
                Some(to_checksum_hex(g))
            }
        }),
        enabled_modules: s
            .enabled_modules
            .iter()
            .map(|m| to_checksum_hex(m))
            .collect(),
    }
}

// ── Handlers ────────────────────────────────────────────────────────────────

/// GET /api/v2/owners/{address}/safes/ — Paginated list of Safes owned by address
#[utoipa::path(
    get,
    path = "/api/v2/owners/{address}/safes/",
    tag = "v2-owners",
    params(
        ("address" = String, Path, description = "Owner address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit (max 200, default 100)"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated list of Safe info for this owner", body = PageSafeLastStatusResponse),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safes_by_owner_v2(
    State(state): State<AppState>,
    Path(address): Path<String>,
    paging: LimitOffset,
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

    let repo = SafeLastStatusRepo { pool: &state.db };
    let (statuses, total_count) = match repo
        .safes_for_owner(&addr_bytes, paging.limit, paging.offset)
        .await
    {
        Ok(v) => v,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let results: Vec<SafeLastStatusResponse> =
        statuses.iter().map(status_to_response).collect();

    let base_url = format!("/api/v2/owners/{}/safes/", to_checksum_hex(&addr_bytes));
    let page = Page::new(total_count, results, paging.limit, paging.offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

/// GET /api/v2/modules/{address}/safes/ — Paginated list of Safes using a module
#[utoipa::path(
    get,
    path = "/api/v2/modules/{address}/safes/",
    tag = "v2-modules",
    params(
        ("address" = String, Path, description = "Module address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit (max 200, default 100)"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated list of Safe info for this module", body = PageSafeLastStatusResponse),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safes_by_module_v2(
    State(state): State<AppState>,
    Path(address): Path<String>,
    paging: LimitOffset,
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

    let repo = SafeLastStatusRepo { pool: &state.db };
    let (statuses, total_count) = match repo
        .safes_for_module(&addr_bytes, paging.limit, paging.offset)
        .await
    {
        Ok(v) => v,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let results: Vec<SafeLastStatusResponse> =
        statuses.iter().map(status_to_response).collect();

    let base_url = format!("/api/v2/modules/{}/safes/", to_checksum_hex(&addr_bytes));
    let page = Page::new(total_count, results, paging.limit, paging.offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

/// GET /api/v2/safes/{address}/balances/ — Paginated ERC-20 balances for a Safe
#[utoipa::path(
    get,
    path = "/api/v2/safes/{address}/balances/",
    tag = "v2-safes",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("trusted" = Option<bool>, Query, description = "Filter by trusted tokens"),
        ("exclude_spam" = Option<bool>, Query, description = "Exclude spam tokens"),
        ("limit" = Option<i64>, Query, description = "Pagination limit (max 200, default 100)"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated token balances for this Safe", body = PageBalanceResponse),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safe_balances_v2(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Query(params): Query<BalanceQueryParams>,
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

    // Verify Safe exists
    let sc_repo = SafeContractRepo { pool: &state.db };
    match sc_repo.find_by_address(&addr_bytes).await {
        Ok(Some(_)) => {}
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    let paging = LimitOffset::new(params.limit, params.offset);
    let only_trusted = params.trusted.unwrap_or(false);
    let exclude_spam = params.exclude_spam.unwrap_or(false);

    // ── Step 1: Get all token addresses from ERC20 transfers ──
    let all_token_addresses: Vec<Vec<u8>> = match sqlx::query_as::<_, (Vec<u8>,)>(
        r#"
        SELECT DISTINCT address
        FROM history_erc20transfer
        WHERE _from = $1 OR "to" = $1
        "#,
    )
    .bind(addr_bytes.as_slice())
    .fetch_all(state.db.as_ref())
    .await
    {
        Ok(rows) => rows.into_iter().map(|(a,)| a).collect(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // ── Step 2: Load token metadata + on-demand discovery ──
    let token_repo = TokenRepo { pool: &state.db };
    let mut db_tokens = match sqlx::query_as::<_, common::models::token::Token>(
        r#"
        SELECT address, name, symbol, decimals, logo, logo_uri,
               events_bugged, trusted, spam, copy_price
        FROM tokens_token
        WHERE address = ANY($1) OR events_bugged = true
        ORDER BY name
        "#,
    )
    .bind(&all_token_addresses)
    .fetch_all(state.db.as_ref())
    .await
    {
        Ok(t) => t,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // On-demand token discovery
    let known_addrs: std::collections::HashSet<Vec<u8>> =
        db_tokens.iter().map(|t| t.address.clone()).collect();
    let missing: Vec<&Vec<u8>> = all_token_addresses
        .iter()
        .filter(|a| !known_addrs.contains(a.as_slice()))
        .collect();

    if !missing.is_empty() {
        if let Some(ref rpc) = state.rpc {
            let eth_client = indexer::eth_call::EthCallClient::new(rpc.clone());
            for addr in missing {
                let addr_hex = to_checksum_hex(addr);
                let name = eth_client.token_name(&addr_hex).await.unwrap_or_default();
                let symbol = eth_client.token_symbol(&addr_hex).await.unwrap_or_default();
                let decimals = eth_client.token_decimals(&addr_hex).await;

                if !name.is_empty() || !symbol.is_empty() || decimals.is_some() {
                    match token_repo.upsert(addr, &name, &symbol, decimals, None).await {
                        Ok(token) => {
                            tracing::info!(address = %addr_hex, "discovered new token from blockchain");
                            db_tokens.push(token);
                        }
                        Err(e) => {
                            tracing::warn!(address = %addr_hex, error = %e, "failed to upsert discovered token");
                        }
                    }
                }
            }
        }
    }

    // ── Step 3: Build token map and filter ──
    let token_map: HashMap<Vec<u8>, common::models::token::Token> =
        db_tokens.into_iter().map(|t| (t.address.clone(), t)).collect();

    let filtered_addresses = crate::routes::safes::filter_token_addresses(
        &all_token_addresses,
        &token_map,
        only_trusted,
        exclude_spam,
    );

    // ── Step 4: Batch-fetch balances via RPC balanceOf() ──
    let rpc = match state.rpc {
        Some(ref r) => r.clone(),
        None => {
            let empty_results = vec![BalanceResponse {
                token_address: None,
                token: None,
                balance: "0".to_string(),
            }];
            let base_url = format!("/api/v2/safes/{}/balances/", to_checksum_hex(&addr_bytes));
            let page = Page::new(1, empty_results, paging.limit, paging.offset, &base_url);
            return (StatusCode::OK, Json(page)).into_response();
        }
    };

    let eth_client = indexer::eth_call::EthCallClient::new(rpc);
    let checksum_addr = to_checksum_hex(&addr_bytes);
    let batch_size = state.config.tokens_erc20_get_balances_batch;
    let logo_base = state.config.tokens_logo_base_uri.as_str();

    let token_hex_addresses: Vec<String> = filtered_addresses
        .iter()
        .map(|a| to_checksum_hex(a))
        .collect();

    let mut raw_balances: Vec<(Option<String>, sqlx::types::BigDecimal)> = Vec::new();

    if token_hex_addresses.is_empty() {
        let batch = eth_client.get_balances(&checksum_addr, &[]).await;
        raw_balances.extend(batch);
    } else {
        for chunk in token_hex_addresses.chunks(batch_size) {
            let batch = eth_client.get_balances(&checksum_addr, chunk).await;
            if raw_balances.is_empty() {
                raw_balances.extend(batch);
            } else {
                raw_balances.extend(batch.into_iter().skip(1));
            }
        }
    }

    // ── Step 5: Build response, filtering zero balances ──
    let mut all_results = Vec::with_capacity(raw_balances.len());
    let zero = sqlx::types::BigDecimal::from(0);

    for (token_addr_opt, balance) in raw_balances {
        match token_addr_opt {
            None => {
                all_results.push(BalanceResponse {
                    token_address: None,
                    token: None,
                    balance: balance.to_plain_string(),
                });
            }
            Some(ref token_hex) => {
                if balance <= zero {
                    continue;
                }
                let token_bytes_opt = filtered_addresses.iter().find(|a| to_checksum_hex(a) == *token_hex);
                let token_info = token_bytes_opt
                    .and_then(|bytes| token_map.get(bytes))
                    .map(|t| BalanceTokenInfo {
                        name: t.name.clone(),
                        symbol: t.symbol.clone(),
                        decimals: t.decimals,
                        logo_uri: t.get_full_logo_uri(Some(logo_base)),
                    });
                if token_info.is_none() {
                    continue;
                }
                all_results.push(BalanceResponse {
                    token_address: Some(token_hex.clone()),
                    token: token_info,
                    balance: balance.to_plain_string(),
                });
            }
        }
    }

    // ── Step 6: Paginate ──
    let total_count = all_results.len() as i64;
    let start = (paging.offset as usize).min(all_results.len());
    let end = (start + paging.limit as usize).min(all_results.len());
    let page_results = all_results[start..end].to_vec();

    let base_url = format!("/api/v2/safes/{}/balances/", to_checksum_hex(&addr_bytes));
    let page = Page::new(
        total_count,
        page_results,
        paging.limit,
        paging.offset,
        &base_url,
    );
    (StatusCode::OK, Json(page)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_last_status_response_serializes_camel_case() {
        let resp = SafeLastStatusResponse {
            address: "0x0000000000000000000000000000000000000001".to_string(),
            owners: vec!["0x0000000000000000000000000000000000000002".to_string()],
            threshold: 1,
            nonce: 5,
            master_copy: "0x0000000000000000000000000000000000000003".to_string(),
            fallback_handler: "0x0000000000000000000000000000000000000004".to_string(),
            guard: Some("0x0000000000000000000000000000000000000005".to_string()),
            enabled_modules: vec!["0x0000000000000000000000000000000000000006".to_string()],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"masterCopy\""), "should have camelCase masterCopy");
        assert!(
            json.contains("\"fallbackHandler\""),
            "should have camelCase fallbackHandler"
        );
        assert!(
            json.contains("\"enabledModules\""),
            "should have camelCase enabledModules"
        );
        assert!(json.contains("\"nonce\":5"), "nonce should be integer");
        assert!(json.contains("\"threshold\":1"), "threshold should be integer");
    }

    #[test]
    fn safe_last_status_response_guard_null_when_none() {
        let resp = SafeLastStatusResponse {
            address: "0x0000000000000000000000000000000000000001".to_string(),
            owners: vec![],
            threshold: 1,
            nonce: 0,
            master_copy: "0x0000000000000000000000000000000000000003".to_string(),
            fallback_handler: "0x0000000000000000000000000000000000000004".to_string(),
            guard: None,
            enabled_modules: vec![],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"guard\":null"), "guard should be null when None");
    }

    #[test]
    fn status_to_response_converts_zero_guard_to_none() {
        use sqlx::types::BigDecimal;

        let status = common::models::safe_last_status::SafeLastStatus {
            address: vec![1u8; 20],
            internal_tx_id: 1,
            owners: vec![vec![2u8; 20]],
            threshold: BigDecimal::from(2),
            nonce: BigDecimal::from(7),
            master_copy: vec![3u8; 20],
            fallback_handler: vec![4u8; 20],
            guard: Some(vec![0u8; 20]),

            enabled_modules: vec![vec![5u8; 20]],
        };
        let resp = status_to_response(&status);
        assert!(resp.guard.is_none(), "zero address guard should map to None");
        assert_eq!(resp.threshold, 2);
        assert_eq!(resp.nonce, 7);
        assert_eq!(resp.owners.len(), 1);
        assert_eq!(resp.enabled_modules.len(), 1);
    }

    #[test]
    fn status_to_response_non_zero_guard() {
        use sqlx::types::BigDecimal;

        let status = common::models::safe_last_status::SafeLastStatus {
            address: vec![1u8; 20],
            internal_tx_id: 1,
            owners: vec![],
            threshold: BigDecimal::from(1),
            nonce: BigDecimal::from(0),
            master_copy: vec![3u8; 20],
            fallback_handler: vec![4u8; 20],
            guard: Some(vec![0xAA; 20]),

            enabled_modules: vec![],
        };
        let resp = status_to_response(&status);
        assert!(resp.guard.is_some(), "non-zero guard should be Some");
    }

    #[test]
    fn page_safe_last_status_response_serializes() {
        let resp = PageSafeLastStatusResponse {
            count: 1,
            next: None,
            previous: None,
            results: vec![SafeLastStatusResponse {
                address: "0x0000000000000000000000000000000000000001".to_string(),
                owners: vec![],
                threshold: 1,
                nonce: 0,
                master_copy: "0x0000000000000000000000000000000000000003".to_string(),
                fallback_handler: "0x0000000000000000000000000000000000000004".to_string(),
                guard: None,
                enabled_modules: vec![],
            }],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"count\":1"));
        assert!(json.contains("\"results\""));
        assert!(json.contains("\"next\":null"));
        assert!(json.contains("\"previous\":null"));
    }

    #[test]
    fn page_balance_response_serializes() {
        let resp = PageBalanceResponse {
            count: 2,
            next: Some("/api/v2/safes/0x.../balances/?limit=1&offset=1".to_string()),
            previous: None,
            results: vec![BalanceResponse {
                token_address: None,
                token: None,
                balance: "1000".to_string(),
            }],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"count\":2"));
        assert!(json.contains("\"results\""));
        assert!(json.contains("\"next\""));
    }
}
