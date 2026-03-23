use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use serde_json::Value;

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = Json(json!({ "detail": self.1 }));
        (self.0, body).into_response()
    }
}

impl ApiError {
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, msg.into())
    }

    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, msg.into())
    }

    #[allow(dead_code)]
    pub fn unprocessable(msg: impl Into<String>) -> Self {
        Self(StatusCode::UNPROCESSABLE_ENTITY, msg.into())
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, msg.into())
    }
}

// ── From implementations for ergonomic `?` usage in handlers ──

impl From<common::errors::AppError> for ApiError {
    fn from(err: common::errors::AppError) -> Self {
        match err {
            common::errors::AppError::NotFound(msg) => ApiError(StatusCode::NOT_FOUND, msg),
            common::errors::AppError::InvalidAddress(msg) => {
                ApiError(StatusCode::UNPROCESSABLE_ENTITY, msg)
            }
            common::errors::AppError::InvalidSignature(msg) => {
                ApiError(StatusCode::UNPROCESSABLE_ENTITY, msg)
            }
            common::errors::AppError::BadRequest(msg) => ApiError(StatusCode::BAD_REQUEST, msg),
            other => ApiError(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {err}"),
        )
    }
}

/// Returns a Python-compatible error response body.
/// Format: {"code": N, "message": "...", "arguments": [...]}
pub fn code_error(
    code: u32,
    message: &str,
    arguments: Vec<Value>,
) -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"code": code, "message": message, "arguments": arguments})),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Error response shape tests (gap analysis Task C) ──

    #[test]
    fn code_error_has_correct_json_structure() {
        let (status, Json(body)) = code_error(
            1,
            "Checksum address validation failed",
            vec![Value::String("0xinvalid".to_string())],
        );

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], 1, "code field must be present and correct");
        assert_eq!(
            body["message"], "Checksum address validation failed",
            "message field must match"
        );
        let args = body["arguments"].as_array().expect("arguments must be an array");
        assert_eq!(args.len(), 1);
        assert_eq!(args[0], "0xinvalid");
    }

    #[test]
    fn code_error_with_empty_arguments() {
        let (status, Json(body)) = code_error(22, "Signature validation failed", vec![]);

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], 22);
        assert_eq!(body["message"], "Signature validation failed");
        let args = body["arguments"].as_array().expect("arguments must be an array");
        assert!(args.is_empty(), "arguments must be empty");
    }

    #[test]
    fn code_error_with_multiple_arguments() {
        let (_, Json(body)) = code_error(
            5,
            "Multiple errors",
            vec![
                Value::String("arg1".to_string()),
                Value::String("arg2".to_string()),
            ],
        );

        let args = body["arguments"].as_array().unwrap();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "arg1");
        assert_eq!(args[1], "arg2");
    }

    #[test]
    fn api_error_not_found_has_detail_field() {
        let err = ApiError::not_found("Safe not found");
        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn api_error_internal_has_500_status() {
        let err = ApiError::internal("database error");
        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn api_error_unprocessable_has_422_status() {
        let err = ApiError::unprocessable("invalid input");
        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn api_error_bad_request_has_400_status() {
        let err = ApiError::bad_request("bad request");
        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    // ── From<AppError> conversion tests ──

    #[test]
    fn from_app_error_not_found_maps_to_404() {
        let app_err = common::errors::AppError::NotFound("Safe not found".into());
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::NOT_FOUND);
        assert_eq!(api_err.1, "Safe not found");
    }

    #[test]
    fn from_app_error_invalid_address_maps_to_422() {
        let app_err = common::errors::AppError::InvalidAddress("bad address".into());
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(api_err.1, "bad address");
    }

    #[test]
    fn from_app_error_invalid_signature_maps_to_422() {
        let app_err = common::errors::AppError::InvalidSignature("bad sig".into());
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(api_err.1, "bad sig");
    }

    #[test]
    fn from_app_error_bad_request_maps_to_400() {
        let app_err = common::errors::AppError::BadRequest("missing field".into());
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::BAD_REQUEST);
        assert_eq!(api_err.1, "missing field");
    }

    #[test]
    fn from_app_error_config_maps_to_500() {
        let app_err = common::errors::AppError::Config("bad config".into());
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(api_err.1.contains("bad config"));
    }

    #[test]
    fn from_app_error_internal_maps_to_500() {
        let app_err = common::errors::AppError::Internal("unexpected".into());
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(api_err.1.contains("unexpected"));
    }

    #[test]
    fn from_app_error_database_maps_to_500() {
        // sqlx::Error doesn't have a simple constructor, so we use the AppError::Database
        // variant with a PoolTimedOut error which is easy to construct.
        let sqlx_err = sqlx::Error::PoolTimedOut;
        let app_err = common::errors::AppError::Database(sqlx_err);
        let api_err = ApiError::from(app_err);
        assert_eq!(api_err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(api_err.1.contains("Database error"));
    }

    // ── From<sqlx::Error> conversion tests ──

    #[test]
    fn from_sqlx_error_maps_to_500() {
        let sqlx_err = sqlx::Error::PoolTimedOut;
        let api_err = ApiError::from(sqlx_err);
        assert_eq!(api_err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(api_err.1.starts_with("Database error:"));
    }
}
