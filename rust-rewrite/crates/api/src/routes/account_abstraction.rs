use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::types::BigDecimal;

use crate::{
    address::{parse_address, to_checksum_hex},
    auth::recover_signer,
    errors::{code_error, ApiError},
    pagination::{LimitOffset, Page},
    state::AppState,
};
use common::models::account_abstraction::SignatureType;
use common::repositories::account_abstraction::{
    SafeOperationConfirmationRepo, SafeOperationFilter, SafeOperationRepo,
    UserOperationRepo,
};
use common::repositories::safe_last_status::SafeLastStatusRepo;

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

// ─── Request body types ──────────────────────────────────────────────────────

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateSafeOperationBody {
    #[serde(deserialize_with = "crate::routes::multisig_txs::deserialize_u64_or_string")]
    pub nonce: u64,
    pub init_code: Option<String>,
    pub call_data: Option<String>,
    #[serde(deserialize_with = "crate::routes::multisig_txs::deserialize_u64_or_string")]
    pub call_gas_limit: u64,
    #[serde(deserialize_with = "crate::routes::multisig_txs::deserialize_u64_or_string")]
    pub verification_gas_limit: u64,
    #[serde(deserialize_with = "crate::routes::multisig_txs::deserialize_u64_or_string")]
    pub pre_verification_gas: u64,
    #[serde(deserialize_with = "crate::routes::multisig_txs::deserialize_u64_or_string")]
    pub max_fee_per_gas: u64,
    #[serde(deserialize_with = "crate::routes::multisig_txs::deserialize_u64_or_string")]
    pub max_priority_fee_per_gas: u64,
    pub paymaster_and_data: Option<String>,
    pub signature: String,
    pub entry_point: String,
    pub valid_after: Option<String>,
    pub valid_until: Option<String>,
    pub module_address: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddSafeOperationConfirmationBody {
    pub signature: String,
}

// ─── EIP-712 Safe Operation hash ─────────────────────────────────────────────

/// Compute the EIP-712 SafeOperation hash.
///
/// SafeOperation type:
///   SafeOperation(address safe, uint256 nonce, bytes32 initCodeHash, bytes32 callDataHash,
///     uint128 callGasLimit, uint128 verificationGasLimit, uint256 preVerificationGas,
///     uint256 maxFeePerGas, uint256 maxPriorityFeePerGas, bytes32 paymasterAndDataHash,
///     uint48 validAfter, uint48 validUntil, address entryPoint)
///
/// Domain separator uses the module_address as verifyingContract with chain_id.
fn compute_safe_operation_hash(
    safe: &[u8; 20],
    nonce: u64,
    init_code_hash: &[u8; 32],
    call_data_hash: &[u8; 32],
    call_gas_limit: u64,
    verification_gas_limit: u64,
    pre_verification_gas: u64,
    max_fee_per_gas: u64,
    max_priority_fee_per_gas: u64,
    paymaster_and_data_hash: &[u8; 32],
    valid_after: u64,
    valid_until: u64,
    entry_point: &[u8; 20],
    chain_id: u64,
    module_address: &[u8; 20],
) -> [u8; 32] {
    use alloy_primitives::keccak256;

    // SAFE_OPERATION_TYPEHASH
    let type_hash = keccak256(
        b"SafeOperation(address safe,uint256 nonce,bytes32 initCodeHash,bytes32 callDataHash,uint128 callGasLimit,uint128 verificationGasLimit,uint256 preVerificationGas,uint256 maxFeePerGas,uint256 maxPriorityFeePerGas,bytes32 paymasterAndDataHash,uint48 validAfter,uint48 validUntil,address entryPoint)"
    );

    // Struct hash: keccak256(abi.encode(typehash, safe, nonce, ...))
    let mut struct_data = Vec::with_capacity(14 * 32);
    struct_data.extend_from_slice(&pad_left_32(&type_hash.0));
    struct_data.extend_from_slice(&pad_left_32(&address_to_32(safe)));
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(nonce)));
    struct_data.extend_from_slice(init_code_hash);
    struct_data.extend_from_slice(call_data_hash);
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(call_gas_limit)));
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(verification_gas_limit)));
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(pre_verification_gas)));
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(max_fee_per_gas)));
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(max_priority_fee_per_gas)));
    struct_data.extend_from_slice(paymaster_and_data_hash);
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(valid_after)));
    struct_data.extend_from_slice(&pad_left_32(&u64_to_32(valid_until)));
    struct_data.extend_from_slice(&pad_left_32(&address_to_32(entry_point)));

    let struct_hash = keccak256(&struct_data);

    // Domain separator: keccak256(abi.encode(DOMAIN_TYPEHASH, chain_id, module_address))
    let domain_typehash = keccak256(
        b"EIP712Domain(uint256 chainId,address verifyingContract)"
    );
    let mut domain_data = Vec::with_capacity(3 * 32);
    domain_data.extend_from_slice(&pad_left_32(&domain_typehash.0));
    domain_data.extend_from_slice(&pad_left_32(&u64_to_32(chain_id)));
    domain_data.extend_from_slice(&pad_left_32(&address_to_32(module_address)));
    let domain_separator = keccak256(&domain_data);

    // EIP-712: keccak256(0x19 0x01 domainSeparator structHash)
    let mut msg = Vec::with_capacity(2 + 32 + 32);
    msg.push(0x19);
    msg.push(0x01);
    msg.extend_from_slice(&domain_separator.0);
    msg.extend_from_slice(&struct_hash.0);

    keccak256(&msg).0
}

