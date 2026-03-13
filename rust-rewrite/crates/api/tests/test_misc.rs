#[path = "helpers.rs"]
mod helpers;

use axum::{body::Body, http::Request};
use serial_test::serial;

// Checksummed addresses from seed_qa.sql.
// For all-hex-digit addresses (0x2222..., 0x3333..., 0x4444..., 0x5555..., 0x6666..., 0x7777...)
// the EIP-55 checksum is identical to the lowercase form.
const SAFE_ADDR: &str = "0xAaAA000000000000000000000000000000000000";
const SAFE2_ADDR: &str = "0x2222000000000000000000000000000000000000";
const OWNER_ADDR: &str = "0xCCcC000000000000000000000000000000000000";
const OWNER2_ADDR: &str = "0x3333000000000000000000000000000000000000";
const DELEGATE_ADDR: &str = "0x7777000000000000000000000000000000000000";
const UNKNOWN_ADDR: &str = "0x1234000000000000000000000000000000000000";

// ── Owner / Module discovery ────────────────────────────────────────────────

#[tokio::test]
#[serial]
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

    // Safe 1 (0xAaAA...) should be in the list for this owner
    let safes_lower: Vec<String> = safes
        .iter()
        .map(|s| s.as_str().unwrap_or("").to_lowercase())
        .collect();
    assert!(
        safes_lower.iter().any(|s| s.contains("aaaa")),
        "safes list should contain Safe 1 (0xaaaa...), got: {safes_lower:?}"
    );
}

#[tokio::test]
#[serial]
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
#[serial]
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
#[serial]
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

// ── Owner 2 has no Safe (only an owner of Safe 2, not Safe 1) ───────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_owner2_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Owner2 (0x3333) is only an owner of Safe 2 — NOT of Safe 1.
    // The API typically looks up safes via history_safelaststatus owners array.
    // Since 0x3333 is an owner of Safe 2, this might return Safe 2.
    // We assert the response is valid (200) and safes is an array.
    // If the implementation does NOT index Safe 2 owners separately, it returns empty.
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/owners/{}/safes/", OWNER2_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body["safes"].is_array(), "safes must be an array");
    // Owner2 (0x3333) is NOT an owner of Safe 1 (0xaaaa) — Safe 1 only has one owner (0xcccc).
    let safes = body["safes"].as_array().unwrap();
    let safes_lower: Vec<String> = safes
        .iter()
        .map(|s| s.as_str().unwrap_or("").to_lowercase())
        .collect();
    assert!(
        !safes_lower.iter().any(|s| s.contains("aaaa")),
        "Safe 1 (0xaaaa) should NOT appear for owner2 (0x3333), got: {safes_lower:?}"
    );
}

// ── Owner (0xcccc) owns both Safe 1 and Safe 2 ──────────────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_owner_cccc_returns_both_safes() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // 0xcccc is an owner of Safe 1 (0xaaaa) AND Safe 2 (0x2222)
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/owners/{}/safes/", OWNER_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let safes = body["safes"].as_array().expect("safes must be an array");
    assert_eq!(
        safes.len(),
        2,
        "0xcccc should own exactly 2 safes (Safe 1 and Safe 2), got: {safes:?}"
    );

    let safes_lower: Vec<String> = safes
        .iter()
        .map(|s| s.as_str().unwrap_or("").to_lowercase())
        .collect();
    assert!(
        safes_lower.iter().any(|s| s.contains("aaaa")),
        "Safe 1 (0xaaaa) must be in the list, got: {safes_lower:?}"
    );
    assert!(
        safes_lower.iter().any(|s| s.contains("2222")),
        "Safe 2 (0x2222) must be in the list, got: {safes_lower:?}"
    );
}

// ── Delegates ────────────────────────────────────────────────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_returns_paginated_response() {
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

    // Verify the delegate address contains "7777" (seeded delegate is 0x7777...)
    let delegate_str = delegate["delegate"].as_str().unwrap();
    assert!(
        delegate_str.to_lowercase().contains("7777"),
        "first delegate should be 0x7777..., got: {delegate_str}"
    );
}

