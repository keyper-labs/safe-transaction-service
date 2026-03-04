pub mod about;
pub mod health;

use axum::routing::get;
use axum::Router;

use crate::state::AppState;

pub fn v1_router() -> Router<AppState> {
    Router::new().route("/about/", get(about::about))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/check/", get(health::health_check))
        .nest("/api/v1", v1_router())
}
