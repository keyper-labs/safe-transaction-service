mod helpers;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serial_test::serial;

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
#[serial]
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
#[serial]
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
    .bind(Some(18i32))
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
    // Verify type field matches Python's TokenInfoResponseSerializer
    assert_eq!(results[0]["type"], "ERC20");
}

// ==========================================================================
// GET /api/v1/tokens/{address}/
// ==========================================================================

#[tokio::test]
#[serial]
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
#[serial]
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
#[serial]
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
#[serial]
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

// ==========================================================================
// Edge case: Token with all optional fields (logo_uri, trusted, spam)
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_token_with_all_optional_fields() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    let token_addr = vec![0xBBu8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, logo_uri, trusted, spam)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&token_addr)
    .bind("Full Token")
    .bind("FT")
    .bind(Some(6i32))
    .bind(Some("https://example.com/full.png"))
    .bind(true)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    let addr_hex = format!("0x{}", hex::encode(&token_addr));
    let (status, json) = response_json(
        app,
        get(&format!("/api/v1/tokens/{}/", addr_hex)),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["name"], "Full Token");
    assert_eq!(json["symbol"], "FT");
    assert_eq!(json["decimals"], 6);
    assert_eq!(json["logoUri"], "https://example.com/full.png");
    assert_eq!(json["trusted"], true);
    assert_eq!(json["type"], "ERC20");
}

// ==========================================================================
// Edge case: ERC721 token (decimals=NULL)
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_erc721_token_null_decimals() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    let token_addr = vec![0xCCu8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, logo_uri, trusted, spam)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&token_addr)
    .bind("CryptoKitties")
    .bind("CK")
    .bind(None::<i32>)
    .bind(None::<String>)
    .bind(false)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    let addr_hex = format!("0x{}", hex::encode(&token_addr));
    let (status, json) = response_json(
        app,
        get(&format!("/api/v1/tokens/{}/", addr_hex)),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["name"], "CryptoKitties");
    assert_eq!(json["symbol"], "CK");
    assert!(json["decimals"].is_null(), "ERC721 tokens should have null decimals");
    assert_eq!(json["type"], "ERC721");
    // logoUri is never null — the 3-tier fallback constructs a URL from the address
    // when both logo and logo_uri are missing (matching Django's get_full_logo_uri())
    assert!(json["logoUri"].is_string(), "logoUri should be a constructed fallback URL, not null");
}

// ==========================================================================
// Edge case: Token list response includes type field and pagination shape
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_token_list_pagination_shape_matches_python() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    // Insert two tokens: one ERC20, one ERC721
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&vec![0x01u8; 20])
    .bind("USDC")
    .bind("USDC")
    .bind(Some(6i32))
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&vec![0x02u8; 20])
    .bind("Bored Ape")
    .bind("BAYC")
    .bind(None::<i32>)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    let (status, json) = response_json(app, get("/api/v1/tokens/")).await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");

    // Verify pagination shape: count, next, previous, results
    assert_eq!(json["count"], 2);
    assert!(json.get("next").is_some(), "missing 'next' field");
    assert!(json.get("previous").is_some(), "missing 'previous' field");

    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);

    // Verify each token has a type field
    for result in results {
        let token_type = result["type"].as_str().expect("type should be a string");
        assert!(
            token_type == "ERC20" || token_type == "ERC721",
            "unexpected type: {token_type}"
        );
    }
}

// ==========================================================================
// Edge case: Invalid address format returns 422
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_token_invalid_address_returns_422() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) = response_json(
        app,
        get("/api/v1/tokens/not-a-valid-address/"),
    )
    .await;

    assert_eq!(status, 422, "body: {json}");
    assert_eq!(json["code"], 1);
    assert_eq!(json["message"], "Invalid ethereum address");
    let args = json["arguments"].as_array().expect("arguments should be an array");
    assert_eq!(args[0], "not-a-valid-address");
}

