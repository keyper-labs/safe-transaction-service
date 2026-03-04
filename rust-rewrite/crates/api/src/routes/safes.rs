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
    state::AppState,
};
use common::repositories::{
    safe_contract::SafeContractRepo, safe_last_status::SafeLastStatusRepo,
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
        let nonce: u64 = s.nonce.to_string().parse().unwrap_or(0);
        let threshold: u64 = s.threshold.to_string().parse().unwrap_or(0);
        SafeInfoResponse {
            address: to_checksum_hex(&s.address),
            nonce: nonce.to_string(),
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
            version: None, // TODO: join with SafeMasterCopy for version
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
}
