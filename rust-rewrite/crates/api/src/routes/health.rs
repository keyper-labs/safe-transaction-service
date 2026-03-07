use axum::http::StatusCode;
use axum::response::IntoResponse;

#[utoipa::path(
    get,
    path = "/check/",
    tag = "health",
    responses(
        (status = 200, description = "Health check OK")
    )
)]
pub async fn health_check() -> impl IntoResponse {
    (StatusCode::OK, "Ok")
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    use crate::routes;
    use crate::test_utils::test_state;

    #[tokio::test]
    async fn health_check_returns_200() {
        let app = routes::router().with_state(test_state());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/check/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);
    }
}
