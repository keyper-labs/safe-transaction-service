#[path = "helpers.rs"]
mod helpers;

use serial_test::serial;

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: v2 API endpoints
// Ported from Python: history/tests/test_views_v2.py
// ═══════════════════════════════════════════════════════════════════════════

// ---------------------------------------------------------------------------
// V2 Owners / Modules — paginated SafeLastStatus responses
// ---------------------------------------------------------------------------

/// GET /api/v2/owners/{address}/safes/ — returns paginated SafeLastStatus objects.
/// Django: test_owners_view_v2
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_owners_returns_paginated_safe_info() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // 0xcccc owns both Safe 1 (0xaaaa) and Safe 2 (0x2222)
    let req = axum::http::Request::get(
        "/api/v2/owners/0xCCCC000000000000000000000000000000000000/safes/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["count"].as_i64().unwrap() >= 2, "owner 0xcccc owns at least 2 safes");
    assert!(body["results"].is_array());

    // V2 responses include full SafeLastStatus fields
    let first = &body["results"][0];
    assert!(first["address"].is_string(), "should have address");
    assert!(first["owners"].is_array(), "should have owners array");
    assert!(first["threshold"].is_number(), "should have threshold");
    assert!(first["nonce"].is_number(), "should have nonce");
    assert!(first["masterCopy"].is_string(), "should have masterCopy (camelCase)");
    assert!(first["fallbackHandler"].is_string(), "should have fallbackHandler");
}

/// GET /api/v2/owners/{address}/safes/ — unknown owner returns empty paginated response.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_owners_unknown_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/owners/0x0000000000000000000000000000000000000099/safes/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0);
    assert!(body["results"].as_array().unwrap().is_empty());
}

/// GET /api/v2/owners/{address}/safes/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_owners_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/owners/not-an-address/safes/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v2/owners/{address}/safes/ — pagination limit/offset works.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_owners_pagination() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/owners/0xCCCC000000000000000000000000000000000000/safes/?limit=1&offset=0",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["results"].as_array().unwrap().len(), 1, "limit=1 should return 1 result");
    assert!(body["count"].as_i64().unwrap() >= 2, "total count should be >= 2");
    assert!(body["next"].is_string(), "should have next page link");
}

/// GET /api/v2/modules/{address}/safes/ — paginated module safes.
/// Django: test_modules_view_v2
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_modules_returns_paginated_safe_info() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // No modules in seed data → empty
    let req = axum::http::Request::get(
        "/api/v2/modules/0x0000000000000000000000000000000000000099/safes/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0);
    assert!(body["results"].is_array());
}

/// GET /api/v2/modules/{address}/safes/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_modules_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/modules/bad/safes/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

// ---------------------------------------------------------------------------
// V2 Balances — paginated
// ---------------------------------------------------------------------------

/// GET /api/v2/safes/{address}/balances/ — returns paginated balances.
/// Django: test_safe_balances_view (v2), test_safe_pagination_balances_view
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_balances_returns_paginated() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/balances/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["count"].is_number(), "v2 balances should be paginated with count");
    assert!(body["results"].is_array(), "should have results array");

    // ETH balance is always first
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "should have at least ETH balance");
    assert!(results[0]["tokenAddress"].is_null(), "first entry should be native ETH (null tokenAddress)");
}

/// GET /api/v2/safes/{address}/balances/ — unknown safe returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_balances_unknown_safe_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0x0000000000000000000000000000000000000099/balances/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404);
}

/// GET /api/v2/safes/{address}/balances/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_balances_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/safes/bad-addr/balances/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v2/safes/{address}/balances/?limit=1 — pagination works.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_balances_pagination() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/balances/?limit=1&offset=0",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "limit=1 should return 1 result");
}

// ---------------------------------------------------------------------------
// V2 Multisig Transactions — nonce/baseGas/safeTxGas as strings + countUniqueNonce
// ---------------------------------------------------------------------------

/// GET /api/v2/safes/{address}/multisig-transactions/ — returns countUniqueNonce.
/// Django: test_get_multisig_transactions (v2)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_multisig_txs_has_count_unique_nonce() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/multisig-transactions/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["countUniqueNonce"].is_number(), "v2 should include countUniqueNonce");
    assert!(body["count"].is_number());
    assert!(body["results"].is_array());
}

