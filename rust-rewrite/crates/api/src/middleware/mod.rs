pub mod admin_auth;
pub mod caching;
pub mod metrics;
pub mod trailing_slash;

use std::time::Duration;

use axum::http::{header, Method};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::Level;

/// Build a CORS layer. If `CORS_ALLOWED_ORIGINS` is set (comma-separated),
/// only those origins are allowed; otherwise all origins are permitted.
pub fn cors_layer() -> CorsLayer {
    let allow_origin = match std::env::var("CORS_ALLOWED_ORIGINS") {
        Ok(val) if !val.is_empty() => {
            let origins: Vec<_> = val
                .split(',')
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            AllowOrigin::list(origins)
        }
        _ => AllowOrigin::any(),
    };

    CorsLayer::new()
        .allow_origin(allow_origin)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::ACCEPT,
            header::IF_NONE_MATCH,
        ])
        .expose_headers([header::CONTENT_TYPE, header::ETAG])
        .max_age(Duration::from_secs(3600))
}

/// Build a request-logging layer that logs method, URI, status, and latency.
pub fn request_logging_layer() -> TraceLayer<tower_http::classify::SharedClassifier<tower_http::classify::ServerErrorsAsFailures>> {
    TraceLayer::new_for_http()
        .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
        .on_response(DefaultOnResponse::new().level(Level::INFO).latency_unit(tower_http::LatencyUnit::Millis))
}
