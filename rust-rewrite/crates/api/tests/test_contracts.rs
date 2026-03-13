#[path = "helpers.rs"]
mod helpers;

use serial_test::serial;

/// Clean contract-specific tables (not covered by the generic clean_db).
async fn clean_contracts(pool: &sqlx::PgPool) {
    let _ = sqlx::query("TRUNCATE contracts_contract, contracts_contractabi CASCADE")
        .execute(pool)
        .await;
}

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: Contract endpoints
// Ported from Python: contracts/tests/test_views.py
// ═══════════════════════════════════════════════════════════════════════════

/// GET /api/v1/contracts/ — empty list when no contracts seeded.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_contracts_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/contracts/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0);
    assert!(body["results"].as_array().unwrap().is_empty());
}

/// GET /api/v1/contracts/{address}/ — unknown contract returns 200 with default response.
/// Django returns a default contract object for unknown addresses (not 404).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_contract_unknown_returns_default() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/contracts/0x0000000000000000000000000000000000000001/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    // Default response has address, empty name, no ABI
    assert!(body["address"].is_string());
    assert!(body["contractAbi"].is_null());
    assert_eq!(body["trustedForDelegateCall"].as_bool().unwrap(), false);
}

/// GET /api/v1/contracts/{address}/ — invalid address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_contract_bad_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/contracts/not-an-address/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422);
}

/// GET /api/v1/contracts/ with seeded contract — response has expected fields.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_contracts_with_seeded_contract() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    // Insert a contract + ABI directly
    sqlx::query(
        "INSERT INTO contracts_contractabi (abi, description, relevance) VALUES ($1, $2, $3)"
    )
    .bind(serde_json::json!([{"type": "function", "name": "transfer"}]))
    .bind("ERC20 ABI")
    .bind(100i16)
    .execute(&pool)
    .await
    .unwrap();

    let abi_id: (i32,) = sqlx::query_as("SELECT id FROM contracts_contractabi ORDER BY id DESC LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();

    let addr_bytes = hex_to_bytes("1234567890abcdef1234567890abcdef12345678");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, $5, $6)"
    )
    .bind(&addr_bytes)
    .bind("TestContract")
    .bind("Test Contract Display")
    .bind("")
    .bind(abi_id.0)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/contracts/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 1);
    let contract = &body["results"][0];
    assert!(contract["address"].is_string(), "address should be a string");
    assert!(contract["name"].is_string(), "name should be a string");
    assert!(contract["displayName"].is_string(), "displayName should be present (camelCase)");
    assert!(contract["contractAbi"].is_object(), "contractAbi should be present");
    assert!(contract["trustedForDelegateCall"].is_boolean(), "trustedForDelegateCall should be present");
}

/// GET /api/v1/contracts/{address}/ — returns seeded contract.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_contract_returns_seeded() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    let addr_bytes = hex_to_bytes("aabb000000000000000000000000000000000001");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr_bytes)
    .bind("SimpleContract")
    .bind("Simple")
    .bind("")
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/contracts/0xaabb000000000000000000000000000000000001/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["name"].as_str().unwrap(), "SimpleContract");
    assert_eq!(body["trustedForDelegateCall"].as_bool().unwrap(), true);
    assert!(body["contractAbi"].is_null(), "no ABI linked");
}

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: Data Decoder endpoint
// Ported from Python: contracts/tests/test_views.py::test_data_decoder_view
// ═══════════════════════════════════════════════════════════════════════════

/// POST /api/v1/data-decoder/ — decode a known Safe function selector.
/// addOwnerWithThreshold(address,uint256) = 0x0d582f13
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_data_decoder_known_safe_selector() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // addOwnerWithThreshold(address owner, uint256 _threshold)
    // Selector: 0x0d582f13
    // + address padded + uint256 padded
    let data = format!(
        "0x0d582f13{}{}",
        "000000000000000000000000cccc000000000000000000000000000000000000",
        "0000000000000000000000000000000000000000000000000000000000000002"
    );

    let body = serde_json::json!({
        "data": data
    });

    let req = axum::http::Request::post("/api/v1/data-decoder/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200, "known Safe selector should be decoded");
    assert!(
        body["method"].is_string(),
        "decoded result should have 'method' field: {:?}",
        body
    );
    let method = body["method"].as_str().unwrap();
    assert!(
        method.contains("addOwnerWithThreshold"),
        "method should be addOwnerWithThreshold, got: {}",
        method
    );
}

