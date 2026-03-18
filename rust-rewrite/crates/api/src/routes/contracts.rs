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
use common::repositories::contract::{ContractAbiRepo, ContractRepo};

// ─── Response types ──────────────────────────────────────────────────────────

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContractAbiResponse {
    pub id: i32,
    #[schema(value_type = Object)]
    pub abi: serde_json::Value,
    pub description: String,
    pub relevance: i16,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContractResponse {
    pub address: String,
    pub name: String,
    pub display_name: String,
    pub logo_uri: Option<String>,
    pub contract_abi: Option<ContractAbiResponse>,
    pub trusted_for_delegate_call: bool,
}

fn contract_to_response(
    c: &common::models::contract::Contract,
    abi: Option<&common::models::contract::ContractAbi>,
) -> ContractResponse {
    let logo_uri = if c.logo.is_empty() {
        None
    } else {
        Some(c.logo.clone())
    };
    ContractResponse {
        address: to_checksum_hex(&c.address),
        name: c.name.clone(),
        display_name: c.display_name.clone(),
        logo_uri,
        contract_abi: abi.map(|a| ContractAbiResponse {
            id: a.id,
            abi: a.abi.clone(),
            description: a.description.clone(),
            relevance: a.relevance,
        }),
        trusted_for_delegate_call: c.trusted_for_delegate_call,
    }
}

// ─── Query params ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractListParams {
    pub trusted_for_delegate_call: Option<bool>,
    /// Ordering field. Supports `address`, `name`, `-address`, `-name`. Default: `address`.
    pub ordering: Option<String>,
}

// ─── Handlers ────────────────────────────────────────────────────────────────

/// GET /api/v1/contracts/ — paginated contract list
#[utoipa::path(
    get,
    path = "/api/v1/contracts/",
    tag = "contracts",
    params(
        ("trustedForDelegateCall" = Option<bool>, Query, description = "Filter by trusted for delegate call"),
        ("ordering" = Option<String>, Query, description = "Ordering field (address, name, -address, -name)"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated contract list", body = Object)
    )
)]
pub async fn list_contracts(
    State(state): State<AppState>,
    pagination: LimitOffset,
    Query(params): Query<ContractListParams>,
) -> impl IntoResponse {
    let repo = ContractRepo { pool: &state.db };

    let count = match repo.count(params.trusted_for_delegate_call).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let contracts = match repo.list(pagination.limit, pagination.offset, params.trusted_for_delegate_call, params.ordering.as_deref()).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Batch-fetch ABIs for all contracts that have one
    let abi_repo = ContractAbiRepo { pool: &state.db };
    let results: Vec<ContractResponse> = {
        let mut responses = Vec::with_capacity(contracts.len());
        for c in &contracts {
            let abi = if let Some(abi_id) = c.contract_abi_id {
                abi_repo.find_by_id(abi_id).await.ok().flatten()
            } else {
                None
            };
            responses.push(contract_to_response(c, abi.as_ref()));
        }
        responses
    };

    let page = Page::new(
        count,
        results,
        pagination.limit,
        pagination.offset,
        "/api/v1/contracts/",
    );

    (StatusCode::OK, Json(page)).into_response()
}