/// Compute a UserOperation hash (EIP-4337).
///
/// user_operation_hash = keccak256(abi.encode(pack(userOp), entryPoint, chainId))
/// where pack(userOp) = keccak256(abi.encode(sender, nonce, initCodeHash, callDataHash,
///   callGasLimit, verificationGasLimit, preVerificationGas, maxFeePerGas,
///   maxPriorityFeePerGas, paymasterAndDataHash))
fn compute_user_operation_hash(
    sender: &[u8; 20],
    nonce: u64,
    init_code_hash: &[u8; 32],
    call_data_hash: &[u8; 32],
    call_gas_limit: u64,
    verification_gas_limit: u64,
    pre_verification_gas: u64,
    max_fee_per_gas: u64,
    max_priority_fee_per_gas: u64,
    paymaster_and_data_hash: &[u8; 32],
    entry_point: &[u8; 20],
    chain_id: u64,
) -> [u8; 32] {
    use alloy_primitives::keccak256;

    // pack_hash = keccak256(abi.encode(sender, nonce, initCodeHash, callDataHash, ...))
    let mut pack_data = Vec::with_capacity(10 * 32);
    pack_data.extend_from_slice(&pad_left_32(&address_to_32(sender)));
    pack_data.extend_from_slice(&pad_left_32(&u64_to_32(nonce)));
    pack_data.extend_from_slice(init_code_hash);
    pack_data.extend_from_slice(call_data_hash);
    pack_data.extend_from_slice(&pad_left_32(&u64_to_32(call_gas_limit)));
    pack_data.extend_from_slice(&pad_left_32(&u64_to_32(verification_gas_limit)));
    pack_data.extend_from_slice(&pad_left_32(&u64_to_32(pre_verification_gas)));
    pack_data.extend_from_slice(&pad_left_32(&u64_to_32(max_fee_per_gas)));
    pack_data.extend_from_slice(&pad_left_32(&u64_to_32(max_priority_fee_per_gas)));
    pack_data.extend_from_slice(paymaster_and_data_hash);
    let pack_hash = keccak256(&pack_data);

    // user_op_hash = keccak256(abi.encode(pack_hash, entryPoint, chainId))
    let mut outer = Vec::with_capacity(3 * 32);
    outer.extend_from_slice(&pad_left_32(&pack_hash.0));
    outer.extend_from_slice(&pad_left_32(&address_to_32(entry_point)));
    outer.extend_from_slice(&pad_left_32(&u64_to_32(chain_id)));

    keccak256(&outer).0
}

/// Left-pad a byte slice to 32 bytes (ABI encoding).
fn pad_left_32(b: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    if b.len() <= 32 {
        out[32 - b.len()..].copy_from_slice(b);
    } else {
        out.copy_from_slice(&b[..32]);
    }
    out
}

/// Convert a 20-byte address to a 32-byte left-padded ABI word.
fn address_to_32(addr: &[u8; 20]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(addr);
    out
}

/// Convert a u64 to a 32-byte big-endian ABI word.
fn u64_to_32(v: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[24..].copy_from_slice(&v.to_be_bytes());
    out
}

/// Decode a hex string (0x-prefixed or raw) to bytes.
fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    if h.is_empty() {
        return Some(Vec::new());
    }
    hex::decode(h).ok()
}

// ─── Write Handlers ──────────────────────────────────────────────────────────

