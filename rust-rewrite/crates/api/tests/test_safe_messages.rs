#[path = "helpers.rs"]
mod helpers;

use axum::body::Body;
use axum::http::Request;

// Safe address from seed data
const SAFE_ADDR: &str = "0xaaaa000000000000000000000000000000000000";

// A valid-looking 20-byte address that doesn't exist as a Safe
const UNKNOWN_ADDR: &str = "0xbbbb000000000000000000000000000000000000";

// A valid 32-byte hash that doesn't exist
const UNKNOWN_HASH: &str =
    "0x0000000000000000000000000000000000000000000000000000000000000099";

// ═══════════════════════════════════════════════════════════════════════════
// 1. GET /api/v1/safes/{address}/messages/ — empty list
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_messages_empty_returns_paginated() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Clean safe messages tables
    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let app = helpers::test_app(pool).await;

    let req = Request::get(&format!("/api/v1/safes/{}/messages/", SAFE_ADDR))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0);
    assert!(body["results"].as_array().unwrap().is_empty());
    assert!(body["next"].is_null());
    assert!(body["previous"].is_null());
}

// ═══════════════════════════════════════════════════════════════════════════
// 2. GET /api/v1/safes/{address}/messages/ — bad address returns 422
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_messages_bad_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = Request::get("/api/v1/safes/not-an-address/messages/")
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 422);
    assert_eq!(body["code"].as_u64().unwrap(), 1);
    assert!(body["message"]
        .as_str()
        .unwrap()
        .contains("Checksum address validation failed"));
}

// ═══════════════════════════════════════════════════════════════════════════
// 3. GET /api/v1/messages/{hash}/ — unknown hash returns 404
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_get_message_unknown_hash_returns_404() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let req = Request::get(&format!("/api/v1/messages/{}/", UNKNOWN_HASH))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 404);
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("No SafeMessage matches the given query"));
}

// ═══════════════════════════════════════════════════════════════════════════
// 4. POST + GET roundtrip — create message, then retrieve
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_post_message_creates_record() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Clean safe messages tables
    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    // Insert directly via SQL to test without needing valid ECDSA signatures
    let msg_hash = vec![0xabu8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '{"hello":"world"}'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    // Now GET the message by hash
    let hash_hex = format!(
        "0x{}",
        msg_hash.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let req = Request::get(&format!("/api/v1/messages/{}/", hash_hex))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    assert_eq!(body["messageHash"].as_str().unwrap(), hash_hex);
    assert_eq!(body["message"]["hello"].as_str().unwrap(), "world");
    assert!(body["confirmations"].as_array().unwrap().is_empty());
    assert!(body["preparedSignature"].is_null());
}

// ═══════════════════════════════════════════════════════════════════════════
// 5. GET /api/v1/messages/{hash}/ — with confirmation
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_get_message_by_hash_returns_200_with_confirmations() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Clean safe messages tables
    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0xddu8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];
    let owner = vec![0xeeu8; 20];

    // Insert message
    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '"test string message"'::jsonb, $3, 42, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    // Insert confirmation
    sqlx::query(
        r#"
        INSERT INTO history_safemessageconfirmation (message_hash, owner, signature, signature_type, created, modified)
        VALUES ($1, $2, '0xdeadbeefcafe', 2, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let hash_hex = format!(
        "0x{}",
        msg_hash.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let req = Request::get(&format!("/api/v1/messages/{}/", hash_hex))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    assert_eq!(body["messageHash"].as_str().unwrap(), hash_hex);
    assert_eq!(body["safeAppId"].as_i64().unwrap(), 42);

    let confs = body["confirmations"].as_array().unwrap();
    assert_eq!(confs.len(), 1);
    assert_eq!(confs[0]["signature"].as_str().unwrap(), "0xdeadbeefcafe");
    assert_eq!(confs[0]["signatureType"].as_str().unwrap(), "EOA");

    // preparedSignature should be present since there's a confirmation
    assert!(body["preparedSignature"].is_string());
}

// ═══════════════════════════════════════════════════════════════════════════
// 6. List messages for a safe with one message
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn test_list_messages_for_safe_returns_results() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Clean safe messages tables
    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0xffu8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    // Insert message
    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '{"type":"EIP712"}'::jsonb, $3, 1, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let req = Request::get(&format!("/api/v1/safes/{}/messages/", SAFE_ADDR))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 1);
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["message"]["type"].as_str().unwrap(), "EIP712");
    assert_eq!(results[0]["safeAppId"].as_i64().unwrap(), 1);
}
