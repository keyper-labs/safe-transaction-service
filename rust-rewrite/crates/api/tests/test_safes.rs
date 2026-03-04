mod helpers;

use axum::body::Body;
use axum::http::{Request, StatusCode};

use helpers::{clean_db, response_json, seed_db, test_app, test_pool};

// ---------------------------------------------------------------------------
// Seed data addresses (checksummed versions computed from seed_qa.sql).
// Safe:        0xAaAA000000000000000000000000000000000000
// Owner:       0xCCcC000000000000000000000000000000000000
// MasterCopy:  0xDDDd000000000000000000000000000000000000
// ---------------------------------------------------------------------------

/// Helper: build a GET request for the given URI.
fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

// ==========================================================================
// GET /api/v1/safes/{address}/
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_info_returns_200_for_seeded_safe() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    // Use the checksummed form of 0xaaaa...0000
    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK, "body: {json}");
    // Verify key fields from the seed data
    assert_eq!(json["threshold"], 1);
    assert_eq!(json["nonce"], "0");
    // owners should contain the checksummed owner address
    let owners = json["owners"].as_array().expect("owners should be an array");
    assert_eq!(owners.len(), 1);
    // masterCopy should be present (camelCase)
    assert!(json["masterCopy"].is_string(), "masterCopy missing");
    // fallbackHandler should be present
    assert!(json["fallbackHandler"].is_string(), "fallbackHandler missing");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_info_returns_404_for_unknown_address() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    // Valid checksum address that does not exist in seed data
    let (status, _json) =
        response_json(app, get("/api/v1/safes/0x0000000000000000000000000000000000000001/")).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_info_returns_422_for_invalid_address() {
    let pool = test_pool().await;
    let app = test_app(pool).await;

    // Malformed address (too short)
    let (status, json) = response_json(app, get("/api/v1/safes/0xINVALID/")).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // The code_error format has a "code" field
    assert_eq!(json["code"], 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_info_response_has_expected_fields() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    // All expected fields should be present (camelCase serialization)
    assert!(json.get("address").is_some(), "missing address");
    assert!(json.get("nonce").is_some(), "missing nonce");
    assert!(json.get("threshold").is_some(), "missing threshold");
    assert!(json.get("owners").is_some(), "missing owners");
    assert!(json.get("masterCopy").is_some(), "missing masterCopy");
    assert!(json.get("modules").is_some(), "missing modules");
    assert!(json.get("fallbackHandler").is_some(), "missing fallbackHandler");
    assert!(json.get("guard").is_some(), "missing guard");
    assert!(json.get("version").is_some(), "missing version");
}

// ==========================================================================
// GET /api/v1/safes/{address}/creation/
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_creation_returns_200_for_seeded_safe() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) = response_json(
        app,
        get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/creation/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body: {json}");
    // Should have a created timestamp
    assert!(json["created"].is_string(), "missing created");
    // transactionHash should be present (camelCase)
    assert!(json["transactionHash"].is_string(), "missing transactionHash");
    // creator should be present
    assert!(json["creator"].is_string() || json["creator"].is_null(), "unexpected creator type");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_creation_returns_404_for_unknown_address() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, _json) = response_json(
        app,
        get("/api/v1/safes/0x0000000000000000000000000000000000000001/creation/"),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_creation_returns_422_for_invalid_address() {
    let pool = test_pool().await;
    let app = test_app(pool).await;

    let (status, json) = response_json(
        app,
        get("/api/v1/safes/0xNOTHEX/creation/"),
    )
    .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json["code"], 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn safe_creation_response_has_expected_fields() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) = response_json(
        app,
        get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/creation/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    // All expected fields should be present (camelCase serialization)
    assert!(json.get("created").is_some(), "missing created");
    assert!(json.get("creator").is_some(), "missing creator");
    assert!(json.get("transactionHash").is_some(), "missing transactionHash");
    assert!(json.get("factoryAddress").is_some(), "missing factoryAddress");
    assert!(json.get("masterCopy").is_some(), "missing masterCopy");
    assert!(json.get("setupData").is_some(), "missing setupData");
    assert!(json.get("saltNonce").is_some(), "missing saltNonce");
    assert!(json.get("dataDecoded").is_some(), "missing dataDecoded");
    assert!(json.get("userOperation").is_some(), "missing userOperation");
}
