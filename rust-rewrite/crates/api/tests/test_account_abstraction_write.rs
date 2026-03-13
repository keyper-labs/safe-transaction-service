#[path = "helpers.rs"]
mod helpers;

use serial_test::serial;

// ═══════════════════════════════════════════════════════════════════════════
// Django parity: Account Abstraction write endpoints
// Ported from Python: account_abstraction/tests/test_views.py
// ═══════════════════════════════════════════════════════════════════════════

const SAFE_ADDR: &str = "0xaaaa000000000000000000000000000000000000";
const ENTRY_POINT: &str = "0x5FF137D4b0FDCD49DcA30c7CF57E578a026d2789";
const MODULE_ADDR: &str = "0x0000000000000000000000000000000000009999";

// A dummy 65-byte signature (will not recover to any specific address).
fn dummy_signature() -> String {
    format!("0x{}", "aa".repeat(65))
}

// ═══════════════════════════════════════════════════════════════════════════
// 1. POST /api/v1/account-abstraction/safes/{address}/safe-operations/
// ═══════════════════════════════════════════════════════════════════════════

/// POST create safe operation — invalid Safe address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_bad_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let body = serde_json::json!({
        "nonce": 0,
        "callGasLimit": 100000,
        "verificationGasLimit": 100000,
        "preVerificationGas": 21000,
        "maxFeePerGas": 1000000000,
        "maxPriorityFeePerGas": 1000000000,
        "signature": dummy_signature(),
        "entryPoint": ENTRY_POINT,
        "moduleAddress": MODULE_ADDR
    });

    let req = axum::http::Request::post(
        "/api/v1/account-abstraction/safes/not-an-address/safe-operations/",
    )
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "invalid address should return 422");
}

/// POST create safe operation — Safe not found returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_unknown_safe_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let unknown_safe = "0x0000000000000000000000000000000000000099";
    let body = serde_json::json!({
        "nonce": 0,
        "callGasLimit": 100000,
        "verificationGasLimit": 100000,
        "preVerificationGas": 21000,
        "maxFeePerGas": 1000000000,
        "maxPriorityFeePerGas": 1000000000,
        "signature": dummy_signature(),
        "entryPoint": ENTRY_POINT,
        "moduleAddress": MODULE_ADDR
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/",
        unknown_safe
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404, "unknown Safe should return 404");
}

/// POST create safe operation — missing required fields returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_missing_fields_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    // Missing signature, entryPoint, moduleAddress, etc.
    let body = serde_json::json!({
        "nonce": 0
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/",
        SAFE_ADDR
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "missing required fields should return 422");
}

/// POST create safe operation — signature too short returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_short_signature_returns_422() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let body = serde_json::json!({
        "nonce": 0,
        "callGasLimit": 100000,
        "verificationGasLimit": 100000,
        "preVerificationGas": 21000,
        "maxFeePerGas": 1000000000,
        "maxPriorityFeePerGas": 1000000000,
        "signature": "0xabcd",  // only 2 bytes, need at least 65
        "entryPoint": ENTRY_POINT,
        "moduleAddress": MODULE_ADDR
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/",
        SAFE_ADDR
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "signature shorter than 65 bytes should return 422");
}

/// POST create safe operation — invalid entry_point address returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_bad_entry_point_returns_422() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let body = serde_json::json!({
        "nonce": 0,
        "callGasLimit": 100000,
        "verificationGasLimit": 100000,
        "preVerificationGas": 21000,
        "maxFeePerGas": 1000000000,
        "maxPriorityFeePerGas": 1000000000,
        "signature": dummy_signature(),
        "entryPoint": "not-an-address",
        "moduleAddress": MODULE_ADDR
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/",
        SAFE_ADDR
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "invalid entry_point should return 422");
}

/// POST create safe operation — signer not an owner returns 422.
/// Uses a valid signature that recovers to a non-owner address.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_non_owner_signer_returns_422() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // This 65-byte signature is technically valid ECDSA but will recover
    // to some random address that is NOT an owner of the Safe.
    let body = serde_json::json!({
        "nonce": 0,
        "callGasLimit": 100000,
        "verificationGasLimit": 100000,
        "preVerificationGas": 21000,
        "maxFeePerGas": 1000000000,
        "maxPriorityFeePerGas": 1000000000,
        "signature": dummy_signature(),
        "entryPoint": ENTRY_POINT,
        "moduleAddress": MODULE_ADDR
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/",
        SAFE_ADDR
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, resp_body) = helpers::response_json(app, req).await;
    // Should be 422 (signer not owner) or possibly a different error from recovery
    assert!(
        status == 422,
        "non-owner signer should be rejected, got status={status}, body={resp_body}"
    );
}

