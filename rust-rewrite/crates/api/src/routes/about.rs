use axum::extract::State;
use axum::Json;
use serde::Serialize;

use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutResponse {
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub secure: bool,
    pub settings: AboutSettings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutSettings {
    pub eth_l2_network: bool,
    pub eth_reorg_blocks: u64,
}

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