/// GET /api/v2/safes/{address}/multisig-transactions/ — nonce, baseGas, safeTxGas are strings.
/// Django: test_get_multisig_transactions (v2 serializer)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_multisig_tx_fields_are_strings() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/multisig-transactions/?trusted=false",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);

    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "should have seeded multisig txs");

    let tx = &results[0];
    assert!(tx["nonce"].is_string(), "v2 nonce should be string, got: {:?}", tx["nonce"]);
    assert!(tx["baseGas"].is_string(), "v2 baseGas should be string, got: {:?}", tx["baseGas"]);
    assert!(tx["safeTxGas"].is_string(), "v2 safeTxGas should be string, got: {:?}", tx["safeTxGas"]);
}

/// GET /api/v2/safes/{address}/multisig-transactions/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_multisig_txs_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/safes/bad/multisig-transactions/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v2/safes/{address}/multisig-transactions/?ordering=invalid — silently ignores
/// unknown ordering fields and falls back to default ordering (Django DRF parity).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_multisig_txs_invalid_ordering_returns_200() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/multisig-transactions/?ordering=invalid",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    // Django DRF OrderingFilter silently ignores unknown fields and uses default ordering
    assert_eq!(status, 200);
}

// ---------------------------------------------------------------------------
// V2 Multisig Transaction Detail — single tx
// ---------------------------------------------------------------------------

/// GET /api/v2/multisig-transactions/{hash}/ — returns v2 format.
/// Django: test_get_multisig_transaction (v2)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_get_multisig_tx_returns_string_fields() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let hash = "0xffff000000000000000000000000000000000000000000000000000000000000";
    let req = axum::http::Request::get(&format!("/api/v2/multisig-transactions/{hash}/"))
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["nonce"].is_string(), "v2 nonce should be string");
    assert!(body["baseGas"].is_string(), "v2 baseGas should be string");
    assert!(body["safeTxGas"].is_string(), "v2 safeTxGas should be string");
    assert!(body["isExecuted"].as_bool().unwrap(), "seeded tx should be executed");
}

/// GET /api/v2/multisig-transactions/{hash}/ — unknown returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_get_multisig_tx_unknown_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let hash = "0x0000000000000000000000000000000000000000000000000000000000000099";
    let req = axum::http::Request::get(&format!("/api/v2/multisig-transactions/{hash}/"))
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404);
}

/// GET /api/v2/multisig-transactions/{hash}/ — invalid hash returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_get_multisig_tx_invalid_hash_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/multisig-transactions/not-a-hash/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

// ---------------------------------------------------------------------------
// V2 All Transactions — includes txType field
// ---------------------------------------------------------------------------

/// GET /api/v2/safes/{address}/all-transactions/ — responses include txType.
/// Django: test_all_transactions_view (v2)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_all_transactions_has_tx_type() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/all-transactions/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["count"].as_i64().unwrap() > 0, "should have seeded transactions");

    let results = body["results"].as_array().unwrap();
    for item in results {
        assert!(
            item["txType"].is_string(),
            "every v2 all-transactions item should have txType: {:?}",
            item
        );
        let tx_type = item["txType"].as_str().unwrap();
        assert!(
            tx_type == "MULTISIG_TRANSACTION"
                || tx_type == "MODULE_TRANSACTION"
                || tx_type == "ETHEREUM_TRANSACTION",
            "txType should be one of the 3 known types, got: {}",
            tx_type
        );
    }
}

/// GET /api/v2/safes/{address}/all-transactions/ — invalid ordering returns error.
/// Django: test_all_transactions_ordering (v2)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_all_transactions_invalid_ordering_returns_error() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/all-transactions/?ordering=invalid",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v2/safes/{address}/all-transactions/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_all_transactions_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/safes/bad/all-transactions/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v2/safes/{address}/all-transactions/?ordering=-timestamp — default ordering.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_all_transactions_ordering_timestamp() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/all-transactions/?ordering=-timestamp",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["results"].is_array());
}