/// POST /api/v1/account-abstraction/safes/{address}/safe-operations/
///
/// Creates a new SafeOperation (ERC-4337) with its UserOperation and initial confirmation.
#[utoipa::path(
    post,
    path = "/api/v1/account-abstraction/safes/{address}/safe-operations/",
    tag = "account-abstraction",
    params(
        ("address" = String, Path, description = "Safe address"),
    ),
    request_body = CreateSafeOperationBody,
    responses(
        (status = 201, description = "SafeOperation created"),
        (status = 400, description = "Validation error"),
        (status = 404, description = "Safe not found"),
        (status = 422, description = "Invalid input"),
    )
)]
pub async fn create_safe_operation(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Json(body): Json<CreateSafeOperationBody>,
) -> impl IntoResponse {
    // 1. Parse and validate Safe address
    let safe_bytes = match parse_address(&address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid Safe address",
                vec![serde_json::Value::String(address)],
            )
            .into_response()
        }
    };

    // 2. Parse entry_point address
    let entry_point_bytes = match parse_address(&body.entry_point) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid entry_point address",
                vec![serde_json::Value::String(body.entry_point)],
            )
            .into_response()
        }
    };

    // 3. Parse module_address
    let module_bytes = match parse_address(&body.module_address) {
        Ok(b) => b,
        Err(_) => {
            return code_error(
                1,
                "Invalid module_address",
                vec![serde_json::Value::String(body.module_address)],
            )
            .into_response()
        }
    };

    // 4. Parse and validate signature (must be at least 65 bytes)
    let sig_bytes = match hex_decode(&body.signature) {
        Some(b) if b.len() >= 65 => b,
        _ => {
            return code_error(
                1,
                "Signature must be at least 65 bytes",
                vec![],
            )
            .into_response()
        }
    };

    // 5. Check Safe exists in DB
    let status_repo = SafeLastStatusRepo { pool: &state.db };
    let owners = match status_repo.owners_for_safe(&safe_bytes).await {
        Ok(Some(owners)) => owners,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                axum::Json(serde_json::json!({"detail": "Safe not found"})),
            )
                .into_response()
        }
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // 6. Parse optional hex fields
    let init_code_bytes = body
        .init_code
        .as_deref()
        .and_then(hex_decode)
        .unwrap_or_default();
    let call_data_bytes = body
        .call_data
        .as_deref()
        .and_then(hex_decode)
        .unwrap_or_default();
    let paymaster_and_data_bytes = body
        .paymaster_and_data
        .as_deref()
        .and_then(hex_decode)
        .unwrap_or_default();

    // 7. Compute hashes for EIP-712
    use alloy_primitives::keccak256;
    let init_code_hash: [u8; 32] = keccak256(&init_code_bytes).0;
    let call_data_hash: [u8; 32] = keccak256(&call_data_bytes).0;
    let paymaster_and_data_hash: [u8; 32] = keccak256(&paymaster_and_data_bytes).0;

    // Parse valid_after/valid_until as epoch seconds
    let valid_after_epoch = body
        .valid_after
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp() as u64)
        .unwrap_or(0);
    let valid_until_epoch = body
        .valid_until
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp() as u64)
        .unwrap_or(0);

    let chain_id: u64 = state.config.chain_id.parse().unwrap_or(1);

    // 8. Compute SafeOperation EIP-712 hash
    let safe_op_hash = compute_safe_operation_hash(
        &safe_bytes,
        body.nonce,
        &init_code_hash,
        &call_data_hash,
        body.call_gas_limit,
        body.verification_gas_limit,
        body.pre_verification_gas,
        body.max_fee_per_gas,
        body.max_priority_fee_per_gas,
        &paymaster_and_data_hash,
        valid_after_epoch,
        valid_until_epoch,
        &entry_point_bytes,
        chain_id,
        &module_bytes,
    );

    // 9. Check no existing SafeOperation with same hash
    let safe_op_repo = SafeOperationRepo { pool: &state.db };
    match safe_op_repo.find_by_hash(&safe_op_hash).await {
        Ok(Some(_)) => {
            return code_error(
                1,
                &format!(
                    "SafeOperation with hash=0x{} already exists",
                    hex::encode(safe_op_hash)
                ),
                vec![],
            )
            .into_response()
        }
        Ok(None) => {}
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    // 10. Recover signer from signature — validate only first 65 bytes
    let sig_for_recovery: [u8; 65] = match sig_bytes[..65].try_into() {
        Ok(b) => b,
        Err(_) => {
            return code_error(1, "Failed to parse signature", vec![]).into_response()
        }
    };
    let signer = match recover_signer(&safe_op_hash, &sig_for_recovery) {
        Ok(addr) => addr,
        Err(e) => {
            return code_error(
                22,
                &format!("Signature recovery failed: {}", e.1),
                vec![],
            )
            .into_response()
        }
    };

    // 11. Signer must be an owner of the Safe
    if !owners.iter().any(|o| o[..] == signer[..]) {
        return code_error(
            1,
            &format!(
                "Signer={} is not an owner of this Safe",
                to_checksum_hex(&signer)
            ),
            vec![],
        )
        .into_response();
    }

    // 12. Compute UserOperation hash
    let user_op_hash = compute_user_operation_hash(
        &safe_bytes,
        body.nonce,
        &init_code_hash,
        &call_data_hash,
        body.call_gas_limit,
        body.verification_gas_limit,
        body.pre_verification_gas,
        body.max_fee_per_gas,
        body.max_priority_fee_per_gas,
        &paymaster_and_data_hash,
        &entry_point_bytes,
        chain_id,
    );

    // 13. Extract paymaster address (first 20 bytes) if present
    let paymaster = if paymaster_and_data_bytes.len() >= 20 {
        Some(paymaster_and_data_bytes[..20].to_vec())
    } else {
        None
    };
    let paymaster_data = if paymaster_and_data_bytes.len() > 20 {
        Some(paymaster_and_data_bytes[20..].to_vec())
    } else {
        None
    };

    // 14. Build models and insert
    let now = chrono::Utc::now();

    let user_op = common::models::account_abstraction::UserOperation {
        hash: user_op_hash.to_vec(),
        ethereum_tx_id: None,
        sender: safe_bytes.to_vec(),
        nonce: BigDecimal::from(body.nonce),
        init_code: if init_code_bytes.is_empty() {
            None
        } else {
            Some(init_code_bytes)
        },
        call_data: if call_data_bytes.is_empty() {
            None
        } else {
            Some(call_data_bytes)
        },
        call_gas_limit: BigDecimal::from(body.call_gas_limit),
        verification_gas_limit: BigDecimal::from(body.verification_gas_limit),
        pre_verification_gas: BigDecimal::from(body.pre_verification_gas),
        max_fee_per_gas: BigDecimal::from(body.max_fee_per_gas),
        max_priority_fee_per_gas: BigDecimal::from(body.max_priority_fee_per_gas),
        paymaster,
        paymaster_data,
        signature: Some(sig_bytes.clone()),
        entry_point: entry_point_bytes.to_vec(),
    };

    let user_op_repo = UserOperationRepo { pool: &state.db };
    if let Err(e) = user_op_repo.insert(&user_op).await {
        return ApiError::internal(&e.to_string()).into_response();
    }

    let valid_after_dt = body
        .valid_after
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));
    let valid_until_dt = body
        .valid_until
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));

    let safe_op = common::models::account_abstraction::SafeOperation {
        hash: safe_op_hash.to_vec(),
        created: now,
        modified: now,
        user_operation_id: user_op_hash.to_vec(),
        valid_after: valid_after_dt,
        valid_until: valid_until_dt,
        module_address: module_bytes.to_vec(),
    };

    if let Err(e) = safe_op_repo.insert(&safe_op).await {
        return ApiError::internal(&e.to_string()).into_response();
    }

    // 15. Insert initial confirmation
    let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };
    let sig_hex = format!("0x{}", hex::encode(&sig_bytes));
    if let Err(e) = conf_repo
        .insert(
            &safe_op_hash,
            &signer,
            &sig_hex,
            SignatureType::Eoa as i16,
        )
        .await
    {
        return ApiError::internal(&e.to_string()).into_response();
    }

    StatusCode::CREATED.into_response()
}