// ==========================================================================
// Edge case: Balance endpoint with seeded ERC20 transfers
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL + ETHEREUM_NODE_URL for on-chain balance queries"]
async fn test_balances_with_erc20_transfer() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;

    // Seed data has Safe 0xaaaa... with an ERC20 transfer from 0xcccc to 0xaaaa
    // for token 0x5555... with value=500000000000000000 (0.5 ETH in 18 decimals)
    // Also insert a token metadata row for the ERC20 token
    let token_addr = vec![0x55u8, 0x55, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                          0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
    )
    .bind(&token_addr)
    .bind("Test Coin")
    .bind("TC")
    .bind(Some(18i32))
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;

    let (status, json) = response_json(
        app,
        get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/balances/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    let arr = json.as_array().expect("response should be an array");

    // First entry: native ETH
    assert!(arr[0]["tokenAddress"].is_null());
    assert!(arr[0]["token"].is_null());
    assert_eq!(arr[0]["balance"], "0"); // ETH balance is hardcoded to 0 for now

    // Second entry: ERC20 token balance
    assert!(arr.len() >= 2, "should have at least ETH + one ERC20 balance, got: {arr:?}");
    let erc20_entry = &arr[1];
    assert!(!erc20_entry["tokenAddress"].is_null(), "tokenAddress should not be null for ERC20");
    assert_eq!(erc20_entry["balance"], "500000000000000000");
    // Token info should be populated
    let token_info = &erc20_entry["token"];
    assert!(!token_info.is_null(), "token info should be present");
    assert_eq!(token_info["name"], "Test Coin");
    assert_eq!(token_info["symbol"], "TC");
    assert_eq!(token_info["decimals"], 18);
}

// ==========================================================================
// Edge case: Balance endpoint with invalid address returns 422
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_balances_invalid_address_returns_422() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    let app = test_app(pool).await;

    let (status, json) = response_json(
        app,
        get("/api/v1/safes/invalid-addr/balances/"),
    )
    .await;

    assert_eq!(status, 422, "body: {json}");
    assert_eq!(json["code"], 1);
}

