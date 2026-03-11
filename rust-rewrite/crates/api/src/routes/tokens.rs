use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    address::{parse_address, to_checksum_hex},
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    state::AppState,
};
use common::repositories::token::{TokenFilter, TokenRepo};

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TokenResponse {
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

fn token_to_response(t: &common::models::token::Token, logo_base_uri: Option<&str>) -> TokenResponse {
    TokenResponse {
        token_type: t.token_type().to_string(),
        address: to_checksum_hex(&t.address),
        name: t.name.clone(),
        symbol: t.symbol.clone(),
        decimals: t.decimals,
        logo_uri: t.get_full_logo_uri(logo_base_uri),
        trusted: t.trusted,
    }
}

/// Query parameters for GET /api/v1/tokens/
#[derive(Debug, Deserialize, Default)]
pub struct TokenListParams {
    pub name: Option<String>,
    pub address: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<i32>,
    pub decimals__lt: Option<i32>,
    pub decimals__gt: Option<i32>,
    pub search: Option<String>,
    pub ordering: Option<String>,
}

impl TokenListParams {
    fn to_filter(&self) -> TokenFilter {
        let address = self.address.as_deref().and_then(|a| parse_address(a).ok().map(|b| b.to_vec()));
        TokenFilter {
            name: self.name.clone(),
            address,
            symbol: self.symbol.clone(),
            decimals: self.decimals,
            decimals_lt: self.decimals__lt,
            decimals_gt: self.decimals__gt,
            search: self.search.clone(),
            ordering: self.ordering.clone(),
        }
    }
}

/// GET /api/v1/tokens/ — paginated token list with filtering/search/ordering
#[utoipa::path(
    get,
    path = "/api/v1/tokens/",
    tag = "tokens",
    params(
        ("name" = Option<String>, Query, description = "Filter by token name"),
        ("address" = Option<String>, Query, description = "Filter by token address"),
        ("symbol" = Option<String>, Query, description = "Filter by token symbol"),
        ("search" = Option<String>, Query, description = "Search tokens"),
        ("ordering" = Option<String>, Query, description = "Ordering field"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated token list", body = Object)
    )
)]
pub async fn list_tokens(
    State(state): State<AppState>,
    pagination: LimitOffset,
    Query(params): Query<TokenListParams>,
) -> impl IntoResponse {
    let repo = TokenRepo { pool: &state.db };
    let filter = params.to_filter();

    let count = match repo.count_filtered(&filter).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let tokens = match repo.list_filtered(pagination.limit, pagination.offset, &filter).await {
        Ok(t) => t,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let logo_base = state.config.tokens_logo_base_uri.as_str();
    let results: Vec<TokenResponse> = tokens.iter().map(|t| token_to_response(t, Some(logo_base))).collect();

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
#[utoipa::path(
    get,
    path = "/api/v1/tokens/{address}/",
    tag = "tokens",
    params(
        ("address" = String, Path, description = "Token address"),
    ),
    responses(
        (status = 200, description = "Token detail", body = TokenResponse),
        (status = 404, description = "Token not found"),
        (status = 422, description = "Invalid address"),
    )
)]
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
        Ok(Some(t)) => {
            let logo_base = state.config.tokens_logo_base_uri.as_str();
            (StatusCode::OK, Json(token_to_response(&t, Some(logo_base)))).into_response()
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

// ── D-8: Token lists ─────────────────────────────────────────────────────────

/// Row returned from `tokens_tokenlist` table.
#[derive(Debug, Clone, sqlx::FromRow)]
struct TokenListRow {
    #[allow(dead_code)]
    id: i64,
    url: String,
    description: String,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TokenListResponse {
    pub url: String,
    pub description: String,
}

/// GET /api/v1/tokens/lists/ — list of configured token list sources
#[utoipa::path(
    get,
    path = "/api/v1/tokens/lists/",
    tag = "tokens",
    responses(
        (status = 200, description = "List of token list sources", body = Vec<TokenListResponse>)
    )
)]
pub async fn token_lists(State(state): State<AppState>) -> impl IntoResponse {
    let result = sqlx::query_as::<_, TokenListRow>(
        "SELECT id, url, description FROM tokens_tokenlist ORDER BY id",
    )
    .fetch_all(&*state.db)
    .await;

    match result {
        Ok(rows) => {
            let response: Vec<TokenListResponse> = rows
                .into_iter()
                .map(|r| TokenListResponse {
                    url: r.url,
                    description: r.description,
                })
                .collect();
            (StatusCode::OK, Json(response)).into_response()
        }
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

    #[test]
    fn token_list_params_to_filter_defaults() {
        let params = TokenListParams::default();
        let filter = params.to_filter();
        assert!(filter.name.is_none());
        assert!(filter.search.is_none());
        assert!(filter.ordering.is_none());
    }

    #[test]
    fn token_list_params_to_filter_with_search() {
        let params = TokenListParams {
            search: Some("USDC".to_string()),
            ordering: Some("-name".to_string()),
            ..Default::default()
        };
        let filter = params.to_filter();
        assert_eq!(filter.search.as_deref(), Some("USDC"));
        assert_eq!(filter.ordering.as_deref(), Some("-name"));
    }

    // ── D-8: Token list response serialization ──────────────────────────

    #[test]
    fn token_list_response_serializes_correctly() {
        let resp = TokenListResponse {
            url: "https://tokens.coingecko.com/uniswap/all.json".to_string(),
            description: "Coingecko".to_string(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"url\""));
        assert!(json.contains("\"description\""));
        assert!(json.contains("Coingecko"));
    }

    #[test]
    fn token_list_response_vec_serializes_as_array() {
        let resp = vec![
            TokenListResponse {
                url: "https://example.com/list1.json".to_string(),
                description: "List 1".to_string(),
            },
            TokenListResponse {
                url: "https://example.com/list2.json".to_string(),
                description: "List 2".to_string(),
            },
        ];
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.is_array());
        assert_eq!(parsed.as_array().unwrap().len(), 2);
    }
}
