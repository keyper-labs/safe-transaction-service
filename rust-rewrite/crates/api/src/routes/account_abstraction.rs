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
use common::models::account_abstraction::SignatureType;
use common::repositories::account_abstraction::{
    SafeOperationConfirmationRepo, SafeOperationFilter, SafeOperationRepo,
    UserOperationRepo,
};

// ─── Response types ──────────────────────────────────────────────────────────

fn to_hex(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

fn bd_to_string(bd: &sqlx::types::BigDecimal) -> String {
    bd.to_plain_string()
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeOperationConfirmationResponse {
    pub created: String,
    pub modified: String,
    pub owner: String,
    pub signature: Option<String>,
    pub signature_type: String,
}

fn confirmation_to_response(
    c: &common::models::account_abstraction::SafeOperationConfirmation,
) -> SafeOperationConfirmationResponse {
    SafeOperationConfirmationResponse {
        created: c.created.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        modified: c.modified.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        owner: to_checksum_hex(&c.owner),
        signature: c.signature.clone(),
        signature_type: SignatureType::from_i16(c.signature_type)
            .map(|st| st.as_str().to_string())
            .unwrap_or_else(|| c.signature_type.to_string()),
    }
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserOperationResponse {
    pub ethereum_tx_hash: Option<String>,
    pub sender: String,
    pub user_operation_hash: String,
    pub nonce: String,
    pub init_code: Option<String>,
    pub call_data: Option<String>,
    pub call_gas_limit: String,
    pub verification_gas_limit: String,
    pub pre_verification_gas: String,
    pub max_fee_per_gas: String,
    pub max_priority_fee_per_gas: String,
    pub paymaster: Option<String>,
    pub paymaster_data: Option<String>,
    pub signature: Option<String>,
    pub entry_point: String,
}

fn user_op_to_response(
    op: &common::models::account_abstraction::UserOperation,
) -> UserOperationResponse {
    UserOperationResponse {
        ethereum_tx_hash: op.ethereum_tx_id.as_deref().map(to_hex),
        sender: to_checksum_hex(&op.sender),
        user_operation_hash: to_hex(&op.hash),
        nonce: bd_to_string(&op.nonce),
        init_code: op.init_code.as_ref().map(|b| to_hex(b)),
        call_data: op.call_data.as_ref().map(|b| to_hex(b)),
        call_gas_limit: bd_to_string(&op.call_gas_limit),
        verification_gas_limit: bd_to_string(&op.verification_gas_limit),
        pre_verification_gas: bd_to_string(&op.pre_verification_gas),
        max_fee_per_gas: bd_to_string(&op.max_fee_per_gas),
        max_priority_fee_per_gas: bd_to_string(&op.max_priority_fee_per_gas),
        paymaster: op.paymaster.as_ref().map(|b| to_checksum_hex(b)),
        paymaster_data: op.paymaster_data.as_ref().map(|b| to_hex(b)),
        signature: op.signature.as_ref().map(|b| to_hex(b)),
        entry_point: to_checksum_hex(&op.entry_point),
    }
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeOperationResponse {
    pub created: String,
    pub modified: String,
    pub safe_operation_hash: String,
    pub valid_after: Option<String>,
    pub valid_until: Option<String>,
    pub module_address: String,
    pub confirmations: Vec<SafeOperationConfirmationResponse>,
    pub prepared_signature: Option<String>,
}

fn safe_op_to_response(
    op: &common::models::account_abstraction::SafeOperation,
    confirmations: &[common::models::account_abstraction::SafeOperationConfirmation],
) -> SafeOperationResponse {
    // Build prepared_signature: valid_after (6 bytes) + valid_until (6 bytes) + sorted sigs
    let prepared_signature = build_prepared_signature(op, confirmations);

    SafeOperationResponse {
        created: op.created.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        modified: op.modified.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        safe_operation_hash: to_hex(&op.hash),
        valid_after: op.valid_after.map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)),
        valid_until: op.valid_until.map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)),
        module_address: to_checksum_hex(&op.module_address),
        confirmations: confirmations.iter().map(confirmation_to_response).collect(),
        prepared_signature,
    }
}

