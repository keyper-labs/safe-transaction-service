#[path = "helpers.rs"]
mod helpers;

use serial_test::serial;

const ADMIN_KEY: &str = "test-admin-key-123";

/// Build an app with admin API key enabled.
async fn admin_app(pool: sqlx::PgPool) -> axum::Router {
    let mut config = common::AppConfig::test_default();
    config.admin_api_key = Some(ADMIN_KEY.to_string());
    helpers::test_app_with_config(pool, config).await
}

/// Build a request with the admin key header.
fn admin_request(method: &str, uri: &str) -> axum::http::request::Builder {
    axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {}", ADMIN_KEY))
        .header("content-type", "application/json")
}

/// Clean contract tables.
async fn clean_contracts(pool: &sqlx::PgPool) {
    let _ = sqlx::query("TRUNCATE contracts_contract, contracts_contractabi CASCADE")
        .execute(pool)
        .await;
}

// ═══════════════════════════════════════════════════════════════════════════
// Auth tests
// ═══════════════════════════════════════════════════════════════════════════

/// Admin endpoints return 403 when no X-Admin-Key header.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_admin_no_key_returns_403() {
    let pool = helpers::test_pool().await;
    let app = admin_app(pool).await;

    let req = axum::http::Request::get("/api/v1/admin/diagnostics")
        .body(axum::body::Body::empty())
        .unwrap();

    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 403);
}

/// Admin endpoints return 403 when wrong key.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_admin_wrong_key_returns_403() {
    let pool = helpers::test_pool().await;
    let app = admin_app(pool).await;

    let req = axum::http::Request::get("/api/v1/admin/diagnostics")
        .header("authorization", "Bearer wrong-key")
        .body(axum::body::Body::empty())
        .unwrap();

    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 403);
}

/// Admin endpoints return 403 when admin_api_key is not configured.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_admin_disabled_returns_403() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get("/api/v1/admin/diagnostics")
        .header("authorization", "Bearer any-key")
        .body(axum::body::Body::empty())
        .unwrap();

    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 403);
}

/// Admin endpoints succeed with correct key.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_admin_correct_key_returns_200() {
    let pool = helpers::test_pool().await;
    let app = admin_app(pool).await;

    let req = admin_request("GET", "/api/v1/admin/diagnostics")
        .body(axum::body::Body::empty())
        .unwrap();

    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 200);
}

// ═══════════════════════════════════════════════════════════════════════════
// Diagnostics
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_diagnostics_returns_expected_shape() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = admin_app(pool).await;

    let req = admin_request("GET", "/api/v1/admin/diagnostics")
        .body(axum::body::Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["indexing"].is_object(), "should have indexing: {body}");
    assert!(body["tableCounts"].is_object(), "should have tableCounts: {body}");
    assert!(body["config"].is_object(), "should have config: {body}");
    assert!(body["tableCounts"]["tokens"].is_number());
    assert!(body["config"]["chainId"].is_string());
}

