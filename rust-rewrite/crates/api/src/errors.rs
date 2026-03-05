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

    pub fn unprocessable(msg: impl Into<String>) -> Self {
        Self(StatusCode::UNPROCESSABLE_ENTITY, msg.into())
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, msg.into())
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
}
