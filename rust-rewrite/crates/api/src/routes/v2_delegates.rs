use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    address::{parse_address, to_checksum_hex},
    auth::{delegate_eip712_hash, recover_signer},
    errors::{code_error, ApiError},
    pagination::Page,
    state::AppState,
};
use common::events::SafeEvent;
use common::repositories::{
    delegate::DelegateRepo, safe_contract::SafeContractRepo,
    safe_last_status::SafeLastStatusRepo,
};

// ── Shared helpers ───────────────────────────────────────────────────────────

/// Parse a hex-encoded signature string (with optional `0x` prefix) into 65 raw bytes.
fn parse_signature(sig_hex: &str) -> Result<Vec<u8>, (StatusCode, Json<serde_json::Value>)> {
    let sig_str = sig_hex.strip_prefix("0x").unwrap_or(sig_hex);
    if sig_str.len() != 130 {
        return Err(code_error(
            22,
            "Signature must be 65 bytes (130 hex chars)",
            vec![],
        ));
    }
    let mut sig_bytes = vec![0u8; 65];
    for (i, chunk) in sig_str.as_bytes().chunks(2).enumerate() {
        let byte_str = std::str::from_utf8(chunk).unwrap_or("zz");
        match u8::from_str_radix(byte_str, 16) {
            Ok(b) => sig_bytes[i] = b,
            Err(_) => {
                return Err(code_error(
                    22,
                    "Invalid hex in signature",
                    vec![],
                ));
            }
        }
    }
    Ok(sig_bytes)
}

/// Validate an EIP-712 delegate signature by trying 4 combinations:
/// (current_totp, previous_totp) x (with_chain_id, without_chain_id).
///
/// Returns the recovered signer address if any combination matches.
fn validate_eip712_delegate_signature(
    delegate_address: &[u8; 20],
    sig_bytes: &[u8],
    chain_id: u64,
) -> Result<[u8; 20], ApiError> {
    let chain_id_parsed: u64 = chain_id;

    // Try 4 combinations
    let combinations: [(bool, Option<u64>); 4] = [
        (false, Some(chain_id_parsed)),
        (false, None),
        (true, Some(chain_id_parsed)),
        (true, None),
    ];

    for (previous_totp, cid) in &combinations {
        let hash = delegate_eip712_hash(delegate_address, *cid, *previous_totp);
        if let Ok(recovered) = recover_signer(&hash, sig_bytes) {
            return Ok(recovered);
        }
    }

    Err(ApiError(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Could not recover a valid signer from the EIP-712 signature".to_string(),
    ))
}

// ── Request/Response types ───────────────────────────────────────────────────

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

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateDelegateBody {
    pub safe: Option<String>,
    pub delegate: String,
    pub delegator: String,
    pub signature: String,
    pub label: String,
    pub expiry_date: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteDelegateBody {
    pub safe: Option<String>,
    pub delegator: String,
    pub signature: String,
}

// ── E-5: GET /api/v2/delegates/ ──────────────────────────────────────────────

#[utoipa::path(
    get,
    path = "/api/v2/delegates/",
    tag = "v2-delegates",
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

    // At least one filter must be provided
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

    let base_url = "/api/v2/delegates/";
    let page = Page::new(count, results, limit, offset, base_url);
    (StatusCode::OK, Json(page)).into_response()
}

// ── E-6: POST /api/v2/delegates/ ─────────────────────────────────────────────