/// GET /api/v1/contracts/{address}/ — single contract detail
#[utoipa::path(
    get,
    path = "/api/v1/contracts/{address}/",
    tag = "contracts",
    params(
        ("address" = String, Path, description = "Contract address"),
    ),
    responses(
        (status = 200, description = "Contract detail", body = ContractResponse),
        (status = 404, description = "Contract not found"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn get_contract(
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

    let repo = ContractRepo { pool: &state.db };
    match repo.find_by_address(&addr_bytes).await {
        Ok(Some(contract)) => {
            let abi_repo = ContractAbiRepo { pool: &state.db };
            let abi = if let Some(abi_id) = contract.contract_abi_id {
                abi_repo.find_by_id(abi_id).await.ok().flatten()
            } else {
                None
            };
            (StatusCode::OK, Json(contract_to_response(&contract, abi.as_ref()))).into_response()
        }
        Ok(None) => {
            // Return a default response with just the address, matching Django behavior
            let resp = ContractResponse {
                address: to_checksum_hex(&addr_bytes),
                name: String::new(),
                display_name: String::new(),
                logo_uri: None,
                contract_abi: None,
                trusted_for_delegate_call: false,
            };
            (StatusCode::OK, Json(resp)).into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

// ─── Data Decoder ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct DataDecoderRequest {
    pub data: String,
    #[serde(default)]
    pub to: Option<String>,
}

/// POST /api/v1/data-decoder/ — decode transaction calldata
#[utoipa::path(
    post,
    path = "/api/v1/data-decoder/",
    tag = "contracts",
    request_body = DataDecoderRequest,
    responses(
        (status = 200, description = "Decoded data", body = Object),
        (status = 404, description = "Cannot decode data"),
        (status = 422, description = "Invalid data format"),
    )
)]
pub async fn data_decoder(
    State(state): State<AppState>,
    Json(body): Json<DataDecoderRequest>,
) -> impl IntoResponse {
    // Validate data: must be hex, at least 4 bytes (8 hex chars + 0x prefix)
    let data_bytes = match decode_hex_field(&body.data) {
        Some(b) if b.len() >= 4 => b,
        _ => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({
                    "data": ["Invalid data format. Must be a hex string of at least 4 bytes."]
                })),
            )
                .into_response()
        }
    };

    // Parse optional `to` address
    let to_bytes = match &body.to {
        Some(addr_str) if !addr_str.is_empty() => {
            match parse_address(addr_str) {
                Ok(b) => Some(b.to_vec()),
                Err(_) => {
                    return (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(serde_json::json!({
                            "to": ["Invalid ethereum address"]
                        })),
                    )
                        .into_response()
                }
            }
        }
        _ => None,
    };

    // Build decoder: start with hardcoded ABIs, add DB ABIs
    let mut decoder = common::tx_decoder::create_default_decoder();

    // Load all ABIs from the database
    let abi_repo = ContractAbiRepo { pool: &state.db };
    if let Ok(db_abis) = abi_repo.all_ordered_by_relevance().await {
        for contract_abi in &db_abis {
            decoder.add_json_abi_value(&contract_abi.abi);
        }
    }

    // If `to` address provided, load its specific ABI for higher-priority matching
    if let Some(ref addr) = to_bytes {
        let contract_abi_repo = ContractAbiRepo { pool: &state.db };
        if let Ok(Some(contract_abi)) = contract_abi_repo.find_by_contract_address(addr).await {
            decoder.add_address_abi_value(addr, &contract_abi.abi);
        }
    }

    let decoded = decoder.get_data_decoded(
        &data_bytes,
        to_bytes.as_deref(),
    );

    match decoded {
        Some(dd) => (StatusCode::OK, Json(dd)).into_response(),
        None => (StatusCode::NOT_FOUND, Json(serde_json::Value::Null)).into_response(),
    }
}

fn decode_hex_field(s: &str) -> Option<Vec<u8>> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    hex::decode(s).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_response_serializes_camel_case() {
        let resp = ContractResponse {
            address: "0xd8dA6BF26964aF9D7eEd9e03E53415D37aA96045".to_string(),
            name: "Safe".to_string(),
            display_name: "Gnosis Safe".to_string(),
            logo_uri: None,
            contract_abi: Some(ContractAbiResponse {
                id: 1,
                abi: serde_json::json!([]),
                description: "test".to_string(),
                relevance: 100,
            }),
            trusted_for_delegate_call: true,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"trustedForDelegateCall\""));
        assert!(json.contains("\"displayName\""));
        assert!(json.contains("\"contractAbi\""));
        assert!(json.contains("\"logoUri\":null"));
    }

    #[test]
    fn contract_response_with_logo() {
        let resp = ContractResponse {
            address: "0x0000000000000000000000000000000000000000".to_string(),
            name: "Test".to_string(),
            display_name: "Test Contract".to_string(),
            logo_uri: Some("https://example.com/logo.png".to_string()),
            contract_abi: None,
            trusted_for_delegate_call: false,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"logoUri\":\"https://example.com/logo.png\""));
        assert!(json.contains("\"contractAbi\":null"));
    }

    #[test]
    fn data_decoder_request_deserializes() {
        let json = r#"{"data": "0x0d582f13", "to": "0x1234567890abcdef1234567890abcdef12345678"}"#;
        let req: DataDecoderRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.data, "0x0d582f13");
        assert!(req.to.is_some());
    }

    #[test]
    fn data_decoder_request_without_to() {
        let json = r#"{"data": "0x0d582f13"}"#;
        let req: DataDecoderRequest = serde_json::from_str(json).unwrap();
        assert!(req.to.is_none());
    }

    #[test]
    fn decode_hex_field_works() {
        assert_eq!(decode_hex_field("0xdead"), Some(vec![0xDE, 0xAD]));
        assert_eq!(decode_hex_field("dead"), Some(vec![0xDE, 0xAD]));
        assert_eq!(decode_hex_field("zzzz"), None);
    }
}
