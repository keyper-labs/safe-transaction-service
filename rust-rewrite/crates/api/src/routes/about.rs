use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::address::to_checksum_hex;
use crate::errors::ApiError;
use crate::state::AppState;
use common::repositories::indexing::IndexingRepo;
use indexer::provider::RpcClient;

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AboutResponse {
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub secure: bool,
    pub settings: AboutSettings,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AboutSettings {
    pub eth_l2_network: bool,
    pub eth_reorg_blocks: u64,
}

#[utoipa::path(
    get,
    path = "/api/v1/about/",
    tag = "about",
    responses(
        (status = 200, description = "Service info", body = AboutResponse)
    )
)]
pub async fn about(State(state): State<AppState>) -> Json<AboutResponse> {
    Json(AboutResponse {
        name: "Safe Transaction Indexer (Rust)".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        api_version: "v1".to_string(),
        secure: false,
        settings: AboutSettings {
            eth_l2_network: state.config.eth_l2_network,
            eth_reorg_blocks: state.config.eth_reorg_blocks,
        },
    })
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexingStatusResponse {
    pub current_block_number: Option<i64>,
    pub current_block_timestamp: Option<String>,
    pub erc20_block_number: Option<i64>,
    pub erc20_block_timestamp: Option<String>,
    pub erc20_synced: bool,
    pub master_copies_block_number: Option<i64>,
    pub master_copies_block_timestamp: Option<String>,
    pub master_copies_synced: bool,
    pub synced: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/about/indexing/",
    tag = "about",
    responses(
        (status = 200, description = "Indexing status", body = IndexingStatusResponse)
    )
)]
pub async fn indexing_status(State(state): State<AppState>) -> impl IntoResponse {
    let repo = IndexingRepo { pool: &state.db };
    match repo.get_status(state.config.eth_reorg_blocks).await {
        Ok(status) => {
            // Format timestamps as ISO 8601 UTC (e.g. "2026-03-14T12:51:15Z")
            // matching Django's DateTimeField serialization.
            // Fall back to currentBlockTimestamp when a specific block's
            // timestamp is unavailable (e.g. block not in history_ethereumblock).
            let fmt = |dt: &Option<chrono::DateTime<chrono::Utc>>| -> Option<String> {
                dt.map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            };
            let current_ts = fmt(&status.current_block_timestamp);
            let response = IndexingStatusResponse {
                current_block_number: status.current_block_number,
                current_block_timestamp: current_ts.clone(),
                erc20_block_number: status.erc20_block_number,
                erc20_block_timestamp: fmt(&status.erc20_block_timestamp).or(current_ts.clone()),
                erc20_synced: status.erc20_synced,
                master_copies_block_number: status.master_copies_block_number,
                master_copies_block_timestamp: fmt(&status.master_copies_block_timestamp).or(current_ts),
                master_copies_synced: status.master_copies_synced,
                synced: status.synced,
            };
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SingletonResponse {
    pub address: String,
    pub version: String,
    pub deployer: String,
    pub deployed_block_number: i32,
    pub last_indexed_block_number: Option<i32>,
    pub l2: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/about/singletons/",
    tag = "about",
    responses(
        (status = 200, description = "List of master copy singletons", body = Vec<SingletonResponse>)
    )
)]
pub async fn singletons(State(state): State<AppState>) -> impl IntoResponse {
    let query = if state.config.eth_l2_network {
        "SELECT * FROM history_safemastercopy WHERE l2 = true ORDER BY version"
    } else {
        "SELECT * FROM history_safemastercopy ORDER BY version"
    };
    let result = sqlx::query_as::<_, common::models::safe_master_copy::SafeMasterCopy>(query)
        .fetch_all(&*state.db)
        .await;

    match result {
        Ok(copies) => {
            let response: Vec<SingletonResponse> = copies
                .iter()
                .map(|mc| SingletonResponse {
                    address: crate::address::to_checksum_hex(&mc.address),
                    version: mc.version.clone(),
                    deployer: mc.deployer.clone(),
                    deployed_block_number: mc.initial_block_number,
                    last_indexed_block_number: mc.tx_block_number,
                    l2: mc.l2,
                })
                .collect();
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => ApiError::internal(&e.to_string()).into_response(),
    }
}

// ── D-1 / D-2: Ethereum RPC info ─────────────────────────────────────────────

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EthereumRpcResponse {
    pub version: serde_json::Value,
    pub block_number: serde_json::Value,
    pub chain_id: serde_json::Value,
    pub chain: serde_json::Value,
    pub syncing: serde_json::Value,
}

/// Helper: query an RPC node and build the response, tolerating individual failures.
async fn rpc_info(rpc_url: &str, config_chain_id: &str) -> EthereumRpcResponse {
    let client = RpcClient::new(rpc_url);

    let version = match client.client_version().await {
        Ok(v) => serde_json::Value::String(v),
        Err(e) => serde_json::Value::String(format!("Error getting client version: {e}")),
    };

    let block_number = match client.block_number().await {
        Ok(n) => serde_json::json!(n),
        Err(e) => serde_json::Value::String(format!("Error getting block number: {e}")),
    };

    let chain_id_val = match client.chain_id().await {
        Ok(n) => serde_json::json!(n),
        Err(_) => {
            // Fall back to config value
            if let Ok(n) = config_chain_id.parse::<u64>() {
                serde_json::json!(n)
            } else {
                serde_json::Value::String(config_chain_id.to_string())
            }
        }
    };

    let chain = serde_json::Value::String(config_chain_id.to_string());

    let syncing_val = match client.syncing().await {
        Ok(v) => v,
        Err(e) => serde_json::Value::String(format!("Error getting syncing status: {e}")),
    };

    EthereumRpcResponse {
        version,
        block_number,
        chain_id: chain_id_val,
        chain,
        syncing: syncing_val,
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/about/ethereum-rpc/",
    tag = "about",
    responses(
        (status = 200, description = "Ethereum RPC node info", body = EthereumRpcResponse),
        (status = 404, description = "No Ethereum node URL configured"),
    )
)]
pub async fn ethereum_rpc(State(state): State<AppState>) -> impl IntoResponse {
    let rpc_url = match state.config.ethereum_node_url.as_deref() {
        Some(url) if !url.is_empty() => url,
        _ => {
            return ApiError::not_found("No Ethereum node URL configured").into_response();
        }
    };

    // If comma-separated multi-RPC, use only the first for the health check
    let first_url = rpc_url.split(',').next().unwrap_or(rpc_url);
    let response = rpc_info(first_url, &state.config.chain_id).await;
    (StatusCode::OK, Json(response)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/about/ethereum-tracing-rpc/",
    tag = "about",
    responses(
        (status = 200, description = "Ethereum tracing RPC node info", body = EthereumRpcResponse),
        (status = 404, description = "No tracing RPC URL configured"),
    )
)]
pub async fn ethereum_tracing_rpc(State(state): State<AppState>) -> impl IntoResponse {
    let rpc_url = match state.config.ethereum_tracing_node_url.as_deref() {
        Some(url) if !url.is_empty() => url,
        _ => {
            return ApiError::not_found("No Ethereum tracing node URL configured").into_response();
        }
    };

    let first_url = rpc_url.split(',').next().unwrap_or(rpc_url);
    let response = rpc_info(first_url, &state.config.chain_id).await;
    (StatusCode::OK, Json(response)).into_response()
}

// ── D-3: Deployments ─────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, Default)]
pub struct DeploymentsParams {
    pub version: Option<String>,
    pub contract: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentContractResponse {
    pub contract_name: String,
    pub address: String,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentResponse {
    pub version: String,
    pub contracts: Vec<DeploymentContractResponse>,
}

#[utoipa::path(
    get,
    path = "/api/v1/about/deployments/",
    tag = "about",
    params(
        ("version" = Option<String>, Query, description = "Filter by Safe version"),
        ("contract" = Option<String>, Query, description = "Filter by contract name"),
    ),
    responses(
        (status = 200, description = "List of Safe contract deployments by version", body = Vec<DeploymentResponse>),
        (status = 404, description = "Provided version does not exist"),
    )
)]
pub async fn deployments(
    State(state): State<AppState>,
    Query(params): Query<DeploymentsParams>,
) -> impl IntoResponse {
    // Query master copies from DB and group by version
    let master_copies = sqlx::query_as::<_, common::models::safe_master_copy::SafeMasterCopy>(
        "SELECT * FROM history_safemastercopy ORDER BY version",
    )
    .fetch_all(&*state.db)
    .await;

    let master_copies = match master_copies {
        Ok(mc) => mc,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Query proxy factories from DB
    let proxy_factories = sqlx::query_as::<_, common::models::proxy_factory::ProxyFactory>(
        "SELECT * FROM history_proxyfactory ORDER BY initial_block_number",
    )
    .fetch_all(&*state.db)
    .await;

    let proxy_factories = match proxy_factories {
        Ok(pf) => pf,
        Err(e) => return ApiError::internal(&e.to_string()).into_response(),
    };

    // Build version -> contracts map
    use std::collections::BTreeMap;
    let mut version_map: BTreeMap<String, Vec<DeploymentContractResponse>> = BTreeMap::new();

    for mc in &master_copies {
        let contract_name = if mc.l2 { "SafeL2" } else { "Safe" };

        // Apply contract filter
        if let Some(ref filter_contract) = params.contract {
            if !filter_contract.eq_ignore_ascii_case(contract_name) {
                continue;
            }
        }

        version_map
            .entry(mc.version.clone())
            .or_default()
            .push(DeploymentContractResponse {
                contract_name: contract_name.to_string(),
                address: to_checksum_hex(&mc.address),
            });
    }

    // Add proxy factories as a special "ProxyFactory" entry under a synthetic version
    if params.contract.is_none()
        || params
            .contract
            .as_ref()
            .is_some_and(|c| c.eq_ignore_ascii_case("ProxyFactory"))
    {
        for pf in &proxy_factories {
            // Group proxy factories under a synthetic version based on what we have
            let version = "factories".to_string();
            version_map
                .entry(version)
                .or_default()
                .push(DeploymentContractResponse {
                    contract_name: "ProxyFactory".to_string(),
                    address: to_checksum_hex(&pf.address),
                });
        }
    }

    // Apply version filter
    if let Some(ref filter_version) = params.version {
        if !version_map.contains_key(filter_version) {
            return StatusCode::NOT_FOUND.into_response();
        }
    }

    let mut result: Vec<DeploymentResponse> = Vec::new();
    for (version, contracts) in &version_map {
        if let Some(ref filter_version) = params.version {
            if version != filter_version {
                continue;
            }
        }
        result.push(DeploymentResponse {
            version: version.clone(),
            contracts: contracts
                .iter()
                .map(|c| DeploymentContractResponse {
                    contract_name: c.contract_name.clone(),
                    address: c.address.clone(),
                })
                .collect(),
        });
    }

    (StatusCode::OK, Json(result)).into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    use crate::routes;
    use crate::test_utils::test_state;

    use super::*;

    #[tokio::test]
    async fn about_returns_json() {
        let app = routes::router().with_state(test_state());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/about/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);

        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(json["name"], "Safe Transaction Indexer (Rust)");
        assert_eq!(json["apiVersion"], "v1");
        assert!(json["settings"]["ethL2Network"].is_boolean());
        assert!(json["settings"]["ethReorgBlocks"].is_number());
    }

    // ── D-1: ethereum-rpc tests ──────────────────────────────────────────

    #[tokio::test]
    async fn ethereum_rpc_returns_404_when_no_node_url() {
        let app = routes::router().with_state(test_state());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/about/ethereum-rpc/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        // test_state has ethereum_node_url = None, so should 404
        assert_eq!(response.status(), 404);
    }

    // ── D-2: ethereum-tracing-rpc tests ──────────────────────────────────

    #[tokio::test]
    async fn ethereum_tracing_rpc_returns_404_when_no_tracing_url() {
        let app = routes::router().with_state(test_state());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/about/ethereum-tracing-rpc/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        // test_state has ethereum_tracing_node_url = None, so should 404
        assert_eq!(response.status(), 404);
    }

    // ── D-1/D-2: EthereumRpcResponse serialization ──────────────────────

    #[test]
    fn ethereum_rpc_response_serializes_camel_case() {
        let resp = EthereumRpcResponse {
            version: serde_json::Value::String("Geth/v1.0.0".to_string()),
            block_number: serde_json::json!(12345),
            chain_id: serde_json::json!(146),
            chain: serde_json::Value::String("146".to_string()),
            syncing: serde_json::json!(false),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"version\""));
        assert!(json.contains("\"blockNumber\""));
        assert!(json.contains("\"chainId\""));
        assert!(json.contains("\"chain\""));
        assert!(json.contains("\"syncing\""));
    }

    #[test]
    fn ethereum_rpc_response_tolerates_error_strings() {
        let resp = EthereumRpcResponse {
            version: serde_json::Value::String("Error getting client version: timeout".to_string()),
            block_number: serde_json::Value::String("Error getting block number: timeout".to_string()),
            chain_id: serde_json::json!(1),
            chain: serde_json::Value::String("1".to_string()),
            syncing: serde_json::Value::String("Error getting syncing status: timeout".to_string()),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("Error getting client version"));
        assert!(json.contains("Error getting block number"));
    }

    // ── D-3: Deployments response serialization ─────────────────────────

    #[test]
    fn deployment_response_serializes_camel_case() {
        let resp = DeploymentResponse {
            version: "1.3.0".to_string(),
            contracts: vec![
                DeploymentContractResponse {
                    contract_name: "Safe".to_string(),
                    address: "0x0000000000000000000000000000000000000001".to_string(),
                },
                DeploymentContractResponse {
                    contract_name: "SafeL2".to_string(),
                    address: "0x0000000000000000000000000000000000000002".to_string(),
                },
            ],
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"version\""));
        assert!(json.contains("\"contractName\""));
        assert!(json.contains("\"contracts\""));
        assert!(json.contains("\"address\""));
    }

    #[test]
    fn deployments_params_default_has_no_filters() {
        let params = DeploymentsParams::default();
        assert!(params.version.is_none());
        assert!(params.contract.is_none());
    }
}
