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
use common::repositories::token::TokenRepo;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenResponse {
    #[serde(rename = "type")]
    pub token_type: String,
    pub address: String,
    pub name: String,
    pub symbol: String,
    pub decimals: Option<i32>,
    pub logo_uri: Option<String>,
    pub trusted: bool,
}

fn token_to_response(t: &common::models::token::Token) -> TokenResponse {
    TokenResponse {
        token_type: t.token_type().to_string(),
        address: to_checksum_hex(&t.address),
        name: t.name.clone(),
        symbol: t.symbol.clone(),
        decimals: t.decimals,
        logo_uri: t.logo_uri.clone(),
        trusted: t.trusted,
    }
}

/// GET /api/v1/tokens/ — paginated token list
pub async fn list_tokens(
    State(state): State<AppState>,
    pagination: LimitOffset,
) -> impl IntoResponse {
    let repo = TokenRepo { pool: &state.db };

    let count = match repo.count().await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let tokens = match repo.list(pagination.limit, pagination.offset).await {
        Ok(t) => t,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let results: Vec<TokenResponse> = tokens.iter().map(token_to_response).collect();

    let page = Page::new(
        count,
        results,
        pagination.limit,
        pagination.offset,
        "/api/v1/tokens/",
    );

    (StatusCode::OK, Json(page)).into_response()
}

/// GET /api/v1/tokens/{address}/ — single token detail
pub async fn get_token(
    State(state): State<AppState>,
    Path(address): Path<String>,
) -> impl IntoResponse {
    let addr_bytes = match parse_address(&address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid ethereum address",
                vec![serde_json::Value::String(address)],
            )
            .into_response()
        }
    };

    let repo = TokenRepo { pool: &state.db };
    match repo.find_by_address(&addr_bytes).await {
        Ok(Some(t)) => (StatusCode::OK, Json(token_to_response(&t))).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_response_serializes_camel_case() {
        let resp = TokenResponse {
            token_type: "ERC20".to_string(),
            address: "0x0000000000000000000000000000000000000000".to_string(),
            name: "Test Token".to_string(),
            symbol: "TT".to_string(),
            decimals: Some(18),
            logo_uri: Some("https://example.com/logo.png".to_string()),
            trusted: true,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"logoUri\""));
        assert!(json.contains("\"decimals\""));
        assert!(json.contains("\"trusted\""));
        assert!(json.contains("\"type\":\"ERC20\""));
    }

    #[test]
    fn token_response_erc721_has_null_decimals() {
        let resp = TokenResponse {
            token_type: "ERC721".to_string(),
            address: "0x0000000000000000000000000000000000000000".to_string(),
            name: "CryptoKitties".to_string(),
            symbol: "CK".to_string(),
            decimals: None,
            logo_uri: None,
            trusted: false,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"type\":\"ERC721\""));
        assert!(json.contains("\"decimals\":null"));
    }
}
