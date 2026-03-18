use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

/// Extractor that validates the `X-Admin-Key` header against the configured
/// `ADMIN_API_KEY`. If the key is missing, empty, or does not match, returns
/// 403 Forbidden. Include this as a parameter in any handler that requires
/// admin access.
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
            .get("x-admin-key")
            .and_then(|v| v.to_str().ok());

        match provided {
            Some(k) if k == expected => Ok(AdminAuth),
            _ => Err(
                (StatusCode::FORBIDDEN, "Invalid or missing X-Admin-Key").into_response(),
            ),
        }
    }
}