/// POST /api/v1/data-decoder/ — decode ERC20 transfer.
/// transfer(address,uint256) = 0xa9059cbb
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_data_decoder_erc20_transfer() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let data = format!(
        "0xa9059cbb{}{}",
        "000000000000000000000000aaaa000000000000000000000000000000000000",
        "0000000000000000000000000000000000000000000000000000000000000064"  // 100
    );

    let body = serde_json::json!({
        "data": data
    });

    let req = axum::http::Request::post("/api/v1/data-decoder/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200, "ERC20 transfer selector should be decoded");
    let method = body["method"].as_str().unwrap_or("");
    assert!(
        method.contains("transfer"),
        "method should contain 'transfer', got: {}",
        method
    );
}

/// POST /api/v1/data-decoder/ — unknown selector returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_data_decoder_unknown_selector_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Random 4 bytes unlikely to match any known ABI
    let body = serde_json::json!({
        "data": "0xdeadbeef"
    });

    let req = axum::http::Request::post("/api/v1/data-decoder/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404, "unknown selector should return 404");
}

/// POST /api/v1/data-decoder/ — too short data returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_data_decoder_too_short_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    // Less than 4 bytes
    let body = serde_json::json!({
        "data": "0xab"
    });

    let req = axum::http::Request::post("/api/v1/data-decoder/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "data shorter than 4 bytes should return 422");
}

/// POST /api/v1/data-decoder/ — invalid hex returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_data_decoder_invalid_hex_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let body = serde_json::json!({
        "data": "not-hex-data"
    });

    let req = axum::http::Request::post("/api/v1/data-decoder/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "invalid hex should return 422");
}

// ═══════════════════════════════════════════════════════════════════════════
// P1 — Contracts filter: trusted_for_delegate_call param
// Django parity: contracts/tests/test_views.py
// ═══════════════════════════════════════════════════════════════════════════

/// GET /api/v1/contracts/?trustedForDelegateCall=true — filter works.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_contracts_filter_trusted_for_delegate_call_true() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    // Insert one trusted contract
    let addr1 = hex_to_bytes("aa00000000000000000000000000000000000001");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr1)
    .bind("TrustedContract")
    .bind("Trusted")
    .bind("")
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    // Insert one untrusted contract
    let addr2 = hex_to_bytes("bb00000000000000000000000000000000000002");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr2)
    .bind("UntrustedContract")
    .bind("Untrusted")
    .bind("")
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    // Filter: trustedForDelegateCall=true — should return only the trusted contract
    let req = axum::http::Request::get("/api/v1/contracts/?trustedForDelegateCall=true")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 1, "should return only trusted contracts");
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["trustedForDelegateCall"].as_bool().unwrap(), true);
    assert_eq!(results[0]["name"].as_str().unwrap(), "TrustedContract");
}

/// GET /api/v1/contracts/?trustedForDelegateCall=false — returns only untrusted.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_contracts_filter_trusted_for_delegate_call_false() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    let addr1 = hex_to_bytes("aa00000000000000000000000000000000000001");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr1)
    .bind("TrustedContract")
    .bind("Trusted")
    .bind("")
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    let addr2 = hex_to_bytes("bb00000000000000000000000000000000000002");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr2)
    .bind("UntrustedContract")
    .bind("Untrusted")
    .bind("")
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/contracts/?trustedForDelegateCall=false")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 1, "should return only untrusted contracts");
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["trustedForDelegateCall"].as_bool().unwrap(), false);
    assert_eq!(results[0]["name"].as_str().unwrap(), "UntrustedContract");
}

/// GET /api/v1/contracts/ without filter — returns all.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_contracts_no_filter_returns_all() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    let addr1 = hex_to_bytes("aa00000000000000000000000000000000000001");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr1)
    .bind("TrustedContract")
    .bind("Trusted")
    .bind("")
    .bind(true)
    .execute(&pool)
    .await
    .unwrap();

    let addr2 = hex_to_bytes("bb00000000000000000000000000000000000002");
    sqlx::query(
        "INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call) VALUES ($1, $2, $3, $4, NULL, $5)"
    )
    .bind(&addr2)
    .bind("UntrustedContract")
    .bind("Untrusted")
    .bind("")
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/contracts/")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 2, "without filter should return all contracts");
}

// ---------------------------------------------------------------------------
// Utility
// ---------------------------------------------------------------------------

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}
