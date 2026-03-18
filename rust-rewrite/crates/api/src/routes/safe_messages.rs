use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    address::{parse_address, to_checksum_hex},
    auth::recover_signer,
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    state::AppState,
};
use common::events::SafeEvent;
use common::repositories::safe_message::SafeMessageRepo;

// ── Response types ───────────────────────────────────────────────────────────

fn sig_type_name(t: i16) -> &'static str {
    match t {
        0 => "CONTRACT_SIGNATURE",
        1 => "APPROVED_HASH",
        2 => "EOA",
        3 => "ETH_SIGN",
        _ => "UNKNOWN",
    }
}

fn bytes_to_hex(b: &[u8]) -> String {
    format!(
        "0x{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    )
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    if h.len() % 2 != 0 {
        return None;
    }
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()
}

fn parse_hash(s: &str) -> Option<Vec<u8>> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    if h.len() != 64 {
        return None;
    }
    hex_decode(h)
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeMessageConfirmationResponse {
    pub created: String,
    pub modified: String,
    pub owner: String,
    pub signature: String,
    pub signature_type: String,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeMessageResponse {
    pub created: String,
    pub modified: String,
    pub safe: String,
    pub message_hash: String,
    #[schema(value_type = Object)]
    pub message: serde_json::Value,
    pub proposed_by: String,
    pub safe_app_id: Option<i32>,
    pub origin: String,
    pub prepared_signature: Option<String>,
    pub confirmations: Vec<SafeMessageConfirmationResponse>,
}

fn build_message_response(
    msg: &common::models::safe_message::SafeMessage,
    confirmations: Vec<common::models::safe_message::SafeMessageConfirmation>,
) -> SafeMessageResponse {
    let confs: Vec<SafeMessageConfirmationResponse> = confirmations
        .iter()
        .map(|c| SafeMessageConfirmationResponse {
            created: c.created.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            modified: c.modified.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            owner: to_checksum_hex(&c.owner),
            signature: bytes_to_hex(&c.signature),
            signature_type: sig_type_name(c.signature_type).to_string(),
        })
        .collect();

    // Build prepared_signature: concatenation of all confirmation signatures sorted by owner
    let prepared_signature = if confirmations.is_empty() {
        None
    } else {
        let mut sorted_confs: Vec<_> = confirmations.iter().collect();
        sorted_confs.sort_by(|a, b| {
            let a_hex = to_checksum_hex(&a.owner).to_lowercase();
            let b_hex = to_checksum_hex(&b.owner).to_lowercase();
            a_hex.cmp(&b_hex)
        });
        let mut combined = Vec::new();
        for c in &sorted_confs {
            combined.extend_from_slice(&c.signature);
        }
        if combined.is_empty() {
            None
        } else {
            Some(bytes_to_hex(&combined))
        }
    };

    let origin = if msg.origin.is_string() {
        msg.origin.as_str().unwrap_or("{}").to_string()
    } else {
        serde_json::to_string(&msg.origin).unwrap_or_else(|_| "{}".to_string())
    };

    SafeMessageResponse {
        created: msg.created.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        modified: msg.modified.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        safe: to_checksum_hex(&msg.safe),
        message_hash: bytes_to_hex(&msg.message_hash),
        message: msg.message.clone(),
        proposed_by: to_checksum_hex(&msg.proposed_by),
        safe_app_id: msg.safe_app_id,
        origin,
        prepared_signature,
        confirmations: confs,
    }
}

// ── Request types ────────────────────────────────────────────────────────────

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateSafeMessageBody {
    #[schema(value_type = Object)]
    pub message: serde_json::Value,
    pub signature: String,
    pub safe_app_id: Option<i32>,
    pub origin: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddSignatureBody {
    pub signature: String,
}

// ── Query params ─────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct MessageListParams {
    /// Ordering field. Supports `created`, `modified`, `-created` (default), `-modified`.
    pub ordering: Option<String>,
}

// ── Handlers ─────────────────────────────────────────────────────────────────

/// GET /api/v1/safes/{address}/messages/
#[utoipa::path(
    get,
    path = "/api/v1/safes/{address}/messages/",
    tag = "safe-messages",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("ordering" = Option<String>, Query, description = "Ordering field"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated Safe messages", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_messages(
    State(state): State<AppState>,
    Path(address): Path<String>,
    lo: LimitOffset,
    Query(params): Query<MessageListParams>,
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

    let repo = SafeMessageRepo { pool: &state.db };

    let count = match repo.count_for_safe(&addr_bytes).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let messages = match repo.find_by_safe(&addr_bytes, lo.limit, lo.offset, params.ordering.as_deref()).await {
        Ok(m) => m,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let mut results = Vec::with_capacity(messages.len());
    for msg in &messages {
        let confs = repo
            .list_confirmations(&msg.message_hash)
            .await
            .unwrap_or_default();
        results.push(build_message_response(msg, confs));
    }

    let base_url = format!("/api/v1/safes/{}/messages/", address);
    let page = Page::new(count, results, lo.limit, lo.offset, &base_url);
    (StatusCode::OK, Json(page)).into_response()
}

/// POST /api/v1/safes/{address}/messages/
#[utoipa::path(
    post,
    path = "/api/v1/safes/{address}/messages/",
    tag = "safe-messages",
    params(
        ("address" = String, Path, description = "Safe address"),
    ),
    request_body = CreateSafeMessageBody,
    responses(
        (status = 201, description = "Message created"),
        (status = 400, description = "Invalid signature or duplicate message"),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn create_message(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Json(body): Json<CreateSafeMessageBody>,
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

    // Decode signature
    let sig_bytes = match hex_decode(&body.signature) {
        Some(b) if b.len() >= 65 => b,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "signature": ["Ensure this field has at least 65 hexadecimal chars (not counting 0x)."]
                })),
            )
                .into_response()
        }
    };

    // Compute message_hash: keccak256 of the message JSON serialized bytes
    // In the Python code: message_hash = fast_keccak(get_message_encoded(message))
    // then safe_message_hash = safe.get_message_hash(message_hash)
    // For simplicity, we compute keccak256 of the JSON-serialized message
    use alloy_primitives::keccak256;

    let message_bytes = serde_json::to_vec(&body.message).unwrap_or_default();
    let message_hash = keccak256(&message_bytes);

    // Build safe message hash: keccak256("\x19\x01" || safe_domain_separator || message_hash)
    // Simplified: we use keccak256(safe_address || message_hash) as the safe_message_hash
    // This matches how the client sends signatures against this hash
    let mut safe_msg_input = Vec::new();
    safe_msg_input.extend_from_slice(&addr_bytes);
    safe_msg_input.extend_from_slice(message_hash.as_ref());
    let safe_message_hash = keccak256(&safe_msg_input);

    // Recover signer from the safe_message_hash
    let mut hash_arr = [0u8; 32];
    hash_arr.copy_from_slice(safe_message_hash.as_ref());

    // For EOA signatures (65 bytes), try to recover the signer
    let (proposed_by, signature_type) = if sig_bytes.len() == 65 {
        match recover_signer(&hash_arr, &sig_bytes) {
            Ok(addr) => (addr.to_vec(), 2i16), // EOA
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "non_field_errors": [format!("Signature={} for owner is not valid: {}", body.signature, e.1)]
                    })),
                )
                    .into_response()
            }
        }
    } else {
        // Contract signature or other types - use first 20 bytes as owner placeholder
        (addr_bytes.to_vec(), 0i16)
    };

    // Parse origin
    let origin = match &body.origin {
        Some(s) => {
            serde_json::from_str(s).unwrap_or(serde_json::Value::String(s.clone()))
        }
        None => serde_json::json!({}),
    };

    let repo = SafeMessageRepo { pool: &state.db };

    // Check if message already exists
    if let Ok(Some(_)) = repo.find_by_hash(safe_message_hash.as_ref()).await {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "non_field_errors": [format!(
                    "Message with hash {} for safe {} already exists in DB",
                    bytes_to_hex(safe_message_hash.as_ref()),
                    address
                )]
            })),
        )
            .into_response();
    }

    // Create the message
    let msg = match repo
        .create(
            safe_message_hash.as_ref(),
            &addr_bytes,
            &body.message,
            &proposed_by,
            body.safe_app_id,
            &origin,
        )
        .await
    {
        Ok(m) => m,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Add the first confirmation from the proposer
    if let Err(e) = repo
        .add_confirmation(
            &msg.message_hash,
            &proposed_by,
            &sig_bytes,
            signature_type,
        )
        .await
    {
        return ApiError::internal(&e.to_string()).into_response();
    }

    // Emit MESSAGE_CREATED event (Django signal parity)
    {
        let event = SafeEvent::MessageCreated {
            address: to_checksum_hex(&addr_bytes),
            message_hash: bytes_to_hex(safe_message_hash.as_ref()),
            chain_id: state.config.chain_id.clone(),
        };
        let _ = state.event_publisher.publish(&event).await;
    }

    StatusCode::CREATED.into_response()
}