// ═══════════════════════════════════════════════════════════════════════════
// Contract CRUD
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_contract_crud_lifecycle() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    let addr = "0x9641d764fc13c8B624c04430C7356C1C7C8102e2";

    // CREATE
    let app = admin_app(pool.clone()).await;
    let req = admin_request("POST", "/api/v1/admin/contracts")
        .body(axum::body::Body::from(serde_json::json!({
            "address": addr,
            "name": "MultiSendCallOnly",
            "displayName": "Safe: MultiSendCallOnly 1.4.1",
            "trustedForDelegateCall": true
        }).to_string()))
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 201, "create should return 201");

    // Verify via public API
    let app = admin_app(pool.clone()).await;
    let req = axum::http::Request::get(&format!("/api/v1/contracts/{addr}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["name"], "MultiSendCallOnly");
    assert_eq!(body["trustedForDelegateCall"], true);

    // UPDATE
    let app = admin_app(pool.clone()).await;
    let req = admin_request("PUT", &format!("/api/v1/admin/contracts/{addr}"))
        .body(axum::body::Body::from(serde_json::json!({
            "name": "MultiSendCallOnly-Updated"
        }).to_string()))
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 200, "update should return 200");

    // Verify update
    let app = admin_app(pool.clone()).await;
    let req = axum::http::Request::get(&format!("/api/v1/contracts/{addr}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["name"], "MultiSendCallOnly-Updated");

    // DELETE
    let app = admin_app(pool.clone()).await;
    let req = admin_request("DELETE", &format!("/api/v1/admin/contracts/{addr}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 204, "delete should return 204");
}

// ═══════════════════════════════════════════════════════════════════════════
// Contract ABI CRUD
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_contract_abi_crud_lifecycle() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    let abi_json = serde_json::json!([{
        "name": "multiSend",
        "type": "function",
        "inputs": [{"name": "transactions", "type": "bytes"}],
        "outputs": [],
        "stateMutability": "payable"
    }]);

    // CREATE
    let app = admin_app(pool.clone()).await;
    let req = admin_request("POST", "/api/v1/admin/contract-abis")
        .body(axum::body::Body::from(serde_json::json!({
            "description": "Safe MultiSendCallOnly",
            "relevance": 100,
            "abi": abi_json
        }).to_string()))
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 201, "create ABI should return 201");
    let abi_id = body["id"].as_i64().expect("should return id");
    assert!(abi_id > 0);

    // UPDATE
    let app = admin_app(pool.clone()).await;
    let req = admin_request("PUT", &format!("/api/v1/admin/contract-abis/{abi_id}"))
        .body(axum::body::Body::from(serde_json::json!({
            "description": "Updated description"
        }).to_string()))
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 200, "update ABI should return 200");

    // DELETE
    let app = admin_app(pool.clone()).await;
    let req = admin_request("DELETE", &format!("/api/v1/admin/contract-abis/{abi_id}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 204, "delete ABI should return 204");
}

// ═══════════════════════════════════════════════════════════════════════════
// Contract + ABI linked
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_contract_with_abi_returns_abi_in_response() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    clean_contracts(&pool).await;

    let addr = "0x40A2aCCbd92BCA938b02010E17A5b8929b49130D";

    // Create ABI first
    let app = admin_app(pool.clone()).await;
    let req = admin_request("POST", "/api/v1/admin/contract-abis")
        .body(axum::body::Body::from(serde_json::json!({
            "description": "Safe MultiSendCallOnly",
            "relevance": 100,
            "abi": [{"name":"multiSend","type":"function","inputs":[{"name":"transactions","type":"bytes"}],"outputs":[],"stateMutability":"payable"}]
        }).to_string()))
        .unwrap();
    let (_, body) = helpers::response_json(app, req).await;
    let abi_id = body["id"].as_i64().unwrap();

    // Create contract linked to ABI
    let app = admin_app(pool.clone()).await;
    let req = admin_request("POST", "/api/v1/admin/contracts")
        .body(axum::body::Body::from(serde_json::json!({
            "address": addr,
            "name": "MultiSendCallOnly",
            "displayName": "Safe: MultiSendCallOnly 1.3.0",
            "abiId": abi_id,
            "trustedForDelegateCall": true
        }).to_string()))
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 201);

    // Verify public API returns ABI
    let app = admin_app(pool.clone()).await;
    let req = axum::http::Request::get(&format!("/api/v1/contracts/{addr}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert_eq!(body["name"], "MultiSendCallOnly");
    assert!(body["contractAbi"].is_object(), "should include ABI object");
    assert_eq!(body["contractAbi"]["description"], "Safe MultiSendCallOnly");
}

// ═══════════════════════════════════════════════════════════════════════════
// Token flags
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_update_token_flags() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;

    // Insert a test token directly
    sqlx::query("INSERT INTO tokens_token (address, name, symbol, decimals) VALUES ($1, 'TestToken', 'TT', 18)")
        .bind(&vec![0x01u8; 20])
        .execute(&pool)
        .await
        .unwrap();

    let addr_hex = format!("0x{}", vec![0x01u8; 20].iter().map(|b| format!("{b:02x}")).collect::<String>());

    let app = admin_app(pool.clone()).await;
    let req = admin_request("PUT", &format!("/api/v1/admin/tokens/{addr_hex}"))
        .body(axum::body::Body::from(serde_json::json!({
            "trusted": true,
            "spam": false
        }).to_string()))
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 200);

    // Verify the flags were set
    let (trusted, spam): (bool, bool) = sqlx::query_as(
        "SELECT trusted, spam FROM tokens_token WHERE address = $1"
    )
    .bind(&vec![0x01u8; 20])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(trusted);
    assert!(!spam);
}

/// Updating a nonexistent token returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_update_token_flags_nonexistent() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = admin_app(pool).await;

    let req = admin_request("PUT", "/api/v1/admin/tokens/0x0000000000000000000000000000000000000001")
        .body(axum::body::Body::from(serde_json::json!({
            "trusted": true
        }).to_string()))
        .unwrap();
    let resp = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(resp.status(), 404);
}

// ═══════════════════════════════════════════════════════════════════════════
// Job control
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_job_status_returns_indexing_info() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = admin_app(pool).await;

    let req = admin_request("GET", "/api/v1/admin/jobs")
        .body(axum::body::Body::empty())
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["indexing"].is_object(), "should have indexing: {body}");
    assert!(body["tableCounts"].is_object(), "should have tableCounts: {body}");
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_reindex_safe_events() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;

    // Ensure indexing status row exists
    sqlx::query("INSERT INTO history_indexingstatus (indexing_type, block_number, shard_id) VALUES (1, 50000, 0) ON CONFLICT DO NOTHING")
        .execute(&pool)
        .await
        .unwrap();

    let app = admin_app(pool.clone()).await;
    let req = admin_request("POST", "/api/v1/admin/jobs/reindex-safe-events")
        .body(axum::body::Body::from(serde_json::json!({
            "fromBlock": 1000
        }).to_string()))
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["detail"].is_string(), "should have detail message: {body}");

    // Verify cursor was updated
    let (block,): (i64,) = sqlx::query_as(
        "SELECT block_number::bigint FROM history_indexingstatus WHERE indexing_type = 1"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(block, 1000);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_reprocess_safes_all() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    let app = admin_app(pool.clone()).await;
    let req = admin_request("POST", "/api/v1/admin/jobs/reprocess-safes")
        .body(axum::body::Body::from(serde_json::json!({
            "addresses": []
        }).to_string()))
        .unwrap();
    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["detail"].is_string(), "should have detail message: {body}");

    // Verify tables were cleared
    let (ss_count,): (i64,) = sqlx::query_as("SELECT count(*) FROM history_safestatus")
        .fetch_one(&pool).await.unwrap();
    let (sls_count,): (i64,) = sqlx::query_as("SELECT count(*) FROM history_safelaststatus")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(ss_count, 0);
    assert_eq!(sls_count, 0);
}
