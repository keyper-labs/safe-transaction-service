mod helpers;

use axum::body::Body;
use axum::http::{Request, StatusCode};

use helpers::{clean_db, response_json, seed_db, test_app, test_pool};

/// Helper: build a GET request for the given URI.
fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

// ==========================================================================
// GET /api/v1/tokens/
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_tokens_empty_returns_paginated() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) = response_json(app, get("/api/v1/tokens/")).await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["count"], 0);
    let results = json["results"].as_array().expect("results should be an array");
    assert!(results.is_empty());
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_tokens_with_data() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    // Insert a token directly
    let token_addr = vec![0xAAu8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&token_addr)
    .bind("Test Token")
    .bind("TT")
    .bind(18i32)
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    let (status, json) = response_json(app, get("/api/v1/tokens/")).await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["count"], 1);
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["name"], "Test Token");
    assert_eq!(results[0]["symbol"], "TT");
    assert_eq!(results[0]["decimals"], 18);
    assert_eq!(results[0]["trusted"], true);
}

// ==========================================================================
// GET /api/v1/tokens/{address}/
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_get_token_unknown_returns_404() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    let app = test_app(pool).await;

    let (status, _json) = response_json(
        app,
        get("/api/v1/tokens/0x0000000000000000000000000000000000000001/"),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND.as_u16());
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_get_token_found() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    let token_addr = vec![0x01u8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, logo_uri)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&token_addr)
    .bind("Wrapped Ether")
    .bind("WETH")
    .bind(18i32)
    .bind("https://example.com/weth.png")
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;

    // Construct checksummed address for 0x0101...01
    let addr_hex = format!("0x{}", hex::encode(&token_addr));
    // Use lowercase — parse_address handles it
    let (status, json) = response_json(
        app,
        get(&format!("/api/v1/tokens/{}/", addr_hex)),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["name"], "Wrapped Ether");
    assert_eq!(json["symbol"], "WETH");
}

// ==========================================================================
// GET /api/v1/safes/{address}/balances/
// ==========================================================================

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_balances_unknown_safe_returns_404() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    let app = test_app(pool).await;

    let (status, _json) = response_json(
        app,
        get("/api/v1/safes/0x0000000000000000000000000000000000000099/balances/"),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND.as_u16());
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_balances_empty_safe_returns_eth_only() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;
    let app = test_app(pool).await;

    // Safe 1 from seed data: 0xAaAA000000000000000000000000000000000000
    let (status, json) = response_json(
        app,
        get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/balances/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    let arr = json.as_array().expect("response should be an array");
    // At minimum, ETH balance entry should be present
    assert!(!arr.is_empty(), "should contain at least the ETH balance entry");
    // First entry should be native ETH (tokenAddress=null)
    assert!(arr[0]["tokenAddress"].is_null());
    assert!(arr[0]["token"].is_null());
}
