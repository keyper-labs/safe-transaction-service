use axum::body::Body;
use axum::extract::{MatchedPath, Request};
use axum::http::{header, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use md5::{Digest, Md5};

/// Per-path Cache-Control max-age overrides.
/// Patterns use axum's `MatchedPath` syntax (e.g. `/api/v1/safes/{address}/creation/`).
const PATH_TTLS: &[(&str, u64)] = &[
    // Health
    ("/check/", 60),
    // About (v1)
    ("/api/v1/about/", 300),
    ("/api/v1/about/ethereum-rpc/", 15),
    ("/api/v1/about/ethereum-tracing-rpc/", 15),
    ("/api/v1/about/indexing/", 15),
    ("/api/v1/about/singletons/", 15),
    ("/api/v1/about/deployments/", 60),
    // Immutable / long-lived resources (v1)
    ("/api/v1/safes/{address}/creation/", 3600),
    ("/api/v1/transfer/{transfer_id}/", 3600),
    ("/api/v1/module-transaction/{module_transaction_id}/", 3600),
    // Short-lived lookups (v1)
    ("/api/v1/owners/{address}/safes/", 15),
    ("/api/v1/modules/{address}/safes/", 15),
    // Token / contract metadata (v1)
    ("/api/v1/tokens/lists/", 60),
    ("/api/v1/tokens/", 60),
    ("/api/v1/tokens/{address}/", 60),
    ("/api/v1/contracts/", 60),
    ("/api/v1/contracts/{address}/", 60),
    // About (v2) — same TTLs as v1 equivalents
    ("/api/v2/about/", 300),
    ("/api/v2/about/ethereum-rpc/", 15),
    ("/api/v2/about/ethereum-tracing-rpc/", 15),
    ("/api/v2/about/indexing/", 15),
    ("/api/v2/about/singletons/", 15),
    ("/api/v2/about/deployments/", 60),
    // V2 equivalents
    ("/api/v2/owners/{address}/safes/", 15),
    ("/api/v2/modules/{address}/safes/", 15),
    ("/api/v2/tokens/", 60),
    ("/api/v2/tokens/{address}/", 60),
    ("/api/v2/contracts/", 60),
    ("/api/v2/contracts/{address}/", 60),
];

/// Default max-age for GET endpoints not in the explicit map.
const DEFAULT_MAX_AGE: u64 = 15;

/// Look up the Cache-Control max-age for a matched path pattern.
fn ttl_for_path(path: &str) -> u64 {
    for &(pattern, ttl) in PATH_TTLS {
        if pattern == path {
            return ttl;
        }
    }
    DEFAULT_MAX_AGE
}

/// Axum middleware that adds ETag, Cache-Control, and If-None-Match → 304 support
/// for GET requests returning 200 OK.
///
/// Flow:
/// 1. Non-GET requests pass through untouched.
/// 2. For GET requests, the inner handler runs first.
/// 3. If the response is 200 OK, the body is hashed (MD5) to produce a weak ETag.
/// 4. If the request carried `If-None-Match` matching the computed ETag, a 304 Not
///    Modified response is returned with an empty body.
/// 5. Otherwise the original response is returned with `ETag` and `Cache-Control`
///    headers added.
pub async fn cache_middleware(req: Request, next: Next) -> Response {
    // Only apply caching logic to GET requests.
    if req.method() != Method::GET {
        return next.run(req).await;
    }

    // Extract If-None-Match from the request before forwarding.
    let if_none_match = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_owned());

    // Extract the matched path pattern for TTL lookup.
    let matched_path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|mp| mp.as_str().to_owned());

    // Run the inner handler.
    let response = next.run(req).await;

    // Only process successful (200) responses.
    if response.status() != StatusCode::OK {
        return response;
    }

    // Split the response so we can read the body.
    let (mut parts, body) = response.into_parts();

    // Collect the full body bytes. Use a generous limit (256 MB).
    let body_bytes = match axum::body::to_bytes(body, 256 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => {
            // If we cannot read the body, return a 500 without caching headers.
            return Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(Body::empty())
                .unwrap();
        }
    };

    // Compute weak ETag: W/"<hex-encoded-md5>"
    let mut hasher = Md5::new();
    hasher.update(&body_bytes);
    let hash = hasher.finalize();
    let etag = format!("W/\"{:x}\"", hash);

    // Determine Cache-Control max-age.
    let max_age = matched_path
        .as_deref()
        .map(ttl_for_path)
        .unwrap_or(DEFAULT_MAX_AGE);

    // Check If-None-Match.
    if let Some(ref inm) = if_none_match {
        // The header may contain multiple ETags separated by commas, or `*`.
        if inm.trim() == "*" || inm.split(',').any(|t| t.trim() == etag) {
            parts.status = StatusCode::NOT_MODIFIED;
            parts
                .headers
                .insert(header::ETAG, etag.parse().unwrap());
            parts.headers.insert(
                header::CACHE_CONTROL,
                format!("max-age={max_age}").parse().unwrap(),
            );
            return Response::from_parts(parts, Body::empty());
        }
    }

    // Set ETag and Cache-Control on the original response.
    parts
        .headers
        .insert(header::ETAG, etag.parse().unwrap());
    parts.headers.insert(
        header::CACHE_CONTROL,
        format!("max-age={max_age}").parse().unwrap(),
    );

    Response::from_parts(parts, Body::from(body_bytes))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::middleware as axum_mw;
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::Router;
    use tower::ServiceExt;

    use super::*;

    /// Helper: build a minimal router with our caching middleware.
    fn test_app() -> Router {
        Router::new()
            .route(
                "/check/",
                get(|| async { (StatusCode::OK, "healthy") }),
            )
            .route(
                "/api/v1/safes/{address}/creation/",
                get(|| async { (StatusCode::OK, "creation data") }),
            )
            .route(
                "/api/v1/some-endpoint/",
                get(|| async { (StatusCode::OK, "default ttl") }),
            )
            .route(
                "/not-found/",
                get(|| async { StatusCode::NOT_FOUND.into_response() }),
            )
            .route(
                "/post-only/",
                post(|| async { (StatusCode::OK, "posted") }),
            )
            .layer(axum_mw::from_fn(cache_middleware))
    }

    #[tokio::test]
    async fn test_etag_set_on_get() {
        let app = test_app();

        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/check/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        // ETag header should be present and start with W/"
        let etag = response
            .headers()
            .get(header::ETAG)
            .expect("ETag header missing");
        let etag_str = etag.to_str().unwrap();
        assert!(
            etag_str.starts_with("W/\""),
            "ETag should be weak: {etag_str}"
        );
        assert!(etag_str.ends_with('"'), "ETag should end with quote");

        // Body should still be present.
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"healthy");
    }

    #[tokio::test]
    async fn test_etag_not_set_on_post() {
        let app = test_app();

        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/post-only/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers().get(header::ETAG).is_none(),
            "POST response should not have ETag"
        );
    }

    #[tokio::test]
    async fn test_if_none_match_returns_304() {
        // First request: get the ETag.
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/check/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let etag = response
            .headers()
            .get(header::ETAG)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();

        // Second request: send If-None-Match with the ETag.
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/check/")
                    .header(header::IF_NONE_MATCH, &etag)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);

        // ETag should still be present in the 304 response.
        let returned_etag = response
            .headers()
            .get(header::ETAG)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(returned_etag, etag);

        // Body should be empty on 304.
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert!(body.is_empty(), "304 body should be empty");
    }

    #[tokio::test]
    async fn test_etag_mismatch_returns_200() {
        let app = test_app();

        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/check/")
                    .header(header::IF_NONE_MATCH, "W/\"bogus\"")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"healthy");
    }

    #[tokio::test]
    async fn test_cache_control_set() {
        let app = test_app();

        // /check/ should have max-age=60.
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/check/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let cc = response
            .headers()
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(cc, "max-age=60");

        // /api/v1/safes/{address}/creation/ should have max-age=3600.
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/safes/0x1234567890abcdef1234567890abcdef12345678/creation/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let cc = response
            .headers()
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(cc, "max-age=3600");

        // /api/v1/some-endpoint/ should have the default max-age=15.
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/some-endpoint/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let cc = response
            .headers()
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(cc, "max-age=15");
    }

    #[tokio::test]
    async fn test_non_200_no_etag() {
        let app = test_app();

        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/not-found/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(
            response.headers().get(header::ETAG).is_none(),
            "Non-200 response should not have ETag"
        );
        assert!(
            response.headers().get(header::CACHE_CONTROL).is_none(),
            "Non-200 response should not have Cache-Control"
        );
    }
}