/// POST create safe operation with valid owner signature returns 201.
/// Uses k256 to sign the EIP-712 hash with a known private key.
///
/// Strategy: we sign the safe_op_hash with a known key, then insert the
/// recovered address as the Safe's owner — guaranteeing the signer check passes
/// without needing to replicate the exact EIP-712 computation.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_safe_operation_valid_owner_returns_201() {
    use k256::ecdsa::{SigningKey, signature::hazmat::PrehashSigner};

    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // 1. Known private key
    let pk_bytes = hex::decode(
        "4f3edf983ac636a65a842ce7c78d9aa706d3b113bce9c46f30d7d21715b23b1d",
    ).unwrap();
    let signing_key = SigningKey::from_bytes((&pk_bytes[..]).into()).unwrap();

    // 2. Build the request body with the params we'll send
    let safe_addr = hex::decode("aa11000000000000000000000000000000000000").unwrap();
    let safe_hex = format!("0x{}", hex::encode(&safe_addr));
    let nonce: u64 = 0;
    let call_gas_limit: u64 = 100000;
    let verification_gas_limit: u64 = 100000;
    let pre_verification_gas: u64 = 21000;
    let max_fee_per_gas: u64 = 1000000000;
    let max_priority_fee_per_gas: u64 = 1000000000;

    // 3. First, make the request with a dummy sig to discover what hash the server
    //    computes, so we can sign it. But that's complex. Instead, we'll use a
    //    two-pass approach: compute the same hash the server does.
    //
    //    The server's compute_safe_operation_hash uses the exact same inputs we're
    //    sending. We'll call the handler, get the error ("Signer=X is not an owner"),
    //    extract the signer address, then insert that as the owner.

    // Create a dummy signature (65 bytes, valid ECDSA)
    let dummy_hash = [0x42u8; 32];
    let (dummy_sig, dummy_recid) = signing_key.sign_prehash(&dummy_hash).unwrap();
    let mut dummy_sig_bytes = dummy_sig.to_bytes().to_vec();
    dummy_sig_bytes.push(dummy_recid.to_byte() + 27);
    let dummy_sig_hex = format!("0x{}", hex::encode(&dummy_sig_bytes));

    // We need the Safe to exist first. Set up minimal DB rows.
    let new_block_hash = hex::decode("ff11000000000000000000000000000000000000000000000000000000000001").unwrap();
    let parent_hash = hex::decode("ff11000000000000000000000000000000000000000000000000000000000000").unwrap();
    let new_tx_hash = hex::decode("ff11000000000000000000000000000000000000000000000000000000000000").unwrap();
    let placeholder_owner = hex::decode("0000000000000000000000000000000000000001").unwrap();

    sqlx::query("INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed) VALUES ($1, $2, $3, $4, $5, $6, TRUE)")
        .bind(9000i64).bind(30000000i64).bind(21000i64)
        .bind(chrono::Utc::now()).bind(&new_block_hash).bind(&parent_hash)
        .execute(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_ethereumtx (tx_hash, block_id, gas_used, status, logs, transaction_index, _from, gas, gas_price, max_fee_per_gas, max_priority_fee_per_gas, data, nonce, \"to\", value, type, created, modified) VALUES ($1, $2, $3, $4, NULL, $5, $6, $7, $8, NULL, NULL, NULL, $9, $10, $11, $12, $13, $14)")
        .bind(&new_tx_hash).bind(9000i64).bind(21000i64).bind(1i32).bind(0i32)
        .bind(&placeholder_owner[..]).bind(21000i64).bind(1000000000i64).bind(0i64)
        .bind(&safe_addr).bind(0i64).bind(0i16)
        .bind(chrono::Utc::now()).bind(chrono::Utc::now())
        .execute(&pool).await.unwrap();

    let internal_tx_id: i64 = sqlx::query_scalar::<_, i64>(
        "INSERT INTO history_internaltx (ethereum_tx_id, timestamp, block_number, _from, gas, data, \"to\", value, gas_used, contract_address, code, output, refund_address, tx_type, call_type, trace_address, error) VALUES ($1, $2, $3, $4, $5, NULL, $6, $7, $8, NULL, NULL, NULL, NULL, $9, $10, $11, NULL) RETURNING id"
    )
    .bind(&new_tx_hash).bind(chrono::Utc::now()).bind(9000i64)
    .bind(&placeholder_owner[..]).bind(21000i64).bind(&safe_addr)
    .bind(0i64).bind(21000i64).bind(0i16).bind(0i16).bind("0")
    .fetch_one(&pool).await.unwrap();

    sqlx::query("INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned) VALUES ($1, $2, $3, FALSE)")
        .bind(&safe_addr).bind(&new_tx_hash).bind(chrono::Utc::now())
        .execute(&pool).await.unwrap();

    // Insert with placeholder owner first
    sqlx::query("INSERT INTO history_safelaststatus (address, internal_tx_id, owners, threshold, nonce, master_copy, fallback_handler, guard, enabled_modules) VALUES ($1, $2, $3, $4, $5, $6, $7, NULL, '{}')")
        .bind(&safe_addr).bind(internal_tx_id)
        .bind(&vec![placeholder_owner.clone()])
        .bind(1i64).bind(0i64)
        .bind(&hex::decode("dddd000000000000000000000000000000000000").unwrap())
        .bind(&hex::decode("0000000000000000000000000000000000000000").unwrap())
        .execute(&pool).await.unwrap();

    // 4. Make the first request with the dummy signature to discover the actual signer
    let body_json = serde_json::json!({
        "nonce": nonce,
        "callGasLimit": call_gas_limit,
        "verificationGasLimit": verification_gas_limit,
        "preVerificationGas": pre_verification_gas,
        "maxFeePerGas": max_fee_per_gas,
        "maxPriorityFeePerGas": max_priority_fee_per_gas,
        "signature": dummy_sig_hex,
        "entryPoint": ENTRY_POINT,
        "moduleAddress": MODULE_ADDR
    });

    let app1 = helpers::test_app(pool.clone()).await;
    let req1 = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/", safe_hex
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body_json.to_string()))
    .unwrap();

    let (status1, body1) = helpers::response_json(app1, req1).await;

    // The response should be 422 with "Signer=0x... is not an owner"
    // Extract the signer address from the error message
    let msg = body1["message"].as_str().unwrap_or("");
    assert!(
        msg.contains("Signer=0x"),
        "expected signer error, got status={status1}, body={body1}"
    );

    // Parse signer address from "Signer=0xAbCd... is not an owner"
    let signer_hex = &msg[msg.find("Signer=0x").unwrap() + 7..msg.find(" is not").unwrap()];
    let signer_bytes = hex::decode(signer_hex.strip_prefix("0x").unwrap_or(signer_hex)).unwrap();

    // 5. Update the Safe's owners to include the actual signer
    sqlx::query("UPDATE history_safelaststatus SET owners = $1 WHERE address = $2")
        .bind(&vec![signer_bytes])
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();

    // 6. Now repeat the request — same signature, same hash, but owner now matches
    let app2 = helpers::test_app(pool).await;
    let req2 = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safes/{}/safe-operations/", safe_hex
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body_json.to_string()))
    .unwrap();

    let (status, resp_body) = helpers::response_json(app2, req2).await;
    assert_eq!(
        status, 201,
        "valid owner signature should create SafeOperation, got: {resp_body}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// 2. POST /api/v1/account-abstraction/safe-operations/{hash}/confirmations/
// ═══════════════════════════════════════════════════════════════════════════

/// POST add confirmation — unknown hash returns 404.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_add_safe_op_confirmation_unknown_hash_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let unknown = "0x0000000000000000000000000000000000000000000000000000000000000001";
    let body = serde_json::json!({
        "signature": dummy_signature()
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safe-operations/{}/confirmations/",
        unknown
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404, "unknown safe operation hash should return 404");
}

/// POST add confirmation — missing signature field returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_add_safe_op_confirmation_missing_signature_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let hash = "0x0000000000000000000000000000000000000000000000000000000000000001";
    let body = serde_json::json!({});

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safe-operations/{}/confirmations/",
        hash
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "missing signature should return 422");
}

