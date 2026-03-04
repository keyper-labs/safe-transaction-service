#[path = "helpers.rs"]
mod helpers;

use axum::{body::Body, http::Request};

const SAFE_ADDR: &str = "0xAAAA000000000000000000000000000000000000";
const OWNER_ADDR: &str = "0xCCCC000000000000000000000000000000000000";
#[allow(dead_code)]
const DELEGATE_ADDR: &str = "0x7777000000000000000000000000000000000000";
const UNKNOWN_ADDR: &str = "0x1234000000000000000000000000000000000000";

// ── Owner / Module discovery ────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_owner_returns_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/owners/{}/safes/", OWNER_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body["safes"].is_array(), "safes must be an array");

    let safes = body["safes"].as_array().unwrap();
    assert!(
        !safes.is_empty(),
        "owner should have at least 1 safe from seed"
    );

    // Each safe must be 0x-prefixed 42-char checksummed address
    for safe in safes {
        let s = safe.as_str().unwrap();
        assert!(s.starts_with("0x"), "safe address must start with 0x");
        assert_eq!(s.len(), 42, "safe address must be 42 chars");
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_owner_unknown_returns_empty_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/owners/{}/safes/", UNKNOWN_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let safes = body["safes"].as_array().unwrap();
    assert!(
        safes.is_empty(),
        "unknown owner should return empty safes list"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_owner_invalid_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, _body) = helpers::response_json(
        app,
        Request::get("/api/v1/owners/0xinvalid/safes/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_module_returns_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // No modules in seed, so the list should be empty
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/modules/{}/safes/", OWNER_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body["safes"].is_array());
}

// ── Delegates ────────────────────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_returns_paginated_response() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/delegates/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);

    assert!(body["count"].is_number());
    assert!(body["results"].is_array());

    let results = body["results"].as_array().unwrap();
    assert!(
        !results.is_empty(),
        "expected at least 1 delegate from seed"
    );

    let delegate = &results[0];
    assert!(delegate["delegate"].is_string(), "delegate field required");
    assert!(
        delegate["delegator"].is_string(),
        "delegator field required"
    );
    assert!(delegate["label"].is_string(), "label field required");
    assert!(
        delegate["expiryDate"].is_null() || delegate["expiryDate"].is_string(),
        "expiryDate must be null or string (camelCase)"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_with_safe_filter() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/delegates/?safe={}", SAFE_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        !results.is_empty(),
        "should find delegate for seeded safe"
    );
}

// ── About / Indexing ─────────────────────────────────────────────────────────

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_indexing_status_returns_correct_fields() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/indexing/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);

    // camelCase field names
    assert!(
        body["currentBlockNumber"].is_number() || body["currentBlockNumber"].is_null(),
        "currentBlockNumber field required"
    );
    assert!(body["synced"].is_boolean(), "synced must be boolean");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_singletons_returns_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/singletons/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body.is_array(), "singletons must be an array");

    let singletons = body.as_array().unwrap();
    assert!(
        !singletons.is_empty(),
        "expected at least 1 singleton from seed"
    );

    let singleton = &singletons[0];
    assert!(singleton["address"].is_string());
    assert!(singleton["version"].is_string());
    assert!(singleton["deployer"].is_string());
    assert!(
        singleton["deployedBlockNumber"].is_number(),
        "deployedBlockNumber (camelCase) required"
    );
    assert!(singleton["l2"].is_boolean());
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_about_returns_json() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body["name"].is_string());
    assert!(body["version"].is_string());
}
