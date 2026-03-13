mod helpers;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serial_test::serial;

use helpers::{clean_db, response_json, seed_db, test_app, test_pool};

// ---------------------------------------------------------------------------
// Seed data addresses (checksummed versions computed from seed_qa.sql).
// Safe 1:      0xAaAA000000000000000000000000000000000000 (threshold=1, nonce=0, 1 owner)
// Safe 2:      0x2222000000000000000000000000000000000000 (threshold=2, 3 owners)
// Owner:       0xCCcC000000000000000000000000000000000000
// Owner2:      0x3333000000000000000000000000000000000000
// Owner3:      0x4444000000000000000000000000000000000000
// MasterCopy:  0xDDdD000000000000000000000000000000000000
// EthTxHash:   0xBBbB000000000000000000000000000000000000000000000000000000000000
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
#[serial]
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
    // Verify the owner contains the "CCcC" or "cccc" pattern (case-insensitive)
    let owner_str = owners[0].as_str().expect("owner must be a string");
    assert!(
        owner_str.to_lowercase().contains("cccc"),
        "owner address should contain 'cccc', got: {owner_str}"
    );
    // masterCopy should be present (camelCase) and contain the DDdD pattern
    assert!(json["masterCopy"].is_string(), "masterCopy missing");
    let master_copy_str = json["masterCopy"].as_str().unwrap();
    assert!(
        master_copy_str.to_lowercase().contains("dddd"),
        "masterCopy should contain 'dddd', got: {master_copy_str}"
    );
    // fallbackHandler should be present
    assert!(json["fallbackHandler"].is_string(), "fallbackHandler missing");
}

#[tokio::test]
#[serial]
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
#[serial]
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
#[serial]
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
// GET /api/v1/safes/{address}/ — Safe 2 (multi-owner)
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_multi_owner_safe_has_threshold_2() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    // Safe 2: 0x2222... — threshold=2, 3 owners
    let (status, json) =
        response_json(app, get("/api/v1/safes/0x2222000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK, "body: {json}");
    assert_eq!(json["threshold"], 2, "Safe 2 threshold must be 2");

    let owners = json["owners"].as_array().expect("owners should be an array");
    assert_eq!(owners.len(), 3, "Safe 2 must have exactly 3 owners");
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_multi_owner_safe_owners_contains_all_three() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0x2222000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK, "body: {json}");

    let owners = json["owners"].as_array().expect("owners should be an array");
    let owners_lower: Vec<String> = owners
        .iter()
        .map(|o| o.as_str().unwrap_or("").to_lowercase())
        .collect();

    assert!(
        owners_lower.iter().any(|o| o.contains("cccc")),
        "owners must contain 0xcccc address, got: {owners_lower:?}"
    );
    assert!(
        owners_lower.iter().any(|o| o.contains("3333")),
        "owners must contain 0x3333 address, got: {owners_lower:?}"
    );
    assert!(
        owners_lower.iter().any(|o| o.contains("4444")),
        "owners must contain 0x4444 address, got: {owners_lower:?}"
    );
}

// ==========================================================================
// GET /api/v1/safes/{address}/creation/
// ==========================================================================

#[tokio::test]
#[serial]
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
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_creation_transaction_hash_matches_seeded_eth_tx() {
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
    // EthTxHash is 0xBBbB... — verify transactionHash contains "bbbb" (case-insensitive)
    let tx_hash = json["transactionHash"]
        .as_str()
        .expect("transactionHash must be a string");
    assert!(
        tx_hash.to_lowercase().contains("bbbb"),
        "transactionHash should contain 'bbbb' (seeded 0xBBbB... eth tx hash), got: {tx_hash}"
    );
}

#[tokio::test]
#[serial]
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
#[serial]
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

// ==========================================================================
// Ported from Python test_safe_info_view: nonce field is a string (Python: int)
// In Rust it's a string; Python returns it as an int. Verify nonce is "0".
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_nonce_is_string_zero_for_seeded_safe() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK, "body: {json}");
    // Python returns nonce as int; Rust returns as string "0"
    assert_eq!(json["nonce"].as_str().unwrap(), "0");
}

// ==========================================================================
// Ported from Python test_safe_info_view: guard field defaults to NULL_ADDRESS
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_guard_defaults_to_null_address() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    // Guard is NULL in seed -> should be 0x0000...0000
    let guard = json["guard"].as_str().unwrap();
    assert_eq!(
        guard, "0x0000000000000000000000000000000000000000",
        "guard must default to null address when not set"
    );
}

// ==========================================================================
// Ported from Python test_safe_info_view: modules field is empty array for Safe 1
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_modules_empty_for_seeded_safe() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    let modules = json["modules"].as_array().expect("modules must be array");
    assert!(modules.is_empty(), "Safe 1 has no modules, got: {modules:?}");
}

// ==========================================================================
// Ported from Python test_safe_info_view: address is checksummed in response
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_address_is_checksummed() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    // Request with lowercase
    let (status, json) =
        response_json(app, get("/api/v1/safes/0xaaaa000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    let addr = json["address"].as_str().unwrap();
    // Must be a valid 42-char hex address starting with 0x
    assert!(addr.starts_with("0x"), "address must start with 0x");
    assert_eq!(addr.len(), 42, "address must be 42 chars");
    // Must contain "aaaa" pattern (case-insensitive)
    assert!(
        addr.to_lowercase().contains("aaaa"),
        "address should contain aaaa, got: {addr}"
    );
}

// ==========================================================================
// Ported from Python test_safe_creation_view: invalid address returns 422
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_creation_short_invalid_address_returns_422() {
    let pool = test_pool().await;
    let app = test_app(pool).await;

    // Python tests "0x2A" as invalid
    let (status, json) = response_json(app, get("/api/v1/safes/0x2A/creation/")).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json["code"], 1);
}

// ==========================================================================
// Ported from Python test_safe_info_view: version comes from master_copy table
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_version_from_master_copy() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    // Seed data has master_copy 0xdddd... with version "1.3.0"
    let version = json["version"].as_str().unwrap();
    assert_eq!(version, "1.3.0", "version should come from SafeMasterCopy table");
}

// ==========================================================================
// Ported from Python test_safe_info_view: fallback_handler is present
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_fallback_handler_is_null_address() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    let fallback = json["fallbackHandler"].as_str().unwrap();
    assert_eq!(
        fallback, "0x0000000000000000000000000000000000000000",
        "fallback_handler should be the null address from seed data"
    );
}

// ==========================================================================
// Ported from Python test_safe_info_view: Safe 2 version (same master copy)
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn safe_info_safe2_has_same_master_copy_version() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) =
        response_json(app, get("/api/v1/safes/0x2222000000000000000000000000000000000000/")).await;

    assert_eq!(status, StatusCode::OK);
    // Safe 2 also uses 0xdddd... master copy -> version "1.3.0"
    let version = json["version"].as_str().unwrap();
    assert_eq!(version, "1.3.0");
}

// ==========================================================================
// Ported from Python test_safe_creation_view: response has camelCase fields
// ==========================================================================

#[tokio::test]
#[serial]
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
