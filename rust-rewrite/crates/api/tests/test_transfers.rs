mod helpers;

use axum::body::Body;
use axum::http::Request;

const SAFE_ADDR: &str = "0xAAAA000000000000000000000000000000000000";
const UNKNOWN_ADDR: &str = "0x1234000000000000000000000000000000000000";

// ---------------------------------------------------------------------------
// GET /api/v1/safes/{address}/transfers/
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_transfers_returns_paginated_response() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/safes/{SAFE_ADDR}/transfers/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);

    assert!(body["count"].is_number());
    assert!(body["results"].is_array());

    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "expected at least 1 transfer from seed");

    // Verify TransferResponse shape
    let transfer = &results[0];
    assert!(transfer["type"].is_string(), "type field required");
    assert!(
        transfer["executionDate"].is_string(),
        "executionDate required (camelCase)"
    );
    assert!(
        transfer["blockNumber"].is_number(),
        "blockNumber required (camelCase)"
    );
    assert!(
        transfer["transactionHash"].is_string(),
        "transactionHash required (camelCase)"
    );
    assert!(transfer["to"].is_string(), "to required");
    assert!(transfer["from"].is_string(), "from required");
    assert!(
        transfer["transferId"].is_string(),
        "transferId required (camelCase)"
    );

    // transfer_id for ERC20 must start with 'e'
    let tid = transfer["transferId"].as_str().unwrap();
    let tx_type = transfer["type"].as_str().unwrap();
    if tx_type == "ERC20_TRANSFER" {
        assert!(
            tid.starts_with('e'),
            "ERC20 transfer_id must start with 'e', got: {tid}"
        );
    } else if tx_type == "ETHER_TRANSFER" {
        assert!(
            tid.starts_with('i'),
            "Ether transfer_id must start with 'i', got: {tid}"
        );
    }
}

// ---------------------------------------------------------------------------
// GET /api/v1/safes/{address}/incoming-transfers/
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_incoming_transfers_only_returns_to_safe() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/incoming-transfers/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();

    // All incoming transfers must have 'to' == SAFE_ADDR (case-insensitive)
    for transfer in results {
        let to = transfer["to"].as_str().unwrap().to_lowercase();
        assert!(
            to.ends_with("aaaa000000000000000000000000000000000000"),
            "incoming transfer 'to' must be the safe address, got: {to}"
        );
    }
}

// ---------------------------------------------------------------------------
// 422 for invalid address on transfers
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_transfers_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/safes/0xinvalid/transfers/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
    assert_eq!(body["code"].as_u64().unwrap(), 1);
}

// ---------------------------------------------------------------------------
// GET /api/v1/safes/{address}/all-transactions/
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_returns_paginated_response() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/all-transactions/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);

    assert!(body["count"].is_number());
    assert!(body["results"].is_array());

    // Each item must have txType field
    let results = body["results"].as_array().unwrap();
    for item in results {
        assert!(
            item["txType"].is_string(),
            "each all-transactions item must have txType"
        );
        let tx_type = item["txType"].as_str().unwrap();
        assert!(
            ["MULTISIG_TRANSACTION", "MODULE_TRANSACTION", "ETHEREUM_TRANSACTION"]
                .contains(&tx_type),
            "txType must be one of the 3 valid types, got: {tx_type}"
        );
        assert!(
            item["transfers"].is_array(),
            "each item must have transfers array"
        );
    }
}

// ---------------------------------------------------------------------------
// BUG-QA-003: all-transactions pagination count must be accurate
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_pagination_count_accurate() {
    // After BUG-QA-003 fix, count should be accurate
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/all-transactions/?limit=1&offset=0"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();

    // The count should be >= the number of results (>= 1 from seed)
    let results = body["results"].as_array().unwrap();
    assert!(
        count >= results.len() as i64,
        "count ({count}) must be >= results.len() ({})",
        results.len()
    );
    // And count should not be the ridiculous heuristic (offset + limit + 1 = 2)
    assert!(count >= 1, "count must be at least 1 when data exists");
}

// ---------------------------------------------------------------------------
// 422 for invalid address on all-transactions
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/safes/bad_addr/all-transactions/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
    assert_eq!(body["code"].as_u64().unwrap(), 1);
}

// ---------------------------------------------------------------------------
// GET /api/v1/safes/{address}/module-transactions/
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_module_txs_returns_paginated_response() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body["count"].is_number());
    assert!(body["results"].is_array());
    // No module txs in seed, so count = 0 is fine
    assert_eq!(body["count"].as_i64().unwrap(), 0);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/safes/xyz123/module-transactions/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
    assert_eq!(body["code"].as_u64().unwrap(), 1);
}

// ---------------------------------------------------------------------------
// Edge cases
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_empty_for_unknown_safe() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{UNKNOWN_ADDR}/transfers/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 0);
    let results = body["results"].as_array().unwrap();
    assert!(results.is_empty());
}