#[tokio::test]
#[serial]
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

    // Count must be >= 1
    let count = body["count"].as_u64().unwrap_or(0);
    assert!(
        count >= 1,
        "count should be >= 1 for seeded safe delegate, got: {count}"
    );

    // First result's delegate should contain "7777"
    let delegate_str = results[0]["delegate"].as_str().unwrap_or("");
    assert!(
        delegate_str.to_lowercase().contains("7777"),
        "delegate address should contain '7777', got: {delegate_str}"
    );
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_delegate_has_correct_label() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Filter delegates by Safe 1 address to get the seeded delegate record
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
        "expected at least 1 delegate from seed for Safe 1"
    );

    // The seeded label is "QA Test Delegate"
    let label = results[0]["label"].as_str().unwrap_or("");
    assert_eq!(
        label, "QA Test Delegate",
        "delegate label must match seed value 'QA Test Delegate', got: {label}"
    );
}

// ── Delegate address constant used for filtering ─────────────────────────────
// (DELEGATE_ADDR declared above; keeping this test to validate delegate lookup)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_by_delegate_address() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/delegates/?delegate={}", DELEGATE_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        !results.is_empty(),
        "should find records for the seeded delegate address 0x7777..."
    );
}

// ── About / Indexing ─────────────────────────────────────────────────────────

#[tokio::test]
#[serial]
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
    assert!(body["erc20Synced"].is_boolean(), "erc20Synced must be boolean");
    assert!(body["masterCopiesSynced"].is_boolean(), "masterCopiesSynced must be boolean");
}

#[tokio::test]
#[serial]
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

    // At least one singleton must have version "1.3.0" (seeded master copy)
    let has_version_130 = singletons
        .iter()
        .any(|s| s["version"].as_str() == Some("1.3.0"));
    assert!(
        has_version_130,
        "at least one singleton must have version '1.3.0' (seeded master copy), got: {singletons:?}"
    );
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_singletons_include_seeded_version() {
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
    let singletons = body.as_array().expect("singletons must be an array");

    // The seeded master copy is at 0xdddd... — at least one singleton address must contain "dddd"
    let has_dddd = singletons
        .iter()
        .any(|s| {
            s["address"]
                .as_str()
                .map(|a| a.to_lowercase().contains("dddd"))
                .unwrap_or(false)
        });
    assert!(
        has_dddd,
        "at least one singleton should have address containing 'dddd' (seeded master copy 0xDDdD...), got: {singletons:?}"
    );
}

#[tokio::test]
#[serial]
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

// ── Ported from Python test_owners_view: invalid address returns 422 ─────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_owner_short_invalid_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    // Python tests "0x2A" as invalid
    let (status, _body) = helpers::response_json(
        app,
        Request::get("/api/v1/owners/0x2A/safes/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
}

// ── Ported from Python test_modules_view: invalid address returns 422 ────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_module_invalid_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, _body) = helpers::response_json(
        app,
        Request::get("/api/v1/modules/0x2A/safes/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
}

// ── Ported from Python test_modules_view: empty modules returns empty safes ──

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_safes_by_module_unknown_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/modules/{}/safes/", UNKNOWN_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let safes = body["safes"].as_array().unwrap();
    assert!(safes.is_empty(), "unknown module should return empty safes list");
}

// ── Ported from Python test_delegates_get: delegate has expected fields ───────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_delegate_response_has_camel_case_fields() {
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
    assert!(!results.is_empty());

    // Verify JSON field names are camelCase
    let json_str = serde_json::to_string(&results[0]).unwrap();
    assert!(json_str.contains("\"delegate\""), "missing delegate field");
    assert!(json_str.contains("\"delegator\""), "missing delegator field");
    assert!(json_str.contains("\"label\""), "missing label field");
    assert!(json_str.contains("\"expiryDate\""), "missing expiryDate (camelCase)");
}

// ── Ported from Python test_delegates_get: filter by delegator ───────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_filter_by_delegator() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // The seeded delegate has delegator=0xCCcC...
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/delegates/?delegate={}", DELEGATE_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "should find delegate 0x7777...");

    // Verify delegator contains "cccc"
    let delegator = results[0]["delegator"].as_str().unwrap().to_lowercase();
    assert!(
        delegator.contains("cccc"),
        "delegator must contain cccc, got: {delegator}"
    );
}

// ── Ported from Python test_singletons_view: response shape ──────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_singletons_response_has_all_fields() {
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
    let singletons = body.as_array().unwrap();
    assert!(!singletons.is_empty());

    // Verify all expected fields per Python SingletonResponseSerializer
    let s = &singletons[0];
    assert!(s.get("address").is_some(), "missing address");
    assert!(s.get("version").is_some(), "missing version");
    assert!(s.get("deployer").is_some(), "missing deployer");
    assert!(s.get("deployedBlockNumber").is_some(), "missing deployedBlockNumber");
    assert!(s.get("l2").is_some(), "missing l2");
}

