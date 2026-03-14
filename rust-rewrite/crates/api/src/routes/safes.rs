use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use std::collections::HashMap;

use crate::{
    address::{parse_address, to_checksum_hex},
    errors::{code_error, ApiError},
    pagination::Page,
    state::AppState,
};
use common::repositories::{
    safe_contract::SafeContractRepo, safe_last_status::SafeLastStatusRepo,
    token::TokenRepo,
};

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeInfoResponse {
    pub address: String,
    pub nonce: String,
    pub threshold: u64,
    pub owners: Vec<String>,
    pub master_copy: String,
    pub modules: Vec<String>,
    pub fallback_handler: String,
    pub guard: String,
    pub version: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/",
    tag = "safes",
    params(
        ("address" = String, Path, description = "Safe address"),
    ),
    responses(
        (status = 200, description = "Safe info", body = SafeInfoResponse),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safe_info(
    State(state): State<AppState>,
    Path(address): Path<String>,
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
    // Check Safe exists
    let sc_repo = SafeContractRepo { pool: &state.db };
    match sc_repo.find_by_address(&addr_bytes).await {
        Ok(Some(_)) => {}
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }
    // Load last status (with fallback to SafeStatus if SafeLastStatus missing)
    let status_repo = SafeLastStatusRepo { pool: &state.db };
    let status = match status_repo.get_or_generate(&addr_bytes).await {
        Ok(s) => s,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let response = if let Some(s) = status {
        let nonce: String = s.nonce.to_plain_string();
        let threshold: u64 = s.threshold.to_string().parse().unwrap_or(0);

        // Look up version from SafeMasterCopy table using the master_copy address
        let version: Option<String> = sqlx::query_as::<_, (String,)>(
            "SELECT version FROM history_safemastercopy WHERE address = $1",
        )
        .bind(s.master_copy.as_slice())
        .fetch_optional(state.db.as_ref())
        .await
        .ok()
        .flatten()
        .map(|(v,)| v);

        SafeInfoResponse {
            address: to_checksum_hex(&s.address),
            nonce,
            threshold,
            owners: s.owners.iter().map(|o| to_checksum_hex(o)).collect(),
            master_copy: to_checksum_hex(&s.master_copy),
            modules: s
                .enabled_modules
                .iter()
                .map(|m| to_checksum_hex(m))
                .collect(),
            fallback_handler: to_checksum_hex(&s.fallback_handler),
            guard: s
                .guard
                .as_deref()
                .map(to_checksum_hex)
                .unwrap_or_else(|| to_checksum_hex(&[0u8; 20])),
            version,
        }
    } else {
        // Safe exists in SafeContract but not yet indexed in SafeLastStatus
        SafeInfoResponse {
            address: to_checksum_hex(&addr_bytes),
            nonce: "0".to_string(),
            threshold: 0,
            owners: vec![],
            master_copy: to_checksum_hex(&[0u8; 20]),
            modules: vec![],
            fallback_handler: to_checksum_hex(&[0u8; 20]),
            guard: to_checksum_hex(&[0u8; 20]),
            version: None,
        }
    };

    (StatusCode::OK, Json(response)).into_response()
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeCreationResponse {
    pub created: Option<String>,
    pub creator: Option<String>,
    pub transaction_hash: Option<String>,
    pub factory_address: Option<String>,
    pub master_copy: Option<String>,
    pub setup_data: Option<String>,
    pub salt_nonce: Option<String>,
    #[schema(value_type = Object)]
    pub data_decoded: Option<serde_json::Value>,
    #[schema(value_type = Object)]
    pub user_operation: Option<serde_json::Value>,
}

/// Decode `setup(address[],uint256,address,bytes,address,address,uint256,address)` calldata.
///
/// Returns a `dataDecoded` JSON object in Python's format:
/// `{"method": "setup", "parameters": [{name, type, value}, ...]}`
///
/// Selector: `0xb63e800d`
fn decode_setup_data(data: &[u8]) -> Option<serde_json::Value> {
    if data.len() < 4 { return None; }
    // Verify selector matches setup()
    if &data[0..4] != [0xb6, 0x3e, 0x80, 0x0d] { return None; }
    let args = &data[4..];
    // ABI layout (each slot is 32 bytes, from start of args):
    //   slot 0 [0..32]:   offset to _owners (address[])
    //   slot 1 [32..64]:  _threshold (uint256)
    //   slot 2 [64..96]:  to (address)
    //   slot 3 [96..128]: offset to data (bytes)
    //   slot 4 [128..160]: fallbackHandler (address)
    //   slot 5 [160..192]: paymentToken (address)
    //   slot 6 [192..224]: payment (uint256)
    //   slot 7 [224..256]: paymentReceiver (address)
    if args.len() < 256 { return None; }

    let owners_offset = usize_from_slot(&args[0..32]);
    let threshold = u256_to_string(&args[32..64]);
    let to_addr = addr_from_slot(&args[64..96]);
    let data_offset = usize_from_slot(&args[96..128]);
    let fallback = addr_from_slot(&args[128..160]);
    let payment_token = addr_from_slot(&args[160..192]);
    let payment = u256_to_string(&args[192..224]);
    let payment_receiver = addr_from_slot(&args[224..256]);

    // Decode _owners array at owners_offset
    let owners: Vec<serde_json::Value> = decode_address_array(args, owners_offset)
        .into_iter()
        .map(|a| serde_json::Value::String(a))
        .collect();

    // Decode data bytes at data_offset
    let call_data_hex = decode_bytes_value(args, data_offset);

    Some(serde_json::json!({
        "method": "setup",
        "parameters": [
            {"name": "_owners",          "type": "address[]", "value": owners},
            {"name": "_threshold",       "type": "uint256",   "value": threshold},
            {"name": "to",               "type": "address",   "value": to_addr},
            {"name": "data",             "type": "bytes",     "value": call_data_hex},
            {"name": "fallbackHandler",  "type": "address",   "value": fallback},
            {"name": "paymentToken",     "type": "address",   "value": payment_token},
            {"name": "payment",          "type": "uint256",   "value": payment},
            {"name": "paymentReceiver",  "type": "address",   "value": payment_receiver},
        ]
    }))
}

fn usize_from_slot(slot: &[u8]) -> usize {
    if slot.len() < 32 { return 0; }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&slot[24..32]);
    u64::from_be_bytes(arr) as usize
}

fn u256_to_string(slot: &[u8]) -> String {
    if slot.len() < 32 { return "0".to_string(); }
    // Convert big-endian bytes to decimal string
    let mut val: u128 = 0;
    for b in slot {
        val = val.wrapping_mul(256).wrapping_add(*b as u128);
    }
    val.to_string()
}

fn addr_from_slot(slot: &[u8]) -> String {
    if slot.len() < 32 { return "0x0000000000000000000000000000000000000000".to_string(); }
    to_checksum_hex(&slot[12..32])
}

fn decode_address_array(args: &[u8], offset: usize) -> Vec<String> {
    if offset + 32 > args.len() { return vec![]; }
    let length = usize_from_slot(&args[offset..offset + 32]);
    let mut result = Vec::with_capacity(length);
    for i in 0..length {
        let elem_start = offset + 32 + i * 32;
        if elem_start + 32 > args.len() { break; }
        result.push(addr_from_slot(&args[elem_start..elem_start + 32]));
    }
    result
}

fn decode_bytes_value(args: &[u8], offset: usize) -> String {
    if offset + 32 > args.len() { return "0x".to_string(); }
    let length = usize_from_slot(&args[offset..offset + 32]);
    if length == 0 { return "0x".to_string(); }
    if offset + 32 + length > args.len() { return "0x".to_string(); }
    let bytes = &args[offset + 32..offset + 32 + length];
    format!("0x{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/creation/",
    tag = "safes",
    params(
        ("address" = String, Path, description = "Safe address"),
    ),
    responses(
        (status = 200, description = "Safe creation info", body = SafeCreationResponse),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safe_creation(
    State(state): State<AppState>,
    Path(address): Path<String>,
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

    let repo = SafeContractRepo { pool: &state.db };
    let info = match repo.creation_info(&addr_bytes).await {
        Ok(Some(i)) => i,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let setup_data_hex = info.setup_data.as_ref().map(|d| {
        format!("0x{}", d.iter().map(|b| format!("{b:02x}")).collect::<String>())
    });
    let data_decoded = info.setup_data.as_deref().and_then(decode_setup_data);
    let salt_nonce_str = info.salt_nonce.as_ref().map(|n| {
        // BigDecimal → integer string (strip trailing ".0" if present)
        let s = n.to_plain_string();
        // BigDecimal sometimes returns "0" with scale; normalize
        if let Ok(v) = s.parse::<u64>() { v.to_string() } else { s }
    });

    let response = SafeCreationResponse {
        created: Some(info.created.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
        creator: info.creator.as_ref().map(|c| to_checksum_hex(c)),
        transaction_hash: Some(format!(
            "0x{}",
            info.transaction_hash
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )),
        factory_address: info.factory_address.as_ref().map(|f| to_checksum_hex(f)),
        master_copy: info.master_copy.as_ref().map(|m| to_checksum_hex(m)),
        setup_data: setup_data_hex,
        salt_nonce: salt_nonce_str,
        data_decoded,
        user_operation: None,
    };

    (StatusCode::OK, Json(response)).into_response()
}

// ── Balance types and handler ────────────────────────────────────────────────

#[derive(Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BalanceTokenInfo {
    pub name: String,
    pub symbol: String,
    pub decimals: Option<i32>,
    pub logo_uri: Option<String>,
}

#[derive(Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BalanceResponse {
    pub token_address: Option<String>,
    pub token: Option<BalanceTokenInfo>,
    pub balance: String,
}

#[derive(Deserialize, Default)]
pub struct BalanceQueryParams {
    pub trusted: Option<String>,
    pub exclude_spam: Option<String>,
}

fn parse_bool_param(val: &Option<String>) -> bool {
    match val {
        Some(s) => matches!(s.to_lowercase().as_str(), "true" | "1" | "yes"),
        None => false,
    }
}

/// Filter token addresses by trusted/spam flags, matching Django's
/// `BalanceService._filter_tokens()`.
///
/// - `only_trusted`: return only tokens with `trusted=True` and non-null decimals (ERC20)
/// - `exclude_spam`: return tokens with `spam=False` and non-null decimals (ERC20)
/// - Default: return all ERC20 tokens from the DB + any unknown addresses
///   (addresses not in DB are included since they might be valid ERC20s).
///   Also includes `events_bugged=True` tokens that have decimals.
pub fn filter_token_addresses(
    all_addresses: &[Vec<u8>],
    token_map: &HashMap<Vec<u8>, common::models::token::Token>,
    only_trusted: bool,
    exclude_spam: bool,
) -> Vec<Vec<u8>> {
    if only_trusted {
        // Only return tokens that are trusted AND ERC20 (have decimals)
        // Also include events_bugged tokens that are trusted + ERC20
        let mut result: Vec<Vec<u8>> = Vec::new();
        // First: filter from transfer addresses
        for addr in all_addresses {
            if let Some(t) = token_map.get(addr) {
                if t.trusted && t.is_erc20() {
                    result.push(addr.clone());
                }
            }
            // Unknown addresses are NOT included in trusted mode
        }
        // Add events_bugged tokens not already in the list
        for (addr, t) in token_map {
            if t.events_bugged && t.trusted && t.is_erc20() && !result.contains(addr) {
                result.push(addr.clone());
            }
        }
        result
    } else if exclude_spam {
        // Return non-spam ERC20 tokens + unknown addresses
        let mut result: Vec<Vec<u8>> = Vec::new();
        for addr in all_addresses {
            if let Some(t) = token_map.get(addr) {
                if !t.spam && t.is_erc20() {
                    result.push(addr.clone());
                }
            } else {
                // Unknown addresses included (they haven't been marked spam)
                result.push(addr.clone());
            }
        }
        // Add events_bugged non-spam ERC20 tokens
        for (addr, t) in token_map {
            if t.events_bugged && !t.spam && t.is_erc20() && !result.contains(addr) {
                result.push(addr.clone());
            }
        }
        result
    } else {
        // Default: all ERC20 tokens + unknown addresses + events_bugged ERC20s
        let mut addresses_set: std::collections::HashSet<Vec<u8>> =
            all_addresses.iter().cloned().collect();
        let mut result: Vec<Vec<u8>> = Vec::new();

        // Walk DB tokens that match transfer addresses or are events_bugged.
        // For known ERC20 tokens, add them; for known non-ERC20, skip them.
        // For events_bugged tokens not in transfers, add them too.
        for (addr, t) in token_map {
            if addresses_set.contains(addr) {
                if t.is_erc20() || t.events_bugged {
                    result.push(addr.clone());
                }
                addresses_set.remove(addr);
            } else if t.events_bugged && t.is_erc20() {
                result.push(addr.clone());
            }
        }
        // Remaining unknown addresses (not in DB) — include them
        for addr in addresses_set {
            result.push(addr);
        }
        result
    }
}

/// GET /api/v1/safes/{address}/balances/ — ERC-20 balances for a Safe
///
/// Mirrors Django's `BalanceService.get_balances()`:
/// 1. Get all token addresses from ERC20 transfers for this Safe
/// 2. Discover missing tokens from blockchain (on-demand)
/// 3. Filter by trusted/spam query params
/// 4. Batch-fetch balances via RPC `balanceOf()` calls
/// 5. Filter out zero balances and tokens without metadata
/// 6. Return native balance first, then ERC20 balances
#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/balances/",
    tag = "safes",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("trusted" = Option<bool>, Query, description = "Only return trusted tokens"),
        ("exclude_spam" = Option<bool>, Query, description = "Exclude spam tokens"),
    ),
    responses(
        (status = 200, description = "Token balances for this Safe", body = Vec<BalanceResponse>),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safe_balances(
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

    let only_trusted = parse_bool_param(&params.trusted);
    let exclude_spam = parse_bool_param(&params.exclude_spam);

    // Verify Safe exists
    let sc_repo = SafeContractRepo { pool: &state.db };
    match sc_repo.find_by_address(&addr_bytes).await {
        Ok(Some(_)) => {}
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    // ── Step 1: Get all token addresses from ERC20 transfers (Django: tokens_used_by_address) ──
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

    // When filtering by trusted/spam we also need events_bugged tokens that
    // may not be in the transfer list. Load them alongside transfer tokens.
    let mut db_tokens = if only_trusted || exclude_spam {
        // Load tokens from transfers + events_bugged tokens in one query
        match sqlx::query_as::<_, common::models::token::Token>(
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
        }
    } else {
        // Default: just load tokens matching transfer addresses + events_bugged
        match sqlx::query_as::<_, common::models::token::Token>(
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
        }
    };

    // On-demand token discovery for addresses not yet in DB
    // (Django: Token.objects.create_from_blockchain)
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
                            tracing::info!(
                                address = %addr_hex,
                                name = %name,
                                symbol = %symbol,
                                "discovered new token from blockchain"
                            );
                            db_tokens.push(token);
                        }
                        Err(e) => {
                            tracing::warn!(
                                address = %addr_hex,
                                error = %e,
                                "failed to upsert discovered token"
                            );
                        }
                    }
                }
            }
        }
    }

    // ── Step 3: Build token map and filter by trusted/spam ──
    let token_map: HashMap<Vec<u8>, common::models::token::Token> =
        db_tokens.into_iter().map(|t| (t.address.clone(), t)).collect();

    let filtered_addresses = filter_token_addresses(
        &all_token_addresses,
        &token_map,
        only_trusted,
        exclude_spam,
    );

    // ── Step 4: Batch-fetch balances via RPC (Django: erc20.get_balances) ──
    let rpc = match state.rpc {
        Some(ref r) => r.clone(),
        None => {
            // No RPC configured — return just a zero native balance
            return (
                StatusCode::OK,
                Json(vec![BalanceResponse {
                    token_address: None,
                    token: None,
                    balance: "0".to_string(),
                }]),
            )
                .into_response();
        }
    };

    let eth_client = indexer::eth_call::EthCallClient::new(rpc);
    let checksum_addr = to_checksum_hex(&addr_bytes);
    let batch_size = state.config.tokens_erc20_get_balances_batch;
    let logo_base = state.config.tokens_logo_base_uri.as_str();

    // Convert filtered addresses to checksum hex for RPC calls
    let token_hex_addresses: Vec<String> = filtered_addresses
        .iter()
        .map(|a| to_checksum_hex(a))
        .collect();

    // Fetch balances in chunks (Django: chunks(erc20_addresses_page, TOKENS_ERC20_GET_BALANCES_BATCH))
    let mut raw_balances: Vec<(Option<String>, sqlx::types::BigDecimal)> = Vec::new();

    if token_hex_addresses.is_empty() {
        // No ERC20 tokens — just get native balance
        let batch = eth_client.get_balances(&checksum_addr, &[]).await;
        raw_balances.extend(batch);
    } else {
        for chunk in token_hex_addresses.chunks(batch_size) {
            let batch = eth_client
                .get_balances(&checksum_addr, chunk)
                .await;

            if raw_balances.is_empty() {
                // First chunk: include native balance (index 0)
                raw_balances.extend(batch);
            } else {
                // Subsequent chunks: skip native balance duplicate (index 0)
                raw_balances.extend(batch.into_iter().skip(1));
            }
        }
    }

    // ── Step 5: Build response, filtering zero balances ──
    let mut results = Vec::with_capacity(raw_balances.len());
    let zero = sqlx::types::BigDecimal::from(0);

    for (token_addr_opt, balance) in raw_balances {
        match token_addr_opt {
            None => {
                // Native balance — always include (Django includes even if 0)
                results.push(BalanceResponse {
                    token_address: None,
                    token: None,
                    balance: balance.to_plain_string(),
                });
            }
            Some(ref token_hex) => {
                // ERC20: skip zero balance (Django: `elif balance["balance"] > 0`)
                if balance <= zero {
                    continue;
                }

                // Find the token bytes to look up metadata
                let token_bytes_opt = filtered_addresses.iter().find(|a| {
                    to_checksum_hex(a) == *token_hex
                });

                let token_info = token_bytes_opt
                    .and_then(|bytes| token_map.get(bytes))
                    .map(|t| BalanceTokenInfo {
                        name: t.name.clone(),
                        symbol: t.symbol.clone(),
                        decimals: t.decimals,
                        logo_uri: t.get_full_logo_uri(Some(logo_base)),
                    });

                // Skip tokens without metadata (Django: "Ignore ERC20 tokens that cannot be queried")
                if token_info.is_none() {
                    continue;
                }

                results.push(BalanceResponse {
                    token_address: Some(token_hex.clone()),
                    token: token_info,
                    balance: balance.to_plain_string(),
                });
            }
        }
    }

    (StatusCode::OK, Json(results)).into_response()
}

// ── Export endpoint ─────────────────────────────────────────────────────────

const EXPORT_MAX_LIMIT: i64 = 1000;
const EXPORT_DEFAULT_LIMIT: i64 = 50;

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
pub struct ExportParams {
    pub execution_date__gte: Option<String>,
    pub execution_date__lte: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportTransactionResponse {
    pub safe: String,
    #[serde(rename = "from")]
    pub from_addr: String,
    pub to: String,
    pub amount: String,
    pub asset_type: String,
    pub asset_address: Option<String>,
    pub asset_symbol: Option<String>,
    pub asset_decimals: Option<i32>,
    pub proposer_address: Option<String>,
    pub proposed_at: Option<String>,
    pub executor_address: Option<String>,
    pub executed_at: Option<String>,
    pub note: Option<String>,
    pub transaction_hash: String,
    pub contract_address: Option<String>,
    pub nonce: Option<String>,
}

/// Raw DB row for the export UNION query.
#[derive(sqlx::FromRow)]
struct ExportRow {
    from_addr: Vec<u8>,
    to_addr: Vec<u8>,
    amount: String,
    asset_type: String,
    asset_address: Option<Vec<u8>>,
    asset_symbol: Option<String>,
    asset_decimals: Option<i32>,
    proposer_address: Option<Vec<u8>>,
    proposed_at: Option<DateTime<Utc>>,
    executor_address: Option<Vec<u8>>,
    executed_at: Option<DateTime<Utc>>,
    note: Option<String>,
    transaction_hash: Vec<u8>,
    contract_address: Option<Vec<u8>>,
    nonce: Option<i64>,
}

fn fmt_dt_opt(dt: &Option<DateTime<Utc>>) -> Option<String> {
    dt.as_ref()
        .map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

fn parse_export_datetime(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return Some(ndt.and_utc());
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(ndt.and_utc());
    }
    if let Ok(nd) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return nd
            .and_hms_opt(0, 0, 0)
            .map(|ndt| ndt.and_utc());
    }
    None
}

/// `GET /api/v1/safes/{address}/export/`
///
/// Returns paginated transaction export with transfer details, matching
/// Django's `SafeExportView`. Three-way UNION: ERC20, ERC721, and native
/// (internal tx) transfers enriched with multisig/module tx metadata.
#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/export/",
    tag = "safes",
    responses(
        (status = 200, description = "Transaction export"),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safe_export(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Query(params): Query<ExportParams>,
) -> impl IntoResponse {
    let safe_addr = match parse_address(&address) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };

    // Verify Safe exists
    let repo = SafeContractRepo { pool: &state.db };
    match repo.find_by_address(&safe_addr).await {
        Ok(None) => {
            return ApiError::not_found("Safe not found").into_response();
        }
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
        Ok(Some(_)) => {}
    }

    // Parse date filters
    let date_gte: Option<DateTime<Utc>> = params
        .execution_date__gte
        .as_deref()
        .and_then(|s| parse_export_datetime(s));
    let date_lte: Option<DateTime<Utc>> = params
        .execution_date__lte
        .as_deref()
        .and_then(|s| parse_export_datetime(s));

    let limit = params
        .limit
        .unwrap_or(EXPORT_DEFAULT_LIMIT)
        .min(EXPORT_MAX_LIMIT)
        .max(1);
    let offset = params.offset.unwrap_or(0).max(0);

    // Three-way UNION: ERC20, ERC721, native transfers
    // Each subquery LEFT JOINs multisig_tx for proposer/nonce/note and
    // ethereum_tx for executor. ROW_NUMBER() deduplicates when multiple
    // tx types reference the same event.
    let sql = r#"
WITH export AS (
    -- ERC20 transfers
    SELECT
        COALESCE(erc20._from, modtx.module) AS from_addr,
        COALESCE(erc20."to", modtx."to")    AS to_addr,
        erc20.value::text                     AS amount,
        'erc20'                               AS asset_type,
        erc20.address                         AS asset_address,
        tk.symbol                             AS asset_symbol,
        tk.decimals                           AS asset_decimals,
        mt.proposer                           AS proposer_address,
        mt.created                            AS proposed_at,
        COALESCE(et._from, modtx.module)      AS executor_address,
        erc20."timestamp"                     AS executed_at,
        mt.origin->>'note'                    AS note,
        erc20.ethereum_tx_id                  AS transaction_hash,
        mt."to"                               AS contract_address,
        CASE WHEN mt.safe = $1 THEN mt.nonce::bigint ELSE NULL END AS nonce,
        ROW_NUMBER() OVER (
            PARTITION BY erc20.ethereum_tx_id, erc20.log_index
            ORDER BY
                CASE WHEN modtx.internal_tx_id IS NOT NULL THEN 1
                     WHEN mt.safe_tx_hash IS NOT NULL THEN 2
                     ELSE 3 END,
                mt.created
        ) AS rn
    FROM history_erc20transfer erc20
    JOIN history_saferelevanttransaction srt
        ON srt.safe = $1 AND srt.ethereum_tx_id = erc20.ethereum_tx_id
    JOIN history_ethereumtx et ON et.tx_hash = erc20.ethereum_tx_id
    LEFT JOIN history_multisigtransaction mt
        ON mt.ethereum_tx_id = erc20.ethereum_tx_id
    LEFT JOIN history_moduletransaction modtx
        ON modtx.internal_tx_id IN (
            SELECT id FROM history_internaltx
            WHERE ethereum_tx_id = erc20.ethereum_tx_id LIMIT 1
        )
    LEFT JOIN tokens_token tk ON tk.address = erc20.address
    WHERE (erc20._from = $1 OR erc20."to" = $1)
      AND ($2::timestamptz IS NULL OR erc20."timestamp" >= $2)
      AND ($3::timestamptz IS NULL OR erc20."timestamp" <= $3)

    UNION ALL

    -- ERC721 transfers
    SELECT
        COALESCE(erc721._from, modtx.module) AS from_addr,
        COALESCE(erc721."to", modtx."to")    AS to_addr,
        '1'                                   AS amount,
        'erc721'                              AS asset_type,
        erc721.address                        AS asset_address,
        tk.symbol                             AS asset_symbol,
        tk.decimals                           AS asset_decimals,
        mt.proposer                           AS proposer_address,
        mt.created                            AS proposed_at,
        COALESCE(et._from, modtx.module)      AS executor_address,
        erc721."timestamp"                    AS executed_at,
        mt.origin->>'note'                    AS note,
        erc721.ethereum_tx_id                 AS transaction_hash,
        mt."to"                               AS contract_address,
        CASE WHEN mt.safe = $1 THEN mt.nonce::bigint ELSE NULL END AS nonce,
        ROW_NUMBER() OVER (
            PARTITION BY erc721.ethereum_tx_id, erc721.log_index
            ORDER BY
                CASE WHEN modtx.internal_tx_id IS NOT NULL THEN 1
                     WHEN mt.safe_tx_hash IS NOT NULL THEN 2
                     ELSE 3 END,
                mt.created
        ) AS rn
    FROM history_erc721transfer erc721
    JOIN history_saferelevanttransaction srt
        ON srt.safe = $1 AND srt.ethereum_tx_id = erc721.ethereum_tx_id
    JOIN history_ethereumtx et ON et.tx_hash = erc721.ethereum_tx_id
    LEFT JOIN history_multisigtransaction mt
        ON mt.ethereum_tx_id = erc721.ethereum_tx_id
    LEFT JOIN history_moduletransaction modtx
        ON modtx.internal_tx_id IN (
            SELECT id FROM history_internaltx
            WHERE ethereum_tx_id = erc721.ethereum_tx_id LIMIT 1
        )
    LEFT JOIN tokens_token tk ON tk.address = erc721.address
    WHERE (erc721._from = $1 OR erc721."to" = $1)
      AND ($2::timestamptz IS NULL OR erc721."timestamp" >= $2)
      AND ($3::timestamptz IS NULL OR erc721."timestamp" <= $3)

    UNION ALL

    -- Native (ETH) transfers via internal transactions
    SELECT
        itx._from                             AS from_addr,
        itx."to"                              AS to_addr,
        itx.value::text                       AS amount,
        'native'                              AS asset_type,
        NULL                                  AS asset_address,
        'ETH'                                 AS asset_symbol,
        18                                    AS asset_decimals,
        mt.proposer                           AS proposer_address,
        mt.created                            AS proposed_at,
        COALESCE(et._from, modtx.module)      AS executor_address,
        itx."timestamp"                       AS executed_at,
        mt.origin->>'note'                    AS note,
        itx.ethereum_tx_id                    AS transaction_hash,
        mt."to"                               AS contract_address,
        CASE WHEN mt.safe = $1 THEN mt.nonce::bigint ELSE NULL END AS nonce,
        ROW_NUMBER() OVER (
            PARTITION BY itx.ethereum_tx_id, itx.trace_address
            ORDER BY
                CASE WHEN modtx.internal_tx_id IS NOT NULL THEN 1
                     WHEN mt.safe_tx_hash IS NOT NULL THEN 2
                     ELSE 3 END,
                mt.created
        ) AS rn
    FROM history_internaltx itx
    JOIN history_saferelevanttransaction srt
        ON srt.safe = $1 AND srt.ethereum_tx_id = itx.ethereum_tx_id
    JOIN history_ethereumtx et ON et.tx_hash = itx.ethereum_tx_id
    LEFT JOIN history_multisigtransaction mt
        ON mt.ethereum_tx_id = itx.ethereum_tx_id
    LEFT JOIN history_moduletransaction modtx
        ON modtx.internal_tx_id = itx.id
    WHERE (itx._from = $1 OR itx."to" = $1)
      AND itx.call_type = 0
      AND itx.value > 0
      AND ($2::timestamptz IS NULL OR itx."timestamp" >= $2)
      AND ($3::timestamptz IS NULL OR itx."timestamp" <= $3)
)
SELECT from_addr, to_addr, amount, asset_type, asset_address,
       asset_symbol, asset_decimals, proposer_address, proposed_at,
       executor_address, executed_at, note, transaction_hash,
       contract_address, nonce
FROM export
WHERE rn = 1
ORDER BY executed_at DESC, transaction_hash
    "#;

    let count_sql = r#"
WITH export AS (
    SELECT erc20.ethereum_tx_id, erc20.log_index AS dedup_key, NULL::text AS trace_address,
        ROW_NUMBER() OVER (PARTITION BY erc20.ethereum_tx_id, erc20.log_index ORDER BY 1) AS rn
    FROM history_erc20transfer erc20
    JOIN history_saferelevanttransaction srt ON srt.safe = $1 AND srt.ethereum_tx_id = erc20.ethereum_tx_id
    WHERE (erc20._from = $1 OR erc20."to" = $1)
      AND ($2::timestamptz IS NULL OR erc20."timestamp" >= $2)
      AND ($3::timestamptz IS NULL OR erc20."timestamp" <= $3)

    UNION ALL

    SELECT erc721.ethereum_tx_id, erc721.log_index, NULL,
        ROW_NUMBER() OVER (PARTITION BY erc721.ethereum_tx_id, erc721.log_index ORDER BY 1) AS rn
    FROM history_erc721transfer erc721
    JOIN history_saferelevanttransaction srt ON srt.safe = $1 AND srt.ethereum_tx_id = erc721.ethereum_tx_id
    WHERE (erc721._from = $1 OR erc721."to" = $1)
      AND ($2::timestamptz IS NULL OR erc721."timestamp" >= $2)
      AND ($3::timestamptz IS NULL OR erc721."timestamp" <= $3)

    UNION ALL

    SELECT itx.ethereum_tx_id, NULL, itx.trace_address,
        ROW_NUMBER() OVER (PARTITION BY itx.ethereum_tx_id, itx.trace_address ORDER BY 1) AS rn
    FROM history_internaltx itx
    JOIN history_saferelevanttransaction srt ON srt.safe = $1 AND srt.ethereum_tx_id = itx.ethereum_tx_id
    WHERE (itx._from = $1 OR itx."to" = $1)
      AND itx.call_type = 0 AND itx.value > 0
      AND ($2::timestamptz IS NULL OR itx."timestamp" >= $2)
      AND ($3::timestamptz IS NULL OR itx."timestamp" <= $3)
)
SELECT COUNT(*) as count FROM export WHERE rn = 1
    "#;

    // Run count + data queries in parallel
    let count_fut = sqlx::query_scalar::<_, i64>(count_sql)
        .bind(&safe_addr)
        .bind(date_gte)
        .bind(date_lte)
        .fetch_one(&*state.db);

    let data_sql = format!("{sql}\nLIMIT $4 OFFSET $5");
    let rows_fut = sqlx::query_as::<_, ExportRow>(&data_sql)
        .bind(&safe_addr)
        .bind(date_gte)
        .bind(date_lte)
        .bind(limit)
        .bind(offset)
        .fetch_all(&*state.db);

    let (count_res, rows_res) = tokio::join!(count_fut, rows_fut);

    let count = match count_res {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let rows = match rows_res {
        Ok(r) => r,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let safe_hex = to_checksum_hex(&safe_addr);
    let results: Vec<ExportTransactionResponse> = rows
        .iter()
        .map(|r| {
            let tx_hash_hex: String =
                r.transaction_hash.iter().map(|b| format!("{b:02x}")).collect();
            ExportTransactionResponse {
                safe: safe_hex.clone(),
                from_addr: to_checksum_hex(&r.from_addr),
                to: to_checksum_hex(&r.to_addr),
                amount: r.amount.clone(),
                asset_type: r.asset_type.clone(),
                asset_address: r.asset_address.as_ref().map(|a| to_checksum_hex(a)),
                asset_symbol: r.asset_symbol.clone(),
                asset_decimals: r.asset_decimals,
                proposer_address: r.proposer_address.as_ref().map(|a| to_checksum_hex(a)),
                proposed_at: fmt_dt_opt(&r.proposed_at),
                executor_address: r.executor_address.as_ref().map(|a| to_checksum_hex(a)),
                executed_at: fmt_dt_opt(&r.executed_at),
                note: r.note.clone(),
                transaction_hash: format!("0x{tx_hash_hex}"),
                contract_address: r.contract_address.as_ref().map(|a| to_checksum_hex(a)),
                nonce: r.nonce.map(|n| n.to_string()),
            }
        })
        .collect();

    let base_url = format!("/api/v1/safes/{safe_hex}/export/");
    let page = Page::new(count, results, limit, offset, &base_url);

    (StatusCode::OK, Json(page)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_info_response_serializes_camel_case() {
        let resp = SafeInfoResponse {
            address: "0x0000000000000000000000000000000000000000".to_string(),
            nonce: "0".to_string(),
            threshold: 1,
            owners: vec!["0x0000000000000000000000000000000000000001".to_string()],
            master_copy: "0x0000000000000000000000000000000000000000".to_string(),
            modules: vec![],
            fallback_handler: "0x0000000000000000000000000000000000000000".to_string(),
            guard: "0x0000000000000000000000000000000000000000".to_string(),
            version: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"masterCopy\""));
        assert!(json.contains("\"fallbackHandler\""));
        assert!(!json.contains("\"moduleGuard\""));
        assert!(json.contains("\"address\""));
    }

    #[test]
    fn safe_creation_response_serializes_camel_case() {
        let resp = SafeCreationResponse {
            created: Some("2024-01-01T00:00:00+00:00".to_string()),
            creator: Some("0x0000000000000000000000000000000000000001".to_string()),
            transaction_hash: Some("0xabc".to_string()),
            factory_address: None,
            master_copy: None,
            setup_data: None,
            salt_nonce: None,
            data_decoded: None,
            user_operation: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"transactionHash\""));
        assert!(json.contains("\"factoryAddress\""));
        assert!(json.contains("\"saltNonce\""));
    }

    #[test]
    fn balance_response_serializes_camel_case() {
        let resp = BalanceResponse {
            token_address: Some("0x0000000000000000000000000000000000000001".to_string()),
            token: Some(BalanceTokenInfo {
                name: "Test Token".to_string(),
                symbol: "TT".to_string(),
                decimals: Some(18),
                logo_uri: None,
            }),
            balance: "1000000000000000000".to_string(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"tokenAddress\""));
        assert!(json.contains("\"logoUri\""));
        assert!(json.contains("\"balance\""));
    }

    #[test]
    fn balance_response_eth_has_null_token() {
        let resp = BalanceResponse {
            token_address: None,
            token: None,
            balance: "0".to_string(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"tokenAddress\":null"));
        assert!(json.contains("\"token\":null"));
    }
}