/// Build the prepared_signature: 12-byte prefix (valid_after + valid_until as uint48 epoch)
/// followed by concatenated signatures sorted by owner address.
fn build_prepared_signature(
    op: &common::models::account_abstraction::SafeOperation,
    confirmations: &[common::models::account_abstraction::SafeOperationConfirmation],
) -> Option<String> {
    if confirmations.is_empty() {
        return None;
    }

    // 6-byte prefix: valid_after as uint48
    let valid_after_epoch: u64 = op
        .valid_after
        .map(|dt| dt.timestamp() as u64)
        .unwrap_or(0);
    let valid_until_epoch: u64 = op
        .valid_until
        .map(|dt| dt.timestamp() as u64)
        .unwrap_or(0);

    let mut prefix = Vec::with_capacity(12);
    prefix.extend_from_slice(&valid_after_epoch.to_be_bytes()[2..8]); // last 6 bytes = uint48
    prefix.extend_from_slice(&valid_until_epoch.to_be_bytes()[2..8]);

    // Sort confirmations by owner address, then concatenate signatures
    let mut sorted: Vec<_> = confirmations.iter().collect();
    sorted.sort_by(|a, b| a.owner.cmp(&b.owner));

    let mut sig_bytes = prefix;
    for conf in &sorted {
        if let Some(ref sig_hex) = conf.signature {
            let hex_str = sig_hex.strip_prefix("0x").unwrap_or(sig_hex);
            if let Ok(bytes) = hex::decode(hex_str) {
                sig_bytes.extend_from_slice(&bytes);
            }
        }
    }

    Some(to_hex(&sig_bytes))
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SafeOperationWithUserOperationResponse {
    #[serde(flatten)]
    pub safe_operation: SafeOperationResponse,
    pub user_operation: Option<UserOperationResponse>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserOperationWithSafeOperationResponse {
    #[serde(flatten)]
    pub user_operation: UserOperationResponse,
    pub safe_operation: Option<SafeOperationResponse>,
}

// ─── Query params ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, Default)]
pub struct SafeOperationListParams {
    pub executed: Option<bool>,
    pub has_confirmations: Option<bool>,
}

impl SafeOperationListParams {
    fn to_filter(&self) -> SafeOperationFilter {
        SafeOperationFilter {
            executed: self.executed,
            has_confirmations: self.has_confirmations,
        }
    }
}

// ─── Handlers ────────────────────────────────────────────────────────────────

/// GET /api/v1/account-abstraction/safe-operations/{hash}/ — single SafeOperation
#[utoipa::path(
    get,
    path = "/api/v1/account-abstraction/safe-operations/{hash}/",
    tag = "account-abstraction",
    params(
        ("hash" = String, Path, description = "Safe operation hash"),
    ),
    responses(
        (status = 200, description = "Safe operation detail", body = SafeOperationWithUserOperationResponse),
        (status = 404, description = "Safe operation not found"),
        (status = 422, description = "Invalid hash"),
    )
)]
pub async fn get_safe_operation(
    State(state): State<AppState>,
    Path(hash): Path<String>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&hash) {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    let safe_op_repo = SafeOperationRepo { pool: &state.db };
    let safe_op = match safe_op_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(op)) => op,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Get confirmations
    let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };
    let confirmations = conf_repo
        .list_by_safe_operation(&hash_bytes)
        .await
        .unwrap_or_default();

    // Get associated UserOperation
    let user_op_repo = UserOperationRepo { pool: &state.db };
    let user_op = user_op_repo
        .find_by_hash(&safe_op.user_operation_id)
        .await
        .ok()
        .flatten();

    let user_op_response = user_op.as_ref().map(|op| user_op_to_response(op));

    let resp = SafeOperationWithUserOperationResponse {
        safe_operation: safe_op_to_response(&safe_op, &confirmations),
        user_operation: user_op_response,
    };

    (StatusCode::OK, Json(resp)).into_response()
}