// ==========================================================================
// Edge case: Token response address is checksummed
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_token_address_is_checksummed() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    // Use a well-known address with mixed case checksum: 0xdAC17F958D2ee523a2206206994597C13D831ec7
    let token_addr = hex::decode("dAC17F958D2ee523a2206206994597C13D831ec7").unwrap();
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&token_addr)
    .bind("Tether USD")
    .bind("USDT")
    .bind(Some(6i32))
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    // Query with lowercase address — server should still return checksummed
    let (status, json) = response_json(
        app,
        get("/api/v1/tokens/0xdac17f958d2ee523a2206206994597c13d831ec7/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    // Verify address is EIP-55 checksummed
    assert_eq!(
        json["address"],
        "0xdAC17F958D2ee523a2206206994597C13D831ec7",
        "address should be EIP-55 checksummed"
    );
}

// ==========================================================================
// Edge case: Balance for Safe with no ERC20 transfers returns only ETH entry
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_balances_safe_with_no_transfers_returns_only_eth() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;

    // Safe 0x2222... has no ERC20 transfers in seed data
    let (status, json) = response_json(
        test_app(pool).await,
        get("/api/v1/safes/0x2222000000000000000000000000000000000000/balances/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    let arr = json.as_array().expect("response should be an array");
    assert_eq!(arr.len(), 1, "should contain only ETH balance entry");
    assert!(arr[0]["tokenAddress"].is_null());
    assert!(arr[0]["token"].is_null());
    assert_eq!(arr[0]["balance"], "0");
}

// ==========================================================================
// Edge case: Token list with pagination (limit/offset)
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_token_list_pagination_limit_offset() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    // Insert 3 tokens
    for i in 1u8..=3 {
        let addr = vec![i; 20];
        sqlx::query(
            "INSERT INTO tokens_token (address, name, symbol, decimals)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(&addr)
        .bind(format!("Token {i}"))
        .bind(format!("T{i}"))
        .bind(Some(18i32))
        .execute(&pool)
        .await
        .unwrap();
    }

    let app = test_app(pool).await;

    // Request with limit=2, offset=0
    let (status, json) = response_json(app, get("/api/v1/tokens/?limit=2&offset=0")).await;
    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["count"], 3);
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    // next should be populated, previous should be null
    assert!(json["next"].is_string(), "next should be a URL string");
    assert!(json["previous"].is_null(), "previous should be null for first page");
}

// ==========================================================================
// Edge case: Balance net computation (incoming - outgoing)
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL + ETHEREUM_NODE_URL for on-chain balance queries"]
async fn test_balance_net_computation() {
    let pool = test_pool().await;
    clean_db(&pool).await;
    seed_db(&pool).await;

    let safe_addr: Vec<u8> = vec![0xAA, 0xAA, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                   0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let token_addr: Vec<u8> = vec![0x55, 0x55, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let from_addr: Vec<u8> = vec![0xCC, 0xCC, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                   0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

    // Seed data already has one incoming transfer of 500000000000000000 to the Safe.
    // Add an outgoing transfer of 200000000000000000 from the Safe.
    // Need a second eth tx to avoid log_index conflict.
    // Use the existing 0xeeee... tx (block 1001) with a different log_index.
    let eth_tx_hash: Vec<u8> = vec![0xEE, 0xEE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00];
    sqlx::query(
        r#"INSERT INTO history_erc20transfer
           (ethereum_tx_id, timestamp, block_number, address, _from, "to", log_index, value)
           VALUES ($1, '2024-01-02T00:00:00Z', 1001, $2, $3, $4, 5, 200000000000000000)
           ON CONFLICT DO NOTHING"#,
    )
    .bind(&eth_tx_hash)
    .bind(&token_addr)
    .bind(&safe_addr) // Safe is the sender (outgoing)
    .bind(&from_addr)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    let (status, json) = response_json(
        app,
        get("/api/v1/safes/0xAaAA000000000000000000000000000000000000/balances/"),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    let arr = json.as_array().unwrap();

    // Find the ERC20 entry (tokenAddress is not null)
    let erc20_entry = arr.iter().find(|e| !e["tokenAddress"].is_null())
        .expect("should have an ERC20 balance entry");
    // Net balance = 500000000000000000 - 200000000000000000 = 300000000000000000
    assert_eq!(
        erc20_entry["balance"], "300000000000000000",
        "balance should be net of incoming minus outgoing"
    );
}

// ==========================================================================
// Ported from Python test_token_querysets: ERC20 with decimals=0
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_erc20_token_zero_decimals() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    let token_addr = vec![0xDDu8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted, spam)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&token_addr)
    .bind("Zero Decimal Token")
    .bind("ZDT")
    .bind(Some(0i32))
    .bind(false)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool).await;
    let addr_hex = format!("0x{}", hex::encode(&token_addr));
    let (status, json) = response_json(
        app,
        get(&format!("/api/v1/tokens/{}/", addr_hex)),
    )
    .await;

    assert_eq!(status, StatusCode::OK.as_u16(), "body: {json}");
    assert_eq!(json["name"], "Zero Decimal Token");
    assert_eq!(json["decimals"], 0, "decimals=0 should be returned as 0, not null");
    assert_eq!(json["type"], "ERC20", "decimals=0 should be classified as ERC20");
}

// ==========================================================================
// Ported from Python test_token_view: ERC20 + ERC721 in same response
// ==========================================================================

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_token_view_erc20_and_erc721() {
    let pool = test_pool().await;
    clean_db(&pool).await;

    // Insert ERC20 token with decimals=18
    let erc20_addr = vec![0x10u8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&erc20_addr)
    .bind("MyToken")
    .bind("MT")
    .bind(Some(18i32))
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    // Insert ERC721 token with decimals=NULL
    let erc721_addr = vec![0x20u8; 20];
    sqlx::query(
        "INSERT INTO tokens_token (address, name, symbol, decimals, trusted)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&erc721_addr)
    .bind("MyNFT")
    .bind("NFT")
    .bind(None::<i32>)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = test_app(pool.clone()).await;

    // Verify ERC20 detail
    let (status, json) = response_json(
        app,
        get(&format!("/api/v1/tokens/{}/", format!("0x{}", hex::encode(&erc20_addr)))),
    )
    .await;
    assert_eq!(status, StatusCode::OK.as_u16());
    assert_eq!(json["type"], "ERC20");
    assert_eq!(json["decimals"], 18);

    // Verify ERC721 detail
    let app2 = test_app(pool).await;
    let (status2, json2) = response_json(
        app2,
        get(&format!("/api/v1/tokens/{}/", format!("0x{}", hex::encode(&erc721_addr)))),
    )
    .await;
    assert_eq!(status2, StatusCode::OK.as_u16());
    assert_eq!(json2["type"], "ERC721");
    assert!(json2["decimals"].is_null());
}
