use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Serialize;

use std::collections::HashMap;

use crate::{
    address::{parse_address, to_checksum_hex},
    errors::{code_error, ApiError},
    state::AppState,
};
use common::repositories::{
    safe_contract::SafeContractRepo, safe_last_status::SafeLastStatusRepo,
    token::TokenRepo,
};

#[derive(Serialize)]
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
    // Load last status
    let status_repo = SafeLastStatusRepo { pool: &state.db };
    let status = match status_repo.find_by_address(&addr_bytes).await {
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeCreationResponse {
    pub created: Option<String>,
    pub creator: Option<String>,
    pub transaction_hash: Option<String>,
    pub factory_address: Option<String>,
    pub master_copy: Option<String>,
    pub setup_data: Option<String>,
    pub salt_nonce: Option<String>,
    pub data_decoded: Option<serde_json::Value>,
    pub user_operation: Option<serde_json::Value>,
}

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

    let response = SafeCreationResponse {
        created: Some(info.created.to_rfc3339()),
        creator: info.creator.as_ref().map(|c| to_checksum_hex(c)),
        transaction_hash: Some(format!(
            "0x{}",
            info.transaction_hash
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )),
        factory_address: info.factory_address.as_ref().map(|f| to_checksum_hex(f)),
        master_copy: None,
        setup_data: None,
        salt_nonce: None,
        data_decoded: None,
        user_operation: None,
    };

    (StatusCode::OK, Json(response)).into_response()
}

// ── Balance types and handler ────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceTokenInfo {
    pub name: String,
    pub symbol: String,
    pub decimals: Option<i32>,
    pub logo_uri: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceResponse {
    pub token_address: Option<String>,
    pub token: Option<BalanceTokenInfo>,
    pub balance: String,
}

/// GET /api/v1/safes/{address}/balances/ — ERC-20 balances for a Safe
pub async fn safe_balances(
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

    // Verify Safe exists
    let sc_repo = SafeContractRepo { pool: &state.db };
    match sc_repo.find_by_address(&addr_bytes).await {
        Ok(Some(_)) => {}
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    // Get unique token addresses from ERC20 transfers for this Safe
    let token_addresses: Vec<Vec<u8>> = match sqlx::query_as::<_, (Vec<u8>,)>(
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

    // Load token metadata for known tokens
    let token_repo = TokenRepo { pool: &state.db };
    let tokens = match token_repo.find_by_addresses(&token_addresses).await {
        Ok(t) => t,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };
    let token_map: HashMap<Vec<u8>, _> = tokens.into_iter().map(|t| (t.address.clone(), t)).collect();

    // Build response: ETH balance first, then ERC20 balances
    let mut results = Vec::with_capacity(token_addresses.len() + 1);

    // Native ETH balance — TODO: wire eth_getBalance via RPC when node URL is configured
    results.push(BalanceResponse {
        token_address: None,
        token: None,
        balance: "0".to_string(),
    });

    // ERC20 token balances
    for addr in &token_addresses {
        // Compute net balance from transfers: sum(incoming) - sum(outgoing)
        let balance_str = match sqlx::query_as::<_, (sqlx::types::BigDecimal,)>(
            r#"
            SELECT COALESCE(
                (SELECT COALESCE(SUM(value), 0) FROM history_erc20transfer
                 WHERE "to" = $1 AND address = $2)
                -
                (SELECT COALESCE(SUM(value), 0) FROM history_erc20transfer
                 WHERE _from = $1 AND address = $2)
            , 0)
            "#,
        )
        .bind(addr_bytes.as_slice())
        .bind(addr.as_slice())
        .fetch_one(state.db.as_ref())
        .await
        {
            Ok((val,)) => val.to_plain_string(),
            Err(_) => "0".to_string(),
        };

        let token_info = token_map.get(addr).map(|t| BalanceTokenInfo {
            name: t.name.clone(),
            symbol: t.symbol.clone(),
            decimals: t.decimals,
            logo_uri: t.logo_uri.clone(),
        });

        results.push(BalanceResponse {
            token_address: Some(to_checksum_hex(addr)),
            token: token_info,
            balance: balance_str,
        });
    }

    (StatusCode::OK, Json(results)).into_response()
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