/// GET /api/v1/account-abstraction/safes/{address}/safe-operations/ — paginated list
#[utoipa::path(
    get,
    path = "/api/v1/account-abstraction/safes/{address}/safe-operations/",
    tag = "account-abstraction",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("executed" = Option<bool>, Query, description = "Filter by execution status"),
        ("has_confirmations" = Option<bool>, Query, description = "Filter by confirmation presence"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated safe operations list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_safe_operations(
    State(state): State<AppState>,
    Path(address): Path<String>,
    pagination: LimitOffset,
    Query(params): Query<SafeOperationListParams>,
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

    let filter = params.to_filter();
    let safe_op_repo = SafeOperationRepo { pool: &state.db };

    let count = match safe_op_repo.count_by_safe(&addr_bytes, &filter).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let safe_ops = match safe_op_repo
        .list_by_safe(&addr_bytes, pagination.limit, pagination.offset, &filter)
        .await
    {
        Ok(ops) => ops,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Fetch confirmations + user operations for each safe operation
    let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };
    let user_op_repo = UserOperationRepo { pool: &state.db };

    let mut results = Vec::with_capacity(safe_ops.len());
    for so in &safe_ops {
        let confirmations = conf_repo
            .list_by_safe_operation(&so.hash)
            .await
            .unwrap_or_default();

        let user_op = user_op_repo
            .find_by_hash(&so.user_operation_id)
            .await
            .ok()
            .flatten();
        let user_op_response = user_op.as_ref().map(|op| user_op_to_response(op));

        results.push(SafeOperationWithUserOperationResponse {
            safe_operation: safe_op_to_response(so, &confirmations),
            user_operation: user_op_response,
        });
    }

    let base_url = format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/",
        address
    );
    let page = Page::new(count, results, pagination.limit, pagination.offset, &base_url);

    (StatusCode::OK, Json(page)).into_response()
}

/// GET /api/v1/account-abstraction/safe-operations/{hash}/confirmations/ — list confirmations
#[utoipa::path(
    get,
    path = "/api/v1/account-abstraction/safe-operations/{hash}/confirmations/",
    tag = "account-abstraction",
    params(
        ("hash" = String, Path, description = "Safe operation hash"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated confirmation list", body = Object),
        (status = 404, description = "Safe operation not found"),
        (status = 422, description = "Invalid hash"),
    )
)]
pub async fn list_safe_operation_confirmations(
    State(state): State<AppState>,
    Path(hash): Path<String>,
    pagination: LimitOffset,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&hash) {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    // Verify safe operation exists
    let safe_op_repo = SafeOperationRepo { pool: &state.db };
    match safe_op_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(_)) => {}
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };

    let count = match conf_repo.count_by_safe_operation(&hash_bytes).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let all_confirmations = match conf_repo.list_by_safe_operation(&hash_bytes).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Manual pagination on the confirmations list
    let start = pagination.offset as usize;
    let end = (start + pagination.limit as usize).min(all_confirmations.len());
    let page_slice = if start < all_confirmations.len() {
        &all_confirmations[start..end]
    } else {
        &[]
    };

    let results: Vec<SafeOperationConfirmationResponse> =
        page_slice.iter().map(confirmation_to_response).collect();

    let base_url = format!(
        "/api/v1/account-abstraction/safe-operations/{}/confirmations/",
        hash
    );
    let page = Page::new(count, results, pagination.limit, pagination.offset, &base_url);

    (StatusCode::OK, Json(page)).into_response()
}

/// GET /api/v1/account-abstraction/user-operations/{hash}/ — single UserOperation
#[utoipa::path(
    get,
    path = "/api/v1/account-abstraction/user-operations/{hash}/",
    tag = "account-abstraction",
    params(
        ("hash" = String, Path, description = "User operation hash"),
    ),
    responses(
        (status = 200, description = "User operation detail", body = UserOperationWithSafeOperationResponse),
        (status = 404, description = "User operation not found"),
        (status = 422, description = "Invalid hash"),
    )
)]
pub async fn get_user_operation(
    State(state): State<AppState>,
    Path(hash): Path<String>,
) -> impl IntoResponse {
    let hash_bytes = match parse_hash(&hash) {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    let user_op_repo = UserOperationRepo { pool: &state.db };
    let user_op = match user_op_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(op)) => op,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Get associated SafeOperation + confirmations
    let safe_op_repo = SafeOperationRepo { pool: &state.db };
    let safe_op = safe_op_repo
        .find_by_user_operation(&hash_bytes)
        .await
        .ok()
        .flatten();

    let safe_op_response = if let Some(ref so) = safe_op {
        let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };
        let confirmations = conf_repo
            .list_by_safe_operation(&so.hash)
            .await
            .unwrap_or_default();
        Some(safe_op_to_response(so, &confirmations))
    } else {
        None
    };

    let resp = UserOperationWithSafeOperationResponse {
        user_operation: user_op_to_response(&user_op),
        safe_operation: safe_op_response,
    };

    (StatusCode::OK, Json(resp)).into_response()
}

