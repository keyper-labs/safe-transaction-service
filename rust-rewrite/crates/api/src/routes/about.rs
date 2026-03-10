use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Serialize;

use crate::errors::ApiError;
use crate::state::AppState;
use common::repositories::indexing::IndexingRepo;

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
        name: "Safe Transaction Service".to_string(),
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
    pub erc20_block_number: Option<i64>,
    pub erc20_synced: bool,
    pub master_copies_block_number: Option<i64>,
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
            let response = IndexingStatusResponse {
                current_block_number: status.current_block_number,
                erc20_block_number: status.erc20_block_number,
                erc20_synced: status.erc20_synced,
                master_copies_block_number: status.master_copies_block_number,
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

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    use crate::routes;
    use crate::test_utils::test_state;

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

        assert_eq!(json["name"], "Safe Transaction Service");
        assert_eq!(json["apiVersion"], "v1");
        assert!(json["settings"]["ethL2Network"].is_boolean());
        assert!(json["settings"]["ethReorgBlocks"].is_number());
    }
}