#[utoipa::path(
    post,
    path = "/api/v2/delegates/",
    tag = "v2-delegates",
    request_body = CreateDelegateBody,
    responses(
        (status = 202, description = "Delegate created/updated"),
        (status = 400, description = "Bad request"),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid address or signature"),
    )
)]
pub async fn create_delegate(
    State(state): State<AppState>,
    Json(body): Json<CreateDelegateBody>,
) -> impl IntoResponse {
    // ── Parse addresses ──────────────────────────────────────────────────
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
    let safe_bytes = match body.safe.as_deref() {
        Some(s) => match parse_address(s) {
            Ok(b) => Some(b.to_vec()),
            Err(_) => {
                return code_error(
                    1,
                    "Invalid safe address",
                    vec![serde_json::Value::String(s.to_string())],
                )
                .into_response()
            }
        },
        None => None,
    };

    // ── Parse and validate expiry_date ───────────────────────────────────
    let expiry_date: Option<DateTime<Utc>> = match body.expiry_date.as_deref() {
        Some(s) if !s.is_empty() => match s.parse::<DateTime<Utc>>() {
            Ok(dt) => {
                if dt <= Utc::now() {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({"detail": "expiry_date must be in the future"})),
                    )
                        .into_response();
                }
                Some(dt)
            }
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"detail": "Invalid expiry_date format. Use ISO 8601."})),
                )
                    .into_response();
            }
        },
        _ => None,
    };

    // ── Parse signature ──────────────────────────────────────────────────
    let sig_bytes = match parse_signature(&body.signature) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };

    // ── Validate EIP-712 signature ───────────────────────────────────────
    let chain_id: u64 = state.config.chain_id.parse().unwrap_or(1);
    let recovered = match validate_eip712_delegate_signature(
        &delegate_bytes,
        &sig_bytes,
        chain_id,
    ) {
        Ok(r) => r,
        Err(_) => {
            return code_error(22, "Signature validation failed", vec![]).into_response();
        }
    };

    if recovered != delegator_bytes {
        return code_error(22, "Signature validation failed", vec![]).into_response();
    }

    // ── Validate Safe exists and delegator is an owner (if safe provided) ─
    if let Some(ref safe_addr) = safe_bytes {
        // Check Safe exists in history_safecontract
        let contract_repo = SafeContractRepo { pool: &state.db };
        match contract_repo.find_by_address(safe_addr).await {
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"detail": "Safe not found"})),
                )
                    .into_response();
            }
            Err(e) => {
                return ApiError::internal(&e.to_string()).into_response();
            }
            Ok(Some(_)) => {}
        }

        // Check delegator is an owner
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
            Err(e) => {
                return ApiError::internal(&e.to_string()).into_response();
            }
        }
    }

    // ── Upsert delegate ──────────────────────────────────────────────────
    let repo = DelegateRepo { pool: &state.db };
    match repo
        .upsert(
            safe_bytes.as_deref(),
            &delegate_bytes,
            &delegator_bytes,
            &body.label,
            expiry_date,
        )
        .await
    {
        Ok(created) => {
            let expiry_secs = expiry_date.map(|dt| dt.timestamp());
            let event = if created {
                SafeEvent::NewDelegate {
                    address: safe_bytes.as_ref().map(|b| to_checksum_hex(b)),
                    delegate: to_checksum_hex(&delegate_bytes),
                    delegator: to_checksum_hex(&delegator_bytes),
                    label: body.label.clone(),
                    expiry_date_seconds: expiry_secs,
                    chain_id: state.config.chain_id.clone(),
                }
            } else {
                SafeEvent::UpdatedDelegate {
                    address: safe_bytes.as_ref().map(|b| to_checksum_hex(b)),
                    delegate: to_checksum_hex(&delegate_bytes),
                    delegator: to_checksum_hex(&delegator_bytes),
                    label: body.label.clone(),
                    expiry_date_seconds: expiry_secs,
                    chain_id: state.config.chain_id.clone(),
                }
            };
            let _ = state.event_publisher.publish(&event).await;
            StatusCode::ACCEPTED.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

// ── E-7: DELETE /api/v2/delegates/{delegate_address}/ ────────────────────────

#[utoipa::path(
    delete,
    path = "/api/v2/delegates/{delegate_address}/",
    tag = "v2-delegates",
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
    // ── Parse addresses ──────────────────────────────────────────────────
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
    let safe_bytes = match body.safe.as_deref() {
        Some(s) => match parse_address(s) {
            Ok(b) => Some(b.to_vec()),
            Err(_) => {
                return code_error(
                    1,
                    "Invalid safe address",
                    vec![serde_json::Value::String(s.to_string())],
                )
                .into_response()
            }
        },
        None => None,
    };

    // ── Parse signature ──────────────────────────────────────────────────
    let sig_bytes = match parse_signature(&body.signature) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };

    // ── Validate EIP-712 signature ───────────────────────────────────────
    // For DELETE, the signer can be either the delegator OR the delegate itself.
    let chain_id: u64 = state.config.chain_id.parse().unwrap_or(1);
    let recovered = match validate_eip712_delegate_signature(
        &delegate_bytes,
        &sig_bytes,
        chain_id,
    ) {
        Ok(r) => r,
        Err(_) => {
            return code_error(22, "Signature validation failed", vec![]).into_response();
        }
    };

    // Signer must be either the delegator or the delegate
    if recovered != delegator_bytes && recovered != delegate_bytes {
        return code_error(22, "Signature validation failed", vec![]).into_response();
    }

    // ── Delete delegate ──────────────────────────────────────────────────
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegate_response_serializes_camel_case() {
        let resp = DelegateResponse {
            safe: Some("0x0000000000000000000000000000000000000001".to_string()),
            delegate: "0x0000000000000000000000000000000000000002".to_string(),
            delegator: "0x0000000000000000000000000000000000000003".to_string(),
            label: "test-delegate".to_string(),
            expiry_date: Some("2027-01-01T00:00:00+00:00".to_string()),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"expiryDate\""), "Should use camelCase: {json}");
        assert!(
            !json.contains("\"expiry_date\""),
            "Should not use snake_case: {json}"
        );
    }

    #[test]
    fn delegate_response_serializes_null_safe() {
        let resp = DelegateResponse {
            safe: None,
            delegate: "0x0000000000000000000000000000000000000001".to_string(),
            delegator: "0x0000000000000000000000000000000000000002".to_string(),
            label: "global".to_string(),
            expiry_date: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"safe\":null"), "safe should be null: {json}");
    }

    #[test]
    fn create_delegate_body_deserializes_camel_case() {
        let json = r#"{
            "safe": "0x0000000000000000000000000000000000000001",
            "delegate": "0x0000000000000000000000000000000000000002",
            "delegator": "0x0000000000000000000000000000000000000003",
            "signature": "0xabcd",
            "label": "test",
            "expiryDate": "2027-01-01T00:00:00Z"
        }"#;
        let body: CreateDelegateBody = serde_json::from_str(json).unwrap();
        assert_eq!(body.delegate, "0x0000000000000000000000000000000000000002");
        assert_eq!(body.label, "test");
        assert_eq!(
            body.expiry_date.as_deref(),
            Some("2027-01-01T00:00:00Z")
        );
    }

    #[test]
    fn create_delegate_body_deserializes_without_optional_fields() {
        let json = r#"{
            "delegate": "0x0000000000000000000000000000000000000002",
            "delegator": "0x0000000000000000000000000000000000000003",
            "signature": "0xabcd",
            "label": "test"
        }"#;
        let body: CreateDelegateBody = serde_json::from_str(json).unwrap();
        assert!(body.safe.is_none());
        assert!(body.expiry_date.is_none());
    }

    #[test]
    fn delete_delegate_body_deserializes_camel_case() {
        let json = r#"{
            "safe": "0x0000000000000000000000000000000000000001",
            "delegator": "0x0000000000000000000000000000000000000003",
            "signature": "0xabcd"
        }"#;
        let body: DeleteDelegateBody = serde_json::from_str(json).unwrap();
        assert_eq!(
            body.safe.as_deref(),
            Some("0x0000000000000000000000000000000000000001")
        );
        assert_eq!(body.delegator, "0x0000000000000000000000000000000000000003");
    }

    #[test]
    fn delete_delegate_body_deserializes_without_safe() {
        let json = r#"{
            "delegator": "0x0000000000000000000000000000000000000003",
            "signature": "0xabcd"
        }"#;
        let body: DeleteDelegateBody = serde_json::from_str(json).unwrap();
        assert!(body.safe.is_none());
    }

    #[test]
    fn parse_signature_valid() {
        let hex_sig = "0x".to_string() + &"ab".repeat(65);
        let result = parse_signature(&hex_sig);
        assert!(result.is_ok());
        let bytes = result.unwrap();
        assert_eq!(bytes.len(), 65);
        assert!(bytes.iter().all(|&b| b == 0xab));
    }

    #[test]
    fn parse_signature_without_0x_prefix() {
        let hex_sig = "ab".repeat(65);
        let result = parse_signature(&hex_sig);
        assert!(result.is_ok());
    }

    #[test]
    fn parse_signature_wrong_length() {
        let result = parse_signature("0xabcd");
        assert!(result.is_err());
    }

    #[test]
    fn parse_signature_invalid_hex() {
        let hex_sig = "0x".to_string() + &"zz".repeat(65);
        let result = parse_signature(&hex_sig);
        assert!(result.is_err());
    }

    #[test]
    fn delegate_filters_deserialize_all_fields() {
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
        assert_eq!(filters.limit, Some(10));
        assert_eq!(filters.offset, Some(5));
    }

    #[test]
    fn delegate_filters_deserialize_empty() {
        let empty: DelegateFilters = serde_json::from_str("{}").unwrap();
        assert!(empty.safe.is_none());
        assert!(empty.delegate.is_none());
        assert!(empty.delegator.is_none());
        assert!(empty.label.is_none());
    }
}