/// GET /api/v1/account-abstraction/safes/{address}/user-operations/ — paginated list
#[utoipa::path(
    get,
    path = "/api/v1/account-abstraction/safes/{address}/user-operations/",
    tag = "account-abstraction",
    params(
        ("address" = String, Path, description = "Safe address"),
        ("limit" = Option<i64>, Query, description = "Pagination limit"),
        ("offset" = Option<i64>, Query, description = "Pagination offset"),
    ),
    responses(
        (status = 200, description = "Paginated user operations list", body = Object),
        (status = 422, description = "Invalid address"),
    )
)]
pub async fn list_user_operations(
    State(state): State<AppState>,
    Path(address): Path<String>,
    pagination: LimitOffset,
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

    let user_op_repo = UserOperationRepo { pool: &state.db };

    let count = match user_op_repo.count_by_sender(&addr_bytes).await {
        Ok(c) => c,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    let user_ops = match user_op_repo
        .list_by_sender(&addr_bytes, pagination.limit, pagination.offset)
        .await
    {
        Ok(ops) => ops,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Fetch associated safe operations for each user operation
    let safe_op_repo = SafeOperationRepo { pool: &state.db };
    let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };

    let mut results = Vec::with_capacity(user_ops.len());
    for uo in &user_ops {
        let safe_op = safe_op_repo
            .find_by_user_operation(&uo.hash)
            .await
            .ok()
            .flatten();

        let safe_op_response = if let Some(ref so) = safe_op {
            let confirmations = conf_repo
                .list_by_safe_operation(&so.hash)
                .await
                .unwrap_or_default();
            Some(safe_op_to_response(so, &confirmations))
        } else {
            None
        };

        results.push(UserOperationWithSafeOperationResponse {
            user_operation: user_op_to_response(uo),
            safe_operation: safe_op_response,
        });
    }

    let base_url = format!(
        "/api/v1/account-abstraction/safes/{}/user-operations/",
        address
    );
    let page = Page::new(count, results, pagination.limit, pagination.offset, &base_url);

    (StatusCode::OK, Json(page)).into_response()
}

// ─── Helpers ─────────────────────────────────────────────────────────────────

fn parse_hash(s: &str) -> Result<Vec<u8>, axum::response::Response> {
    let hex_str = s.strip_prefix("0x").unwrap_or(s);
    if hex_str.len() != 64 {
        return Err(code_error(
            1,
            "Invalid hash",
            vec![serde_json::Value::String(s.to_string())],
        )
        .into_response());
    }
    hex::decode(hex_str).map_err(|_| {
        code_error(
            1,
            "Invalid hash",
            vec![serde_json::Value::String(s.to_string())],
        )
        .into_response()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hash_valid() {
        let hash = "0xabcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890";
        let result = parse_hash(hash);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().len(), 32);
    }

    #[test]
    fn test_parse_hash_no_prefix() {
        let hash = "abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890";
        let result = parse_hash(hash);
        assert!(result.is_ok());
    }

    #[test]
    fn test_parse_hash_invalid_length() {
        let hash = "0xabcdef";
        let result = parse_hash(hash);
        assert!(result.is_err());
    }

    #[test]
    fn test_to_hex() {
        assert_eq!(to_hex(&[0xDE, 0xAD]), "0xdead");
        assert_eq!(to_hex(&[]), "0x");
    }

    #[test]
    fn test_signature_type_rendering() {
        assert_eq!(
            SignatureType::from_i16(0).unwrap().as_str(),
            "CONTRACT_SIGNATURE"
        );
        assert_eq!(SignatureType::from_i16(2).unwrap().as_str(), "EOA");
    }

    #[test]
    fn test_safe_operation_list_params_default() {
        let params = SafeOperationListParams::default();
        let filter = params.to_filter();
        assert!(filter.executed.is_none());
        assert!(filter.has_confirmations.is_none());
    }

    #[test]
    fn test_user_operation_response_serializes_camel_case() {
        let resp = UserOperationResponse {
            ethereum_tx_hash: None,
            sender: "0x0000000000000000000000000000000000000001".to_string(),
            user_operation_hash: "0x".to_string(),
            nonce: "1".to_string(),
            init_code: None,
            call_data: None,
            call_gas_limit: "100000".to_string(),
            verification_gas_limit: "50000".to_string(),
            pre_verification_gas: "21000".to_string(),
            max_fee_per_gas: "20000000000".to_string(),
            max_priority_fee_per_gas: "1000000000".to_string(),
            paymaster: None,
            paymaster_data: None,
            signature: None,
            entry_point: "0x0000000000000000000000000000000000005555".to_string(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"ethereumTxHash\""));
        assert!(json.contains("\"userOperationHash\""));
        assert!(json.contains("\"callGasLimit\""));
        assert!(json.contains("\"verificationGasLimit\""));
        assert!(json.contains("\"preVerificationGas\""));
        assert!(json.contains("\"maxFeePerGas\""));
        assert!(json.contains("\"maxPriorityFeePerGas\""));
        assert!(json.contains("\"entryPoint\""));
        assert!(json.contains("\"paymasterData\""));
    }

    #[test]
    fn test_safe_operation_response_serializes_camel_case() {
        let resp = SafeOperationResponse {
            created: "2024-01-01T00:00:00.000000Z".to_string(),
            modified: "2024-01-01T00:00:00.000000Z".to_string(),
            safe_operation_hash: "0xabc".to_string(),
            valid_after: None,
            valid_until: None,
            module_address: "0x0000000000000000000000000000000000000001".to_string(),
            confirmations: vec![],
            prepared_signature: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"safeOperationHash\""));
        assert!(json.contains("\"validAfter\""));
        assert!(json.contains("\"validUntil\""));
        assert!(json.contains("\"moduleAddress\""));
        assert!(json.contains("\"preparedSignature\""));
    }

    #[test]
    fn test_confirmation_response_serializes_camel_case() {
        let resp = SafeOperationConfirmationResponse {
            created: "2024-01-01T00:00:00.000000Z".to_string(),
            modified: "2024-01-01T00:00:00.000000Z".to_string(),
            owner: "0x0000000000000000000000000000000000000001".to_string(),
            signature: Some("0xdeadbeef".to_string()),
            signature_type: "EOA".to_string(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"signatureType\""));
        assert!(json.contains("\"EOA\""));
    }

    #[test]
    fn test_build_prepared_signature_empty_confirmations() {
        let op = common::models::account_abstraction::SafeOperation {
            hash: vec![0; 32],
            created: chrono::Utc::now(),
            modified: chrono::Utc::now(),
            user_operation_id: vec![0; 32],
            valid_after: None,
            valid_until: None,
            module_address: vec![0; 20],
        };
        assert_eq!(build_prepared_signature(&op, &[]), None);
    }

    #[test]
    fn test_build_prepared_signature_with_confirmations() {
        let op = common::models::account_abstraction::SafeOperation {
            hash: vec![0; 32],
            created: chrono::Utc::now(),
            modified: chrono::Utc::now(),
            user_operation_id: vec![0; 32],
            valid_after: None,
            valid_until: None,
            module_address: vec![0; 20],
        };
        let conf = common::models::account_abstraction::SafeOperationConfirmation {
            id: 1,
            created: chrono::Utc::now(),
            modified: chrono::Utc::now(),
            safe_operation_id: vec![0; 32],
            owner: vec![0x01; 20],
            signature: Some("0xdeadbeef".to_string()),
            signature_type: 2,
        };
        let result = build_prepared_signature(&op, &[conf]);
        assert!(result.is_some());
        let sig = result.unwrap();
        assert!(sig.starts_with("0x"));
        // 12 bytes prefix (24 hex chars) + 4 bytes sig (8 hex chars) + "0x" prefix
        assert_eq!(sig.len(), 2 + 24 + 8);
    }

    #[test]
    fn test_flattened_safe_operation_with_user_operation() {
        let resp = SafeOperationWithUserOperationResponse {
            safe_operation: SafeOperationResponse {
                created: "2024-01-01T00:00:00.000000Z".to_string(),
                modified: "2024-01-01T00:00:00.000000Z".to_string(),
                safe_operation_hash: "0xabc".to_string(),
                valid_after: None,
                valid_until: None,
                module_address: "0x0000000000000000000000000000000000000001".to_string(),
                confirmations: vec![],
                prepared_signature: None,
            },
            user_operation: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        // Flattened: safe_operation fields at top level
        assert!(json.contains("\"safeOperationHash\""));
        assert!(json.contains("\"userOperation\":null"));
    }
}
