#[path = "helpers.rs"]
mod helpers;

use serial_test::serial;

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: Export endpoint
// Ported from Python: history/tests/test_views.py::test_safe_export_view,
//   test_export_view_erc20_transfers, test_export_view_erc721_transfers,
//   test_export_view_ether_transfers, test_export_view_should_not_include_no_transfer_transactions,
//   test_export_view_priority_deduplication, test_export_view_standalone_transfer_priority
// ═══════════════════════════════════════════════════════════════════════════

/// GET /api/v1/safes/{address}/export/ — returns paginated export data.
/// Django: test_safe_export_view
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_returns_paginated_response() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/safes/0xAAAA000000000000000000000000000000000000/export/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["count"].is_number(), "should have count");
    assert!(body["results"].is_array(), "should have results array");
}

/// GET /api/v1/safes/{address}/export/ — response has expected fields.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_response_has_expected_fields() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/safes/0xAAAA000000000000000000000000000000000000/export/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);

    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "should have at least one export entry (seeded ERC20 transfer)");

    let entry = &results[0];
    // Verify the export entry has key fields
    assert!(entry.get("from").is_some() || entry.get("fromAddr").is_some() || entry.get("from_addr").is_some(),
        "should have from field: {:?}", entry);
    assert!(entry.get("to").is_some() || entry.get("toAddr").is_some() || entry.get("to_addr").is_some(),
        "should have to field: {:?}", entry);
    assert!(entry.get("amount").is_some(), "should have amount field: {:?}", entry);
    assert!(entry.get("assetType").is_some() || entry.get("asset_type").is_some(),
        "should have assetType field: {:?}", entry);
    assert!(entry.get("transactionHash").is_some() || entry.get("transaction_hash").is_some(),
        "should have transactionHash field: {:?}", entry);
}

/// GET /api/v1/safes/{address}/export/ — includes ERC20 transfers.
/// Django: test_export_view_erc20_transfers
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_includes_erc20_transfers() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/safes/0xAAAA000000000000000000000000000000000000/export/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);

    let results = body["results"].as_array().unwrap();
    let erc20_entries: Vec<_> = results
        .iter()
        .filter(|r| {
            let at = r.get("assetType").or_else(|| r.get("asset_type"));
            at.and_then(|v| v.as_str()) == Some("erc20")
        })
        .collect();

    assert!(
        !erc20_entries.is_empty(),
        "should have at least one ERC20 transfer in export (seeded 0x5555 token)"
    );
}

/// GET /api/v1/safes/{address}/export/ — unknown safe returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_unknown_safe_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/safes/0x0000000000000000000000000000000000000099/export/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404);
}

/// GET /api/v1/safes/{address}/export/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/safes/not-valid/export/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v1/safes/{address}/export/?limit=1 — pagination works.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_pagination() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/safes/0xAAAA000000000000000000000000000000000000/export/?limit=1&offset=0",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(results.len() <= 1, "limit=1 should return at most 1 result");
}

/// GET /api/v1/safes/{address}/export/?execution_date__gte=... — date filter works.
/// Django: test_safe_export_view (date range filtering)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_date_filter() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Filter to only include transfers after 2024-01-02
    let req = axum::http::Request::get(
        "/api/v1/safes/0xAAAA000000000000000000000000000000000000/export/?execution_date__gte=2024-01-02T00:00:00Z",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    // The seeded ERC20 transfer is on 2024-01-01, so it should be excluded
    let results = body["results"].as_array().unwrap();
    for entry in results {
        let executed_at = entry.get("executedAt").or_else(|| entry.get("executed_at"));
        if let Some(dt) = executed_at.and_then(|v| v.as_str()) {
            assert!(
                dt >= "2024-01-02",
                "filtered entries should be >= 2024-01-02, got: {}",
                dt
            );
        }
    }
}

/// GET /api/v1/safes/{address}/export/ — empty safe returns empty results.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_export_empty_safe_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Safe 2 (0x2222) has no transfers
    let req = axum::http::Request::get(
        "/api/v1/safes/0x2222000000000000000000000000000000000000/export/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0, "safe with no transfers should have count=0");
    assert!(body["results"].as_array().unwrap().is_empty());
}
