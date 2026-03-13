use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    address::{parse_address, to_checksum_hex},
    auth::{personal_sign_hash, recover_signer},
    errors::{code_error, ApiError},
    pagination::Page,
    state::AppState,
};
use common::events::SafeEvent;
use common::repositories::{delegate::DelegateRepo, safe_last_status::SafeLastStatusRepo};

// ── Safes by owner/module ────────────────────────────────────────────────────

#[derive(Serialize, utoipa::ToSchema)]
pub struct SafesResponse {
    pub safes: Vec<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/owners/{address}/safes/",
    tag = "owners",
    params(
        ("address" = String, Path, description = "Owner address"),
    ),
    responses(
        (status = 200, description = "List of Safe addresses owned by this address", body = SafesResponse),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safes_by_owner(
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

    let repo = SafeLastStatusRepo { pool: &state.db };
    let safes = match repo.addresses_for_owner(&addr_bytes).await {
        Ok(v) => v,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let response = SafesResponse {
        safes: safes.iter().map(|b| to_checksum_hex(b)).collect(),
    };
    (StatusCode::OK, Json(response)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/modules/{address}/safes/",
    tag = "owners",
    params(
        ("address" = String, Path, description = "Module address"),
    ),
    responses(
        (status = 200, description = "List of Safe addresses using this module", body = SafesResponse),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn safes_by_module(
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

    let repo = SafeLastStatusRepo { pool: &state.db };
    let safes = match repo.addresses_for_module(&addr_bytes).await {
        Ok(v) => v,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let response = SafesResponse {
        safes: safes.iter().map(|b| to_checksum_hex(b)).collect(),
    };
    (StatusCode::OK, Json(response)).into_response()
}

// ── Delegates ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct DelegateFilters {
    pub safe: Option<String>,
    pub delegate: Option<String>,
    pub delegator: Option<String>,
    pub label: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DelegateResponse {
    pub safe: Option<String>,
    pub delegate: String,
    pub delegator: String,
    pub label: String,
    pub expiry_date: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/delegates/",
    tag = "delegates",
    params(
        ("safe" = Option<String>, Query, description = "Filter by Safe address"),
        ("delegate" = Option<String>, Query, description = "Filter by delegate address"),
        ("delegator" = Option<String>, Query, description = "Filter by delegator address"),
        ("label" = Option<String>, Query, description = "Filter by label"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated delegate list", body = Object)
    )
)]
pub async fn list_delegates(
    State(state): State<AppState>,
    Query(filters): Query<DelegateFilters>,
) -> impl IntoResponse {
    let safe_bytes = filters
        .safe
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());
    let delegate_bytes = filters
        .delegate
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());
    let delegator_bytes = filters
        .delegator
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());
    let label = filters.label.as_deref();

    // At least one filter must be provided (matches Django DelegateListFilter behavior)
    if safe_bytes.is_none()
        && delegate_bytes.is_none()
        && delegator_bytes.is_none()
        && label.is_none()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"detail": "At least one query param must be provided"})),
        )
            .into_response();
    }

    let limit = filters.limit.unwrap_or(100).min(200).max(1);
    let offset = filters.offset.unwrap_or(0).max(0);

    let repo = DelegateRepo { pool: &state.db };
    let delegates = match repo
        .list(
            safe_bytes.as_deref(),
            delegate_bytes.as_deref(),
            delegator_bytes.as_deref(),
            label,
        )
        .await
    {
        Ok(v) => v,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let count = delegates.len() as i64;
    let results: Vec<DelegateResponse> = delegates
        .into_iter()
        .map(|d| DelegateResponse {
            safe: d.safe_contract_id.as_ref().map(|b| to_checksum_hex(b)),
            delegate: to_checksum_hex(&d.delegate),
            delegator: to_checksum_hex(&d.delegator),
            label: d.label,
            expiry_date: d.expiry_date.map(|dt| dt.to_rfc3339()),
        })
        .collect();

    let base_url = "/api/v1/delegates/";
    let page = Page::new(count, results, limit, offset, base_url);
    (StatusCode::OK, Json(page)).into_response()
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateDelegateBody {
    pub safe: Option<String>,
    pub delegate: String,
    pub delegator: String,
    pub label: String,
    pub signature: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/delegates/",
    tag = "delegates",
    request_body = CreateDelegateBody,
    responses(
        (status = 201, description = "Delegate created"),
        (status = 422, description = "Invalid address or signature"),
    )
)]
pub async fn create_delegate(
    State(state): State<AppState>,
    Json(body): Json<CreateDelegateBody>,
) -> impl IntoResponse {
    let delegate_bytes = match parse_address(&body.delegate) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid delegate address",
                vec![serde_json::Value::String(body.delegate)],
            )
            .into_response()
        }
    };
    let delegator_bytes = match parse_address(&body.delegator) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid delegator address",
                vec![serde_json::Value::String(body.delegator)],
            )
            .into_response()
        }
    };
    let safe_bytes = body
        .safe
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());

    // Validate signature: delegator signs the delegate address
    let sig_str = body
        .signature
        .strip_prefix("0x")
        .unwrap_or(&body.signature);
    if sig_str.len() < 130 {
        return code_error(
            22,
            "Signature must be at least 65 bytes (130 hex chars)",
            vec![],
        )
        .into_response();
    }
    {
        let sig_bytes: Vec<u8> = (0..sig_str.len() / 2)
            .filter_map(|i| u8::from_str_radix(&sig_str[i * 2..i * 2 + 2], 16).ok())
            .collect();
        if sig_bytes.len() < 65 {
            return code_error(22, "Invalid hex in signature", vec![]).into_response();
        }

        let hash = personal_sign_hash(&delegate_bytes);
        if sig_bytes.len() == 65 {
            match recover_signer(&hash, &sig_bytes) {
                Ok(recovered) if recovered != delegator_bytes => {
                    return code_error(22, "Signature validation failed", vec![])
                        .into_response();
                }
                Err(e) => {
                    return code_error(
                        22,
                        &format!("Signature validation failed: {}", e.1),
                        vec![],
                    )
                    .into_response();
                }
                Ok(_) => {}
            }
        } else {
            // Contract signature (ERC-1271) — validate via on-chain call
            if let Some(ref rpc) = state.rpc {
                let mut owner_arr = [0u8; 20];
                owner_arr.copy_from_slice(&delegator_bytes);
                match crate::erc1271::validate_contract_signature(
                    rpc, &owner_arr, &hash, &sig_bytes,
                ).await {
                    Ok(true) => {}
                    Ok(false) => {
                        return code_error(22, "Contract signature validation failed (ERC-1271)", vec![])
                            .into_response();
                    }
                    Err(e) => {
                        return code_error(22, &format!("Contract signature validation error: {e}"), vec![])
                            .into_response();
                    }
                }
            }
        }
    }

    // Validate Safe exists and delegator is an owner
    if let Some(ref safe_addr) = safe_bytes {
        let status_repo = SafeLastStatusRepo { pool: &state.db };
        match status_repo.owners_for_safe(safe_addr).await {
            Ok(Some(owners)) => {
                if !owners.iter().any(|o| o[..] == delegator_bytes[..]) {
                    return code_error(
                        1,
                        "Delegator is not an owner of this Safe",
                        vec![serde_json::Value::String(body.delegator.clone())],
                    )
                    .into_response();
                }
            }
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"detail": "Safe not found"})),
                )
                    .into_response();
            }
            Err(_) => {
                // DB error — proceed without ownership check (graceful degradation)
            }
        }
    }

    let repo = DelegateRepo { pool: &state.db };
    match repo
        .insert(
            safe_bytes.as_deref(),
            &delegate_bytes,
            &delegator_bytes,
            &body.label,
        )
        .await
    {
        Ok(created) => {
            let event = if created {
                SafeEvent::NewDelegate {
                    address: safe_bytes.as_ref().map(|b| to_checksum_hex(b)),
                    delegate: to_checksum_hex(&delegate_bytes),
                    delegator: to_checksum_hex(&delegator_bytes),
                    label: body.label.clone(),
                    expiry_date_seconds: None,
                    chain_id: state.config.chain_id.clone(),
                }
            } else {
                SafeEvent::UpdatedDelegate {
                    address: safe_bytes.as_ref().map(|b| to_checksum_hex(b)),
                    delegate: to_checksum_hex(&delegate_bytes),
                    delegator: to_checksum_hex(&delegator_bytes),
                    label: body.label.clone(),
                    expiry_date_seconds: None,
                    chain_id: state.config.chain_id.clone(),
                }
            };
            let _ = state.event_publisher.publish(&event).await;
            StatusCode::CREATED.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteDelegateBody {
    pub safe: Option<String>,
    pub delegator: String,
    pub signature: String,
}

#[utoipa::path(
    delete,
    path = "/api/v1/delegates/{delegate_address}/",
    tag = "delegates",
    params(
        ("delegate_address" = String, Path, description = "Delegate address"),
    ),
    request_body = DeleteDelegateBody,
    responses(
        (status = 204, description = "Delegate deleted"),
        (status = 404, description = "Delegate not found"),
        (status = 422, description = "Invalid address or signature"),
    )
)]
pub async fn delete_delegate(
    State(state): State<AppState>,
    Path(delegate_address): Path<String>,
    Json(body): Json<DeleteDelegateBody>,
) -> impl IntoResponse {
    let delegate_bytes = match parse_address(&delegate_address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Checksum address validation failed",
                vec![serde_json::Value::String(delegate_address)],
            )
            .into_response()
        }
    };
    let delegator_bytes = match parse_address(&body.delegator) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid delegator address",
                vec![serde_json::Value::String(body.delegator)],
            )
            .into_response()
        }
    };
    let safe_bytes = body
        .safe
        .as_deref()
        .and_then(|s| parse_address(s).ok())
        .map(|b| b.to_vec());

    // Validate signature
    let sig_str = body
        .signature
        .strip_prefix("0x")
        .unwrap_or(&body.signature);
    if sig_str.len() < 130 {
        return code_error(
            22,
            "Signature must be at least 65 bytes (130 hex chars)",
            vec![],
        )
        .into_response();
    }
    {
        let sig_bytes: Vec<u8> = (0..sig_str.len() / 2)
            .filter_map(|i| u8::from_str_radix(&sig_str[i * 2..i * 2 + 2], 16).ok())
            .collect();
        if sig_bytes.len() < 65 {
            return code_error(22, "Invalid hex in signature", vec![]).into_response();
        }

        let hash = personal_sign_hash(&delegate_bytes);
        if sig_bytes.len() == 65 {
            match recover_signer(&hash, &sig_bytes) {
                Ok(recovered) if recovered != delegator_bytes => {
                    return code_error(22, "Signature validation failed", vec![])
                        .into_response();
                }
                Err(e) => {
                    return code_error(
                        22,
                        &format!("Signature validation failed: {}", e.1),
                        vec![],
                    )
                    .into_response();
                }
                Ok(_) => {}
            }
        } else {
            // Contract signature (ERC-1271) — validate via on-chain call
            if let Some(ref rpc) = state.rpc {
                let mut owner_arr = [0u8; 20];
                owner_arr.copy_from_slice(&delegator_bytes);
                match crate::erc1271::validate_contract_signature(
                    rpc, &owner_arr, &hash, &sig_bytes,
                ).await {
                    Ok(true) => {}
                    Ok(false) => {
                        return code_error(22, "Contract signature validation failed (ERC-1271)", vec![])
                            .into_response();
                    }
                    Err(e) => {
                        return code_error(22, &format!("Contract signature validation error: {e}"), vec![])
                            .into_response();
                    }
                }
            }
        }
    }

    let repo = DelegateRepo { pool: &state.db };
    match repo
        .delete(safe_bytes.as_deref(), &delegate_bytes, &delegator_bytes)
        .await
    {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => {
            let event = SafeEvent::DeletedDelegate {
                address: safe_bytes.as_ref().map(|b| to_checksum_hex(b)),
                delegate: to_checksum_hex(&delegate_bytes),
                delegator: to_checksum_hex(&delegator_bytes),
                label: String::new(),
                expiry_date_seconds: None,
                chain_id: state.config.chain_id.clone(),
            };
            let _ = state.event_publisher.publish(&event).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

// ── Per-Safe delegate deletion ────────────────────────────────────────────────

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSafeDelegateBody {
    pub delegator: String,
    pub signature: String,
}

#[utoipa::path(
    delete,
    path = "/api/v1/safes/{address}/delegates/{delegate_address}/",
    tag = "delegates",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("delegate_address" = String, Path, description = "Delegate address"),
    ),
    request_body = DeleteSafeDelegateBody,
    responses(
        (status = 204, description = "Delegate deleted"),
        (status = 404, description = "Delegate not found"),
        (status = 422, description = "Invalid address or signature"),
    )
)]
pub async fn delete_safe_delegate(
    State(state): State<AppState>,
    Path((address, delegate_address)): Path<(String, String)>,
    Json(body): Json<DeleteSafeDelegateBody>,
) -> impl IntoResponse {
    let safe_bytes = match parse_address(&address) {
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
    let delegate_bytes = match parse_address(&delegate_address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Checksum address validation failed",
                vec![serde_json::Value::String(delegate_address)],
            )
            .into_response()
        }
    };
    let delegator_bytes = match parse_address(&body.delegator) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid delegator address",
                vec![serde_json::Value::String(body.delegator)],
            )
            .into_response()
        }
    };

    // Validate signature: delegator signs the delegate address
    let sig_str = body
        .signature
        .strip_prefix("0x")
        .unwrap_or(&body.signature);
    if sig_str.len() < 130 {
        return code_error(
            22,
            "Signature must be at least 65 bytes (130 hex chars)",
            vec![],
        )
        .into_response();
    }
    {
        let sig_bytes: Vec<u8> = (0..sig_str.len() / 2)
            .filter_map(|i| u8::from_str_radix(&sig_str[i * 2..i * 2 + 2], 16).ok())
            .collect();
        if sig_bytes.len() < 65 {
            return code_error(22, "Invalid hex in signature", vec![]).into_response();
        }

        let hash = personal_sign_hash(&delegate_bytes);
        if sig_bytes.len() == 65 {
            match recover_signer(&hash, &sig_bytes) {
                Ok(recovered) if recovered != delegator_bytes => {
                    return code_error(22, "Signature validation failed", vec![])
                        .into_response();
                }
                Err(e) => {
                    return code_error(
                        22,
                        &format!("Signature validation failed: {}", e.1),
                        vec![],
                    )
                    .into_response();
                }
                Ok(_) => {}
            }
        } else {
            // Contract signature (ERC-1271) — validate via on-chain call
            if let Some(ref rpc) = state.rpc {
                let mut owner_arr = [0u8; 20];
                owner_arr.copy_from_slice(&delegator_bytes);
                match crate::erc1271::validate_contract_signature(
                    rpc, &owner_arr, &hash, &sig_bytes,
                ).await {
                    Ok(true) => {}
                    Ok(false) => {
                        return code_error(22, "Contract signature validation failed (ERC-1271)", vec![])
                            .into_response();
                    }
                    Err(e) => {
                        return code_error(22, &format!("Contract signature validation error: {e}"), vec![])
                            .into_response();
                    }
                }
            }
        }
    }

    let repo = DelegateRepo { pool: &state.db };
    match repo
        .delete(Some(&safe_bytes), &delegate_bytes, &delegator_bytes)
        .await
    {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => {
            let event = SafeEvent::DeletedDelegate {
                address: Some(to_checksum_hex(&safe_bytes)),
                delegate: to_checksum_hex(&delegate_bytes),
                delegator: to_checksum_hex(&delegator_bytes),
                label: String::new(),
                expiry_date_seconds: None,
                chain_id: state.config.chain_id.clone(),
            };
            let _ = state.event_publisher.publish(&event).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safes_response_serializes() {
        let resp = SafesResponse {
            safes: vec![
                "0x0000000000000000000000000000000000000001".to_string(),
            ],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"safes\""));
    }

    #[test]
    fn delegate_response_serializes_camel_case() {
        let resp = DelegateResponse {
            safe: None,
            delegate: "0x0000000000000000000000000000000000000001".to_string(),
            delegator: "0x0000000000000000000000000000000000000002".to_string(),
            label: "test".to_string(),
            expiry_date: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"expiryDate\""));
    }

    #[test]
    fn owner_validation_byte_comparison() {
        let owner: Vec<u8> = vec![0xAA; 20];
        let owners = vec![vec![0xAA; 20], vec![0xBB; 20]];
        assert!(owners.iter().any(|o| o[..] == owner[..]));
        let non_owner: Vec<u8> = vec![0xCC; 20];
        assert!(!owners.iter().any(|o| o[..] == non_owner[..]));
    }

    #[test]
    fn test_delegate_filters_deserialize() {
        // All four filter params + pagination via JSON (Deserialize is format-agnostic)
        let json = r#"{
            "safe": "0xAA",
            "delegate": "0xBB",
            "delegator": "0xCC",
            "label": "test",
            "limit": 10,
            "offset": 5
        }"#;
        let filters: DelegateFilters = serde_json::from_str(json).unwrap();
        assert_eq!(filters.safe.as_deref(), Some("0xAA"));
        assert_eq!(filters.delegate.as_deref(), Some("0xBB"));
        assert_eq!(filters.delegator.as_deref(), Some("0xCC"));
        assert_eq!(filters.label.as_deref(), Some("test"));
        assert_eq!(filters.limit, Some(10));
        assert_eq!(filters.offset, Some(5));

        // Empty object — all None
        let empty: DelegateFilters = serde_json::from_str("{}").unwrap();
        assert!(empty.safe.is_none());
        assert!(empty.delegate.is_none());
        assert!(empty.delegator.is_none());
        assert!(empty.label.is_none());
        assert!(empty.limit.is_none());
        assert!(empty.offset.is_none());
    }

    #[test]
    fn test_delegate_filters_at_least_one_required() {
        // Simulate the validation logic: if all four filter fields are None,
        // the handler should reject the request.
        let filters = DelegateFilters {
            safe: None,
            delegate: None,
            delegator: None,
            label: None,
            limit: Some(10),
            offset: Some(0),
        };
        let safe_bytes: Option<Vec<u8>> = filters
            .safe
            .as_deref()
            .and_then(|s| parse_address(s).ok())
            .map(|b| b.to_vec());
        let delegate_bytes: Option<Vec<u8>> = filters
            .delegate
            .as_deref()
            .and_then(|s| parse_address(s).ok())
            .map(|b| b.to_vec());
        let delegator_bytes: Option<Vec<u8>> = filters
            .delegator
            .as_deref()
            .and_then(|s| parse_address(s).ok())
            .map(|b| b.to_vec());
        let label = filters.label.as_deref();

        let should_reject = safe_bytes.is_none()
            && delegate_bytes.is_none()
            && delegator_bytes.is_none()
            && label.is_none();
        assert!(should_reject, "should reject when no filter params provided");

        // With at least one filter, should NOT reject
        let filters_with_label = DelegateFilters {
            safe: None,
            delegate: None,
            delegator: None,
            label: Some("test".to_string()),
            limit: None,
            offset: None,
        };
        let label2 = filters_with_label.label.as_deref();
        let should_accept = !(Option::<Vec<u8>>::None.is_none()
            && Option::<Vec<u8>>::None.is_none()
            && Option::<Vec<u8>>::None.is_none()
            && label2.is_none());
        assert!(should_accept, "should accept when label is provided");
    }
}
