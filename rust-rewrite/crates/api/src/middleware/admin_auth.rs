use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

/// Extractor that validates the `Authorization: Bearer <key>` header against
/// the configured `ADMIN_API_KEY`. If the header is missing or the key does
/// not match, returns 403 Forbidden.
///
/// Uses the standard `Authorization` header to avoid CORS preflight issues
/// with custom headers.
///
/// Example:
/// ```ignore
/// async fn my_handler(_admin: AdminAuth, ...) -> impl IntoResponse { ... }
/// ```
pub struct AdminAuth;

impl FromRequestParts<AppState> for AdminAuth {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let expected = match &state.config.admin_api_key {
            Some(key) if !key.is_empty() => key,
            _ => {
                return Err((
                    StatusCode::FORBIDDEN,
                    "Admin API not enabled (set ADMIN_API_KEY)",
                )
                    .into_response())
            }
        };

        let provided = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));

        match provided {
            Some(k) if k == expected => Ok(AdminAuth),
            _ => Err(
                (StatusCode::FORBIDDEN, "Invalid or missing Authorization: Bearer <key>").into_response(),
            ),
        }
    }
}
