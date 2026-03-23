use axum::extract::Request;
use axum::http::Uri;
use axum::middleware::Next;
use axum::response::Response;

/// Middleware that appends a trailing slash to request paths that lack one.
/// This mirrors Django's `APPEND_SLASH = True` behaviour, which the
/// Safe client-gateway relies on (it sends requests without trailing slashes).
#[allow(dead_code)]
pub async fn append_trailing_slash(mut req: Request, next: Next) -> Response {
    let path = req.uri().path();

    if !path.ends_with('/') && !path.contains('.') {
        let new_path = format!("{}/", path);
        let mut parts = req.uri().clone().into_parts();
        parts.path_and_query = Some(
            if let Some(q) = req.uri().query() {
                format!("{}?{}", new_path, q).parse().unwrap()
            } else {
                new_path.parse().unwrap()
            },
        );
        if let Ok(uri) = Uri::from_parts(parts) {
            *req.uri_mut() = uri;
        }
    }

    next.run(req).await
}