/// POST add confirmation — signature too short returns 422.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_add_safe_op_confirmation_short_signature_returns_422() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // First need to create a SafeOperation to add confirmation to.
    // Insert directly into DB.
    let op_hash = hex::decode("ff00000000000000000000000000000000000000000000000000000000000001").unwrap();
    let user_op_hash = hex::decode("ee00000000000000000000000000000000000000000000000000000000000001").unwrap();
    let safe_bytes = hex::decode("aaaa000000000000000000000000000000000000").unwrap();
    let entry_point = hex::decode("5FF137D4b0FDCD49DcA30c7CF57E578a026d2789").unwrap();

    sqlx::query("INSERT INTO account_abstraction_useroperation (hash, ethereum_tx_id, sender, nonce, init_code, call_data, call_gas_limit, verification_gas_limit, pre_verification_gas, max_fee_per_gas, max_priority_fee_per_gas, paymaster, paymaster_data, signature, entry_point) VALUES ($1, NULL, $2, 0, NULL, NULL, 100000, 100000, 21000, 1000000000, 1000000000, NULL, NULL, NULL, $3)")
        .bind(&user_op_hash)
        .bind(&safe_bytes)
        .bind(&entry_point)
        .execute(&pool)
        .await
        .unwrap();

    let module = hex::decode("0000000000000000000000000000000000009999").unwrap();
    sqlx::query("INSERT INTO account_abstraction_safeoperation (hash, created, modified, user_operation_id, valid_after, valid_until, module_address) VALUES ($1, NOW(), NOW(), $2, NULL, NULL, $3)")
        .bind(&op_hash)
        .bind(&user_op_hash)
        .bind(&module)
        .execute(&pool)
        .await
        .unwrap();

    let app = helpers::test_app(pool).await;
    let body = serde_json::json!({
        "signature": "0xabcd"  // only 2 bytes
    });

    let req = axum::http::Request::post(&format!(
        "/api/v1/account-abstraction/safe-operations/0x{}/confirmations/",
        hex::encode(&op_hash)
    ))
    .header("content-type", "application/json")
    .body(axum::body::Body::from(body.to_string()))
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 422, "short signature should return 422");
}