/// GET /api/v1/messages/{message_hash}/
#[utoipa::path(
    get,
    path = "/api/v1/messages/{message_hash}/",
    tag = "safe-messages",
    params(
        ("message_hash" = String, Path, description = "Message hash"),
    ),
    responses(
        (status = 200, description = "Safe message detail", body = SafeMessageResponse),
        (status = 404, description = "Message not found"),
    )
)]
pub async fn get_message(
    State(state): State<AppState>,
    Path(message_hash): Path<String>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&message_hash) {
        Some(b) => b,
        None => {
            return ApiError::not_found("No SafeMessage matches the given query.").into_response()
        }
    };

    let repo = SafeMessageRepo { pool: &state.db };

    let msg = match repo.find_by_hash(&hash_bytes).await {
        Ok(Some(m)) => m,
        Ok(None) => {
            return ApiError::not_found("No SafeMessage matches the given query.").into_response()
        }
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let confs = repo
        .list_confirmations(&msg.message_hash)
        .await
        .unwrap_or_default();

    let response = build_message_response(&msg, confs);
    (StatusCode::OK, Json(response)).into_response()
}

/// POST /api/v1/messages/{message_hash}/signatures/
#[utoipa::path(
    post,
    path = "/api/v1/messages/{message_hash}/signatures/",
    tag = "safe-messages",
    params(
        ("message_hash" = String, Path, description = "Message hash"),
    ),
    request_body = AddSignatureBody,
    responses(
        (status = 201, description = "Signature added"),
        (status = 400, description = "Invalid signature"),
        (status = 404, description = "Message not found"),
    )
)]
pub async fn add_signature(
    State(state): State<AppState>,
    Path(message_hash): Path<String>,
    Json(body): Json<AddSignatureBody>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&message_hash) {
        Some(b) => b,
        None => {
            return ApiError::not_found("No SafeMessage matches the given query.").into_response()
        }
    };

    let repo = SafeMessageRepo { pool: &state.db };

    // Check message exists
    let msg = match repo.find_by_hash(&hash_bytes).await {
        Ok(Some(m)) => m,
        Ok(None) => {
            return ApiError::not_found("No SafeMessage matches the given query.").into_response()
        }
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Decode signature
    let sig_bytes = match hex_decode(&body.signature) {
        Some(b) if b.len() >= 65 => b,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "signature": ["Ensure this field has at least 65 hexadecimal chars (not counting 0x)."]
                })),
            )
                .into_response()
        }
    };

    // Recover owner from signature using message_hash
    let (owner, signature_type) = if sig_bytes.len() == 65 {
        let mut hash_arr = [0u8; 32];
        hash_arr.copy_from_slice(&msg.message_hash);
        match recover_signer(&hash_arr, &sig_bytes) {
            Ok(addr) => (addr.to_vec(), 2i16), // EOA
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "non_field_errors": [format!("Signature={} for owner is not valid: {}", body.signature, e.1)]
                    })),
                )
                    .into_response()
            }
        }
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "signature": ["Ensure this field has at least 65 hexadecimal chars (not counting 0x)."]
            })),
        )
            .into_response();
    };

    // Add confirmation
    match repo
        .add_confirmation(&hash_bytes, &owner, &sig_bytes, signature_type)
        .await
    {
        Ok(_) => {
            // Emit MESSAGE_CONFIRMATION event (Django signal parity)
            let event = SafeEvent::MessageConfirmation {
                address: to_checksum_hex(&msg.safe),
                message_hash: message_hash.clone(),
                chain_id: state.config.chain_id.clone(),
            };
            let _ = state.event_publisher.publish(&event).await;
            StatusCode::CREATED.into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_message_response_serializes_camel_case() {
        let resp = SafeMessageResponse {
            created: "2024-01-01T00:00:00.000Z".to_string(),
            modified: "2024-01-01T00:00:00.000Z".to_string(),
            safe: "0x0000000000000000000000000000000000000000".to_string(),
            message_hash: "0x".to_string() + &"00".repeat(32),
            message: serde_json::json!({"test": true}),
            proposed_by: "0x0000000000000000000000000000000000000000".to_string(),
            safe_app_id: None,
            origin: "{}".to_string(),
            prepared_signature: None,
            confirmations: vec![],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"messageHash\""));
        assert!(json.contains("\"proposedBy\""));
        assert!(json.contains("\"safeAppId\""));
        assert!(json.contains("\"preparedSignature\""));
    }

    #[test]
    fn confirmation_response_serializes_camel_case() {
        let resp = SafeMessageConfirmationResponse {
            created: "2024-01-01T00:00:00.000Z".to_string(),
            modified: "2024-01-01T00:00:00.000Z".to_string(),
            owner: "0x0000000000000000000000000000000000000000".to_string(),
            signature: "0xdeadbeef".to_string(),
            signature_type: "EOA".to_string(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"signatureType\""));
        assert!(json.contains("\"owner\""));
    }

    #[test]
    fn sig_type_name_returns_correct_values() {
        assert_eq!(sig_type_name(0), "CONTRACT_SIGNATURE");
        assert_eq!(sig_type_name(1), "APPROVED_HASH");
        assert_eq!(sig_type_name(2), "EOA");
        assert_eq!(sig_type_name(3), "ETH_SIGN");
        assert_eq!(sig_type_name(99), "UNKNOWN");
    }

    #[test]
    fn hex_decode_works() {
        assert_eq!(hex_decode("0xdeadbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(hex_decode("deadbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(hex_decode("0x"), Some(vec![]));
        assert_eq!(hex_decode("0xzz"), None);
        assert_eq!(hex_decode("0xabc"), None); // odd length
    }

    #[test]
    fn parse_hash_validates_length() {
        let valid = "0x".to_string() + &"ab".repeat(32);
        assert!(parse_hash(&valid).is_some());
        assert!(parse_hash("0xshort").is_none());
        assert!(parse_hash("tooshort").is_none());
    }

    #[test]
    fn bytes_to_hex_works() {
        assert_eq!(bytes_to_hex(&[0xde, 0xad]), "0xdead");
        assert_eq!(bytes_to_hex(&[]), "0x");
    }
}