/// GET /api/v2/safes/{address}/all-transactions/ — contains MULTISIG_TRANSACTION with v2 string fields.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_all_transactions_multisig_has_string_nonce() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/safes/0xAAAA000000000000000000000000000000000000/all-transactions/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);

    let results = body["results"].as_array().unwrap();
    let multisig_items: Vec<_> = results
        .iter()
        .filter(|r| r["txType"].as_str() == Some("MULTISIG_TRANSACTION"))
        .collect();

    assert!(!multisig_items.is_empty(), "should have at least one MULTISIG_TRANSACTION");
    for item in &multisig_items {
        assert!(item["nonce"].is_string(), "v2 MULTISIG nonce should be string: {:?}", item["nonce"]);
    }
}

// ---------------------------------------------------------------------------
// V2 Delegates
// ---------------------------------------------------------------------------

/// GET /api/v2/delegates/?safe=... — returns paginated delegates.
/// Django: test_delegates_get (v2)
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_delegates_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v2/delegates/?safe=0xAAAA000000000000000000000000000000000000",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["count"].as_i64().unwrap() >= 1, "should have seeded delegate");

    let delegate = &body["results"][0];
    assert!(delegate["delegate"].is_string());
    assert!(delegate["delegator"].is_string());
    assert!(delegate["label"].is_string());
    // v2 has expiryDate field
    assert!(delegate.get("expiryDate").is_some(), "v2 delegate should have expiryDate field");
}

/// GET /api/v2/delegates/ — no params returns 400.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_delegates_no_params_returns_400() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/delegates/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 400);
    assert!(body["detail"].is_string());
}

// ---------------------------------------------------------------------------
// V2 About — aliased to v1 handlers
// ---------------------------------------------------------------------------

/// GET /api/v2/about/ — returns same format as v1.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_about_returns_json() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/about/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["name"].as_str().unwrap(), "Safe Transaction Indexer (Rust)");
    assert!(body["settings"]["ethL2Network"].is_boolean());
}

/// GET /api/v2/about/indexing/ — returns indexing status.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_about_indexing_returns_status() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/about/indexing/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body.get("synced").is_some(), "should have synced field");
}

/// GET /api/v2/about/singletons/ — returns singleton list.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_about_singletons_returns_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/about/singletons/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body.is_array(), "singletons response should be an array");
}

/// GET /api/v2/about/deployments/ — returns deployment list.
/// Django: test_safe_deployments_view
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_about_deployments_returns_list() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v2/about/deployments/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body.is_array(), "deployments response should be an array");
    let arr = body.as_array().unwrap();
    assert!(!arr.is_empty(), "should have at least one version");
    assert!(arr[0]["version"].is_string());
    assert!(arr[0]["contracts"].is_array());
}

// ---------------------------------------------------------------------------
// V2 Delete Multisig Transaction
// ---------------------------------------------------------------------------

/// DELETE /api/v2/multisig-transactions/{hash}/ — executed tx returns 400.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_delete_executed_tx_returns_400() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let hash = "0xffff000000000000000000000000000000000000000000000000000000000000";
    let body = serde_json::json!({
        "signature": format!("0x{}", "ab".repeat(65))
    });

    let req = axum::http::Request::delete(&format!("/api/v2/multisig-transactions/{hash}/"))
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 400, "cannot delete executed transaction");
}

/// DELETE /api/v2/multisig-transactions/{hash}/ — unknown hash returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_delete_unknown_tx_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let hash = "0x0000000000000000000000000000000000000000000000000000000000000099";
    let body = serde_json::json!({
        "signature": format!("0x{}", "ab".repeat(65))
    });

    let req = axum::http::Request::delete(&format!("/api/v2/multisig-transactions/{hash}/"))
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404);
}

/// DELETE /api/v2/multisig-transactions/{hash}/ — no body returns 400 or 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_v2_delete_no_body_returns_error() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Pending tx (0x1111...)
    let hash = "0x1111000000000000000000000000000000000000000000000000000000000000";
    let req = axum::http::Request::delete(&format!("/api/v2/multisig-transactions/{hash}/"))
        .header("content-type", "application/json")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    // Empty body fails JSON parsing → 400; handler checks for None → 422
    assert!(status == 400 || status == 422, "expected 400 or 422, got {status}");
}