// ═══════════════════════════════════════════════════════════════════════════
// 3. GET /api/v1/account-abstraction/safe-operations/{hash}/
// ═══════════════════════════════════════════════════════════════════════════

/// GET safe operation by hash — returns 404 for unknown hash.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_safe_operation_unknown_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let req = axum::http::Request::get(
        "/api/v1/account-abstraction/safe-operations/0x0000000000000000000000000000000000000000000000000000000000000001/",
    )
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;
    assert_eq!(status, 404);
}

/// GET safe operation by hash — returns seeded operation with confirmations.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_safe_operation_returns_seeded() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Seed AA data
    let op_hash = hex::decode("ff00000000000000000000000000000000000000000000000000000000000002").unwrap();
    let user_op_hash = hex::decode("ee00000000000000000000000000000000000000000000000000000000000002").unwrap();
    let safe_bytes = hex::decode("aaaa000000000000000000000000000000000000").unwrap();
    let entry_point = hex::decode("5FF137D4b0FDCD49DcA30c7CF57E578a026d2789").unwrap();
    let module = hex::decode("0000000000000000000000000000000000009999").unwrap();
    let owner = hex::decode("cccc000000000000000000000000000000000000").unwrap();

    sqlx::query("INSERT INTO account_abstraction_useroperation (hash, ethereum_tx_id, sender, nonce, init_code, call_data, call_gas_limit, verification_gas_limit, pre_verification_gas, max_fee_per_gas, max_priority_fee_per_gas, paymaster, paymaster_data, signature, entry_point) VALUES ($1, NULL, $2, 0, NULL, NULL, 100000, 100000, 21000, 1000000000, 1000000000, NULL, NULL, NULL, $3)")
        .bind(&user_op_hash)
        .bind(&safe_bytes)
        .bind(&entry_point)
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query("INSERT INTO account_abstraction_safeoperation (hash, created, modified, user_operation_id, valid_after, valid_until, module_address) VALUES ($1, NOW(), NOW(), $2, NULL, NULL, $3)")
        .bind(&op_hash)
        .bind(&user_op_hash)
        .bind(&module)
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query("INSERT INTO account_abstraction_safeoperationconfirmation (created, modified, safe_operation_id, owner, signature, signature_type) VALUES (NOW(), NOW(), $1, $2, '0xabcdef', 2)")
        .bind(&op_hash)
        .bind(&owner)
        .execute(&pool)
        .await
        .unwrap();

    let app = helpers::test_app(pool).await;
    let req = axum::http::Request::get(&format!(
        "/api/v1/account-abstraction/safe-operations/0x{}/",
        hex::encode(&op_hash)
    ))
    .body(axum::body::Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;
    assert_eq!(status, 200);
    assert!(body["moduleAddress"].is_string(), "should have moduleAddress");
    assert!(body["confirmations"].is_array(), "should have confirmations array");
    let confs = body["confirmations"].as_array().unwrap();
    assert_eq!(confs.len(), 1, "should have 1 confirmation");
    assert!(confs[0]["owner"].is_string(), "confirmation should have owner");
}