/// POST /api/v1/account-abstraction/safe-operations/{hash}/confirmations/
///
/// Adds a confirmation (signature) to an existing SafeOperation.
#[utoipa::path(
    post,
    path = "/api/v1/account-abstraction/safe-operations/{hash}/confirmations/",
    tag = "account-abstraction",
    params(
        ("hash" = String, Path, description = "Safe operation hash"),
    ),
    request_body = AddSafeOperationConfirmationBody,
    responses(
        (status = 201, description = "Confirmation added"),
        (status = 404, description = "SafeOperation not found"),
        (status = 422, description = "Invalid input"),
    )
)]
pub async fn add_safe_operation_confirmation(
    State(state): State<AppState>,
    Path(hash): Path<String>,
    Json(body): Json<AddSafeOperationConfirmationBody>,
) -> impl IntoResponse {
    // 1. Parse and validate hash
    let hash_bytes = match parse_hash(&hash) {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    // 2. SafeOperation must exist
    let safe_op_repo = SafeOperationRepo { pool: &state.db };
    let safe_op = match safe_op_repo.find_by_hash(&hash_bytes).await {
        Ok(Some(op)) => op,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // 3. Parse and validate signature (at least 65 bytes)
    let sig_bytes = match hex_decode(&body.signature) {
        Some(b) if b.len() >= 65 => b,
        _ => {
            return code_error(
                1,
                "Signature must be at least 65 bytes",
                vec![],
            )
            .into_response()
        }
    };

    // 4. Look up Safe address from the associated UserOperation
    let user_op_repo = UserOperationRepo { pool: &state.db };
    let user_op = match user_op_repo.find_by_hash(&safe_op.user_operation_id).await {
        Ok(Some(uo)) => uo,
        Ok(None) => {
            return ApiError::internal("Associated UserOperation not found").into_response()
        }
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // 5. Get Safe owners
    let status_repo = SafeLastStatusRepo { pool: &state.db };
    let owners = match status_repo.owners_for_safe(&user_op.sender).await {
        Ok(Some(owners)) => owners,
        Ok(None) => {
            return code_error(
                1,
                "Safe not found or not yet indexed",
                vec![],
            )
            .into_response()
        }
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // 6. Recover signer from signature (sign the safe_operation_hash directly)
    let mut hash_arr = [0u8; 32];
    hash_arr.copy_from_slice(&hash_bytes);
    let sig_for_recovery: [u8; 65] = match sig_bytes[..65].try_into() {
        Ok(b) => b,
        Err(_) => {
            return code_error(1, "Failed to parse signature", vec![]).into_response()
        }
    };
    let signer = match recover_signer(&hash_arr, &sig_for_recovery) {
        Ok(addr) => addr,
        Err(e) => {
            return code_error(
                22,
                &format!("Signature recovery failed: {}", e.1),
                vec![],
            )
            .into_response()
        }
    };

    // 7. Signer must be an owner
    if !owners.iter().any(|o| o[..] == signer[..]) {
        return code_error(
            1,
            &format!(
                "Signer={} is not an owner of this Safe",
                to_checksum_hex(&signer)
            ),
            vec![],
        )
        .into_response();
    }

    // 8. Check for duplicate confirmation
    let conf_repo = SafeOperationConfirmationRepo { pool: &state.db };
    match conf_repo.exists_for_owner(&hash_bytes, &signer).await {
        Ok(true) => {
            return code_error(
                1,
                "Confirmation already exists for this owner",
                vec![],
            )
            .into_response()
        }
        Ok(false) => {}
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    }

    // 9. Insert confirmation
    let sig_hex = format!("0x{}", hex::encode(&sig_bytes));
    if let Err(e) = conf_repo
        .insert(
            &hash_bytes,
            &signer,
            &sig_hex,
            SignatureType::Eoa as i16,
        )
        .await
    {
        return ApiError::internal(&e.to_string()).into_response();
    }

    StatusCode::CREATED.into_response()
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

    // ─── D-10 / D-11 tests ──────────────────────────────────────────────

    #[test]
    fn test_create_safe_operation_body_deserializes() {
        let json = serde_json::json!({
            "nonce": 0,
            "initCode": "0x",
            "callData": "0xdeadbeef",
            "callGasLimit": 100000,
            "verificationGasLimit": 100000,
            "preVerificationGas": 21000,
            "maxFeePerGas": 1000000000,
            "maxPriorityFeePerGas": 1000000000,
            "paymasterAndData": null,
            "signature": "0x0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
            "entryPoint": "0x5FF137D4b0FDCD49DcA30c7CF57E578a026d2789",
            "validAfter": null,
            "validUntil": null,
            "moduleAddress": "0xa581c4A4DB7175302464fF3C06380BC3270b4037"
        });
        let body: CreateSafeOperationBody = serde_json::from_value(json).unwrap();
        assert_eq!(body.nonce, 0);
        assert_eq!(body.call_gas_limit, 100000);
        assert_eq!(body.max_fee_per_gas, 1000000000);
    }

    #[test]
    fn test_create_safe_operation_body_required_fields() {
        // Missing signature should fail
        let json = serde_json::json!({
            "nonce": 0,
            "callGasLimit": 100000,
            "verificationGasLimit": 100000,
            "preVerificationGas": 21000,
            "maxFeePerGas": 1000000000,
            "maxPriorityFeePerGas": 1000000000,
            "entryPoint": "0x5FF137D4b0FDCD49DcA30c7CF57E578a026d2789",
            "moduleAddress": "0xa581c4A4DB7175302464fF3C06380BC3270b4037"
        });
        let result: Result<CreateSafeOperationBody, _> = serde_json::from_value(json);
        assert!(result.is_err(), "Should fail without 'signature' field");
    }

    #[test]
    fn test_add_confirmation_body_deserializes() {
        let json = serde_json::json!({
            "signature": "0x0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
        });
        let body: AddSafeOperationConfirmationBody = serde_json::from_value(json).unwrap();
        assert!(body.signature.starts_with("0x"));
    }

    #[test]
    fn test_add_confirmation_body_requires_signature() {
        let json = serde_json::json!({});
        let result: Result<AddSafeOperationConfirmationBody, _> = serde_json::from_value(json);
        assert!(result.is_err(), "Should fail without 'signature' field");
    }

    #[test]
    fn test_hex_decode_valid() {
        assert_eq!(hex_decode("0xdeadbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(hex_decode("deadbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(hex_decode("0x"), Some(vec![]));
    }

    #[test]
    fn test_hex_decode_invalid() {
        assert_eq!(hex_decode("0xGG"), None);
    }

    #[test]
    fn test_pad_left_32() {
        let small = [0x01u8];
        let padded = pad_left_32(&small);
        assert_eq!(padded[31], 0x01);
        assert_eq!(padded[30], 0x00);
    }

    #[test]
    fn test_address_to_32() {
        let addr = [0x42u8; 20];
        let word = address_to_32(&addr);
        assert_eq!(&word[0..12], &[0u8; 12]);
        assert_eq!(&word[12..32], &[0x42u8; 20]);
    }

    #[test]
    fn test_u64_to_32() {
        let word = u64_to_32(256);
        assert_eq!(&word[0..24], &[0u8; 24]);
        assert_eq!(word[30], 1);
        assert_eq!(word[31], 0);
    }

    #[test]
    fn test_compute_safe_operation_hash_deterministic() {
        let safe = [0x01u8; 20];
        let entry = [0x02u8; 20];
        let module = [0x03u8; 20];
        let zero_hash = [0u8; 32];

        let h1 = compute_safe_operation_hash(
            &safe, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, 0, 0, &entry, 1, &module,
        );
        let h2 = compute_safe_operation_hash(
            &safe, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, 0, 0, &entry, 1, &module,
        );
        assert_eq!(h1, h2, "Same inputs must produce same hash");
        assert_ne!(h1, [0u8; 32], "Hash should not be all zeros");
    }

    #[test]
    fn test_compute_safe_operation_hash_different_nonce() {
        let safe = [0x01u8; 20];
        let entry = [0x02u8; 20];
        let module = [0x03u8; 20];
        let zero_hash = [0u8; 32];

        let h1 = compute_safe_operation_hash(
            &safe, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, 0, 0, &entry, 1, &module,
        );
        let h2 = compute_safe_operation_hash(
            &safe, 1, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, 0, 0, &entry, 1, &module,
        );
        assert_ne!(h1, h2, "Different nonces must produce different hashes");
    }

    #[test]
    fn test_compute_user_operation_hash_deterministic() {
        let sender = [0x01u8; 20];
        let entry = [0x02u8; 20];
        let zero_hash = [0u8; 32];

        let h1 = compute_user_operation_hash(
            &sender, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, &entry, 1,
        );
        let h2 = compute_user_operation_hash(
            &sender, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, &entry, 1,
        );
        assert_eq!(h1, h2, "Same inputs must produce same hash");
        assert_ne!(h1, [0u8; 32], "Hash should not be all zeros");
    }

    #[test]
    fn test_compute_user_operation_hash_different_chain_id() {
        let sender = [0x01u8; 20];
        let entry = [0x02u8; 20];
        let zero_hash = [0u8; 32];

        let h1 = compute_user_operation_hash(
            &sender, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, &entry, 1,
        );
        let h2 = compute_user_operation_hash(
            &sender, 0, &zero_hash, &zero_hash, 100000, 100000, 21000,
            1_000_000_000, 1_000_000_000, &zero_hash, &entry, 146,
        );
        assert_ne!(h1, h2, "Different chain IDs must produce different hashes");
    }
}