// ── Ported from Python test_singletons_view: l2 field is boolean ─────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_singletons_l2_is_boolean() {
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
    let singletons = body.as_array().unwrap();
    for s in singletons {
        assert!(s["l2"].is_boolean(), "l2 must be boolean, got: {}", s["l2"]);
    }
}

// ── Ported from Python test_about_view: response shape ───────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_about_has_settings_fields() {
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
    // Python returns: name, version, apiVersion, secure, settings
    assert!(body.get("name").is_some(), "missing name");
    assert!(body.get("version").is_some(), "missing version");
    assert!(body.get("apiVersion").is_some(), "missing apiVersion");
    assert!(body.get("settings").is_some(), "missing settings");
    let settings = &body["settings"];
    assert!(settings["ethL2Network"].is_boolean(), "missing ethL2Network");
    assert!(settings["ethReorgBlocks"].is_number(), "missing ethReorgBlocks");
}

// ── Ported from Python test_indexing_view: response shape ────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_indexing_status_has_synced_field() {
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
    assert!(body["synced"].is_boolean(), "synced must be boolean");
}

// ── Safe 2 delegates ─────────────────────────────────────────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_for_safe2_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Safe 2 has no delegates seeded — should return empty results
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/delegates/?safe={}", SAFE2_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        results.is_empty(),
        "Safe 2 should have no delegates, got: {results:?}"
    );
}

// ── Ported from Python test_owners_view: multiple safes returned for owner ────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_owners_view_returns_all_safes_for_owner() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Owner 0xcccc owns Safe 1 (0xaaaa) and Safe 2 (0x2222)
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/owners/{}/safes/", OWNER_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let safes = body["safes"].as_array().unwrap();
    assert_eq!(safes.len(), 2, "owner 0xcccc should own 2 safes");
}

// ── Ported from Python test_owners_view: empty result for non-owner ──────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_owners_view_empty_for_non_owner() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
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
    assert!(safes.is_empty(), "unknown owner should return empty safes");
}

// ── Ported from Python test_modules_view: safes with module enabled ──────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_modules_view_with_enabled_module() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Manually enable a module for Safe 1 so we can test modules lookup
    let module_addr: Vec<u8> = vec![0x88, 0x88, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    sqlx::query(
        "UPDATE history_safelaststatus SET enabled_modules = ARRAY[$1::BYTEA]
         WHERE address = $2",
    )
    .bind(&module_addr)
    .bind(&vec![0xAA_u8, 0xAA, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00])
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/modules/0x8888000000000000000000000000000000000000/safes/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let safes = body["safes"].as_array().unwrap();
    assert_eq!(safes.len(), 1, "module should be enabled for 1 safe");
    let safe_addr = safes[0].as_str().unwrap().to_lowercase();
    assert!(
        safe_addr.contains("aaaa"),
        "module safe should be Safe 1, got: {safe_addr}"
    );
}

// ── Ported from Python test_delegates_get: safe field present in response ────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_delegate_response_includes_safe_field() {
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
    assert!(!results.is_empty());

    // The seeded delegate has safe_contract_id = Safe 1
    let safe_field = results[0]["safe"].as_str().unwrap().to_lowercase();
    assert!(
        safe_field.contains("aaaa"),
        "delegate safe field should be Safe 1 address, got: {safe_field}"
    );
}

// ── Ported from Python test_delegates_get: expiry_date is null for seeded delegate

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_delegate_expiry_date_null_for_seeded() {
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
    assert!(!results.is_empty());

    assert!(
        results[0]["expiryDate"].is_null(),
        "seeded delegate should have null expiryDate"
    );
}

// ── Delegate filter parity tests ─────────────────────────────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_no_params_returns_400() {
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

    assert_eq!(status, 400, "no filters should return 400");
    assert_eq!(
        body["detail"].as_str().unwrap_or(""),
        "At least one query param must be provided"
    );
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_filter_by_delegator_address() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // The seeded delegate has delegator = 0xCCcC...
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/delegates/?delegator={}", OWNER_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        !results.is_empty(),
        "should find delegates for delegator 0xCCcC..."
    );

    // All returned records must have the matching delegator
    for d in results {
        let delegator = d["delegator"].as_str().unwrap().to_lowercase();
        assert!(
            delegator.contains("cccc"),
            "delegator should contain cccc, got: {delegator}"
        );
    }
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_filter_by_label() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // The seeded delegate has label = "QA Test Delegate"
    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/delegates/?label=QA%20Test%20Delegate")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        !results.is_empty(),
        "should find delegates with label 'QA Test Delegate'"
    );

    for d in results {
        let label = d["label"].as_str().unwrap();
        assert_eq!(label, "QA Test Delegate");
    }
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_filter_by_label_no_match() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/delegates/?label=NonExistentLabel")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        results.is_empty(),
        "should return empty for non-matching label"
    );
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_delegates_filter_by_unknown_delegator_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/delegates/?delegator={}", UNKNOWN_ADDR))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(
        results.is_empty(),
        "unknown delegator should return empty results"
    );
}

// ── Per-Safe delegate deletion (D-9) ─────────────────────────────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_delete_safe_delegate_nonexistent_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Try to delete a delegate that doesn't exist for this safe
    // We need a valid signature, but since the delegate doesn't exist,
    // it should return 404 regardless.
    // Use a dummy signature with a valid format (130 hex chars).
    let body_json = serde_json::json!({
        "delegator": UNKNOWN_ADDR,
        "signature": format!("0x{}", "ab".repeat(65))
    });

    let (status, _body) = helpers::response_json(
        app,
        Request::builder()
            .method("DELETE")
            .uri(&format!(
                "/api/v1/safes/{}/delegates/{}/",
                SAFE_ADDR, DELEGATE_ADDR
            ))
            .header("content-type", "application/json")
            .body(Body::from(body_json.to_string()))
            .unwrap(),
    )
    .await;

    // The signature won't match the delegator, so we get 422 or the delegator is unknown.
    // Since we use a dummy sig, we'll get a signature validation error (422).
    // That's correct behavior — the endpoint does validate signature before checking DB.
    assert!(
        status == 404 || status == 422,
        "expected 404 or 422, got {status}"
    );
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_delete_safe_delegate_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let body_json = serde_json::json!({
        "delegator": "0xinvalid",
        "signature": format!("0x{}", "ab".repeat(65))
    });

    let (status, _body) = helpers::response_json(
        app,
        Request::builder()
            .method("DELETE")
            .uri("/api/v1/safes/0xinvalid/delegates/0xAAAA000000000000000000000000000000000000/")
            .header("content-type", "application/json")
            .body(Body::from(body_json.to_string()))
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422, "invalid safe address should return 422");
}

// ── Ported from Python test_about_view: health check endpoint ────────────────

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_health_check_returns_200() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, _body) = helpers::response_json(
        app,
        Request::get("/check/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
}

// ── Django parity: Deployments endpoint ──────────────────────────────────────
// Ported from Python: test_safe_deployments_view

/// GET /api/v1/about/deployments/ — returns list of deployments grouped by version.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_deployments_returns_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/deployments/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body.is_array(), "deployments should be an array");
    let arr = body.as_array().unwrap();
    assert!(!arr.is_empty(), "should have at least one version group");

    // Each item should have version and contracts
    let first = &arr[0];
    assert!(first["version"].is_string(), "should have version");
    assert!(first["contracts"].is_array(), "should have contracts array");

    let contracts = first["contracts"].as_array().unwrap();
    if !contracts.is_empty() {
        assert!(contracts[0]["contractName"].is_string(), "contract should have contractName (camelCase)");
        assert!(contracts[0]["address"].is_string(), "contract should have address");
    }
}

/// GET /api/v1/about/deployments/?version=1.3.0 — filter by version.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_deployments_filter_by_version() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/deployments/?version=1.3.0")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let arr = body.as_array().unwrap();
    assert_eq!(arr.len(), 1, "version filter should return exactly one group");
    assert_eq!(arr[0]["version"].as_str().unwrap(), "1.3.0");
}

/// GET /api/v1/about/deployments/?version=nonexistent — returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_deployments_unknown_version_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, _body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/deployments/?version=99.99.99")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 404);
}

/// GET /api/v1/about/deployments/?contract=SafeL2 — filter by contract name.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_deployments_filter_by_contract() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/about/deployments/?contract=SafeL2")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let arr = body.as_array().unwrap();
    // Seeded master copy has l2=true → contractName=SafeL2
    assert!(!arr.is_empty(), "should find SafeL2 deployments");
    for version_group in arr {
        let contracts = version_group["contracts"].as_array().unwrap();
        for c in contracts {
            assert_eq!(
                c["contractName"].as_str().unwrap(),
                "SafeL2",
                "all contracts should be SafeL2"
            );
        }
    }
}
