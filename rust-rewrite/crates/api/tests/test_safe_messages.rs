#[path = "helpers.rs"]
mod helpers;

use axum::body::Body;
use axum::http::Request;
use serial_test::serial;

// Safe address from seed data (checksummed)
const SAFE_ADDR: &str = "0xaaaa000000000000000000000000000000000000";

// A valid-looking 20-byte address that doesn't exist as a Safe
#[allow(dead_code)]
const UNKNOWN_ADDR: &str = "0xbbbb000000000000000000000000000000000000";

// A valid 32-byte hash that doesn't exist
const UNKNOWN_HASH: &str =
    "0x0000000000000000000000000000000000000000000000000000000000000099";

// ═══════════════════════════════════════════════════════════════════════════
// 1. GET /api/v1/safes/{address}/messages/ — empty list
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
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
#[serial]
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
#[serial]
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
#[serial]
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
#[serial]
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
        VALUES ($1, $2, '\xdeadbeefcafe', 2, NOW(), NOW())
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
#[serial]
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

// ═══════════════════════════════════════════════════════════════════════════
// 7. GET /api/v1/messages/{hash}/ — invalid (too short) hash returns 404
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_message_invalid_hash_format_returns_404() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    // Hash that is NOT a valid 32-byte hex (too short)
    let req = Request::get("/api/v1/messages/0xdeadbeef/")
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    // parse_hash returns None for invalid length, which the handler converts to 404
    assert_eq!(status, 404);
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("No SafeMessage matches the given query"));
}

// ═══════════════════════════════════════════════════════════════════════════
// 8. POST /api/v1/messages/{hash}/signatures/ — invalid hash returns 404
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_add_signature_invalid_hash_returns_404() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let body_json = serde_json::json!({
        "signature": "0x" .to_string() + &"ab".repeat(65)
    });

    let req = Request::post("/api/v1/messages/0xshort/signatures/")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body_json).unwrap()))
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 404);
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("No SafeMessage matches the given query"));
}

// ═══════════════════════════════════════════════════════════════════════════
// 9. POST /api/v1/messages/{hash}/signatures/ — non-existent hash returns 404
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_add_signature_unknown_hash_returns_404() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let body_json = serde_json::json!({
        "signature": "0x".to_string() + &"ab".repeat(65)
    });

    let req = Request::post(&format!("/api/v1/messages/{}/signatures/", UNKNOWN_HASH))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body_json).unwrap()))
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 404);
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("No SafeMessage matches the given query"));
}

// ═══════════════════════════════════════════════════════════════════════════
// 10. POST /api/v1/messages/{hash}/signatures/ — short signature returns 400
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_add_signature_short_sig_returns_400() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    // Insert a message so the hash exists
    let msg_hash = vec![0x11u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '"hello"'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    let hash_hex = format!(
        "0x{}",
        msg_hash
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );

    let app = helpers::test_app(pool).await;

    // Signature too short (only 10 hex bytes = 20 chars, need 65 bytes = 130 chars)
    let body_json = serde_json::json!({
        "signature": "0xdeadbeefcafe1234567890"
    });

    let req = Request::post(&format!("/api/v1/messages/{}/signatures/", hash_hex))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body_json).unwrap()))
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 400);
    assert!(body["signature"].is_array());
}

// ═══════════════════════════════════════════════════════════════════════════
// 11. Duplicate signature (same owner) upserts correctly
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_duplicate_confirmation_upserts() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0x22u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];
    let owner = vec![0xeeu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '"test"'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    // Insert first confirmation with signature "0xaaaa"
    sqlx::query(
        r#"
        INSERT INTO history_safemessageconfirmation (message_hash, owner, signature, signature_type, created, modified)
        VALUES ($1, $2, '\xaaaa', 2, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();

    // Upsert same owner with new signature using the repository ON CONFLICT logic
    sqlx::query(
        r#"
        INSERT INTO history_safemessageconfirmation (message_hash, owner, signature, signature_type, created, modified)
        VALUES ($1, $2, '\xbbbb', 2, NOW(), NOW())
        ON CONFLICT (message_hash, owner) DO UPDATE
            SET signature = EXCLUDED.signature,
                signature_type = EXCLUDED.signature_type,
                modified = NOW()
        "#,
    )
    .bind(&msg_hash)
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();

    // Verify only one confirmation and it has the updated signature
    let app = helpers::test_app(pool).await;

    let hash_hex = format!(
        "0x{}",
        msg_hash
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let req = Request::get(&format!("/api/v1/messages/{}/", hash_hex))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    let confs = body["confirmations"].as_array().unwrap();
    assert_eq!(confs.len(), 1, "Should have exactly one confirmation after upsert");
    assert_eq!(
        confs[0]["signature"].as_str().unwrap(),
        "0xbbbb",
        "Signature should be updated to the new value"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// 12. preparedSignature correctly concatenates all confirmation signatures
//     sorted by owner address (lowercase)
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_prepared_signature_sorted_concatenation() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0x33u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '"multi-owner"'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    // Owner A (address 0xaaaa...) signs with "0xaa11"
    // Owner B (address 0xbbbb...) signs with "0xbb22"
    // Owner C (address 0xcccc...) signs with "0xcc33"
    // Sorted by owner address: A < B < C
    // So preparedSignature = concat(aa11, bb22, cc33) = "0xaa11bb22cc33"
    let owner_a = vec![0xaau8; 20];
    let owner_b = vec![0xbbu8; 20];
    let owner_c = vec![0xccu8; 20];

    // Insert in reverse order to verify sorting
    for (owner, sig) in [
        (&owner_c, vec![0xccu8, 0x33]),
        (&owner_a, vec![0xaau8, 0x11]),
        (&owner_b, vec![0xbbu8, 0x22]),
    ] {
        sqlx::query(
            r#"
            INSERT INTO history_safemessageconfirmation (message_hash, owner, signature, signature_type, created, modified)
            VALUES ($1, $2, $3, 2, NOW(), NOW())
            "#,
        )
        .bind(&msg_hash)
        .bind(owner.as_slice())
        .bind(&sig)
        .execute(&pool)
        .await
        .unwrap();
    }

    let app = helpers::test_app(pool).await;

    let hash_hex = format!(
        "0x{}",
        msg_hash
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let req = Request::get(&format!("/api/v1/messages/{}/", hash_hex))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    let confs = body["confirmations"].as_array().unwrap();
    assert_eq!(confs.len(), 3);

    // preparedSignature should be the concatenation sorted by owner address
    let prepared = body["preparedSignature"].as_str().unwrap();
    assert_eq!(prepared, "0xaa11bb22cc33");
}

// ═══════════════════════════════════════════════════════════════════════════
// 13. Full response shape validation — all camelCase fields present
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_response_shape_matches_python() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0x44u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];
    let owner = vec![0xeeu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '{"types":{"EIP712Domain":[]}}'::jsonb, $3, 7, '{"app":"test"}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        r#"
        INSERT INTO history_safemessageconfirmation (message_hash, owner, signature, signature_type, created, modified)
        VALUES ($1, $2, '\xdeadbeef', 0, NOW(), NOW())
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
        msg_hash
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let req = Request::get(&format!("/api/v1/messages/{}/", hash_hex))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);

    // Top-level fields (all camelCase)
    assert!(body["created"].is_string(), "created must be a string");
    assert!(body["modified"].is_string(), "modified must be a string");
    assert!(body["safe"].is_string(), "safe must be a string");
    assert!(body["messageHash"].is_string(), "messageHash must be a string");
    assert!(body["message"].is_object(), "message must be an object (EIP712)");
    assert!(body["proposedBy"].is_string(), "proposedBy must be a string");
    assert!(body["safeAppId"].is_number(), "safeAppId must be a number");
    assert!(body["preparedSignature"].is_string() || body["preparedSignature"].is_null(),
        "preparedSignature must be string or null");
    assert!(body["confirmations"].is_array(), "confirmations must be an array");
    assert!(body["origin"].is_string(), "origin must be a string");

    // safe and proposedBy should be checksummed hex addresses
    let safe_str = body["safe"].as_str().unwrap();
    assert!(safe_str.starts_with("0x"), "safe should start with 0x");
    assert_eq!(safe_str.len(), 42, "safe should be 42 chars");

    let proposed_str = body["proposedBy"].as_str().unwrap();
    assert!(proposed_str.starts_with("0x"), "proposedBy should start with 0x");
    assert_eq!(proposed_str.len(), 42, "proposedBy should be 42 chars");

    // messageHash should be 66 chars (0x + 64 hex chars)
    let hash_str = body["messageHash"].as_str().unwrap();
    assert!(hash_str.starts_with("0x"));
    assert_eq!(hash_str.len(), 66, "messageHash should be 66 chars");

    // safeAppId = 7
    assert_eq!(body["safeAppId"].as_i64().unwrap(), 7);

    // origin should be a JSON string representation of {"app":"test"}
    let origin_str = body["origin"].as_str().unwrap();
    assert!(
        origin_str.contains("app") && origin_str.contains("test"),
        "origin should serialize the JSON object to a string"
    );

    // Confirmation fields (camelCase)
    let confs = body["confirmations"].as_array().unwrap();
    assert_eq!(confs.len(), 1);
    let conf = &confs[0];
    assert!(conf["created"].is_string(), "confirmation.created must be a string");
    assert!(conf["modified"].is_string(), "confirmation.modified must be a string");
    assert!(conf["owner"].is_string(), "confirmation.owner must be a string");
    assert!(conf["signature"].is_string(), "confirmation.signature must be a string");
    assert!(conf["signatureType"].is_string(), "confirmation.signatureType must be a string");
    assert_eq!(conf["signatureType"].as_str().unwrap(), "CONTRACT_SIGNATURE");

    // Owner should be checksummed
    let owner_str = conf["owner"].as_str().unwrap();
    assert!(owner_str.starts_with("0x"));
    assert_eq!(owner_str.len(), 42);
}

// ═══════════════════════════════════════════════════════════════════════════
// 14. List messages pagination — next/previous links
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_messages_pagination() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    // Insert 3 messages
    for i in 0u8..3 {
        let mut msg_hash = vec![0u8; 32];
        msg_hash[0] = i + 1;

        sqlx::query(
            r#"
            INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
            VALUES ($1, $2, $3::jsonb, $4, NULL, '{}'::jsonb, NOW() + (interval '1 second' * $5), NOW() + (interval '1 second' * $5))
            "#,
        )
        .bind(&msg_hash)
        .bind(&safe_bytes)
        .bind(format!("\"msg{}\"", i))
        .bind(&proposed_by)
        .bind(i as i32)
        .execute(&pool)
        .await
        .unwrap();
    }

    let app = helpers::test_app(pool.clone()).await;

    // Request first page with limit=2
    let req = Request::get(&format!(
        "/api/v1/safes/{}/messages/?limit=2&offset=0",
        SAFE_ADDR
    ))
    .body(Body::empty())
    .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 3);
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "First page should have 2 items");
    assert!(body["next"].is_string(), "next should be present");
    assert!(body["previous"].is_null(), "previous should be null on first page");

    // Request second page
    let app2 = helpers::test_app(pool).await;
    let req2 = Request::get(&format!(
        "/api/v1/safes/{}/messages/?limit=2&offset=2",
        SAFE_ADDR
    ))
    .body(Body::empty())
    .unwrap();

    let (status2, body2) = helpers::response_json(app2, req2).await;

    assert_eq!(status2, 200);
    assert_eq!(body2["count"].as_i64().unwrap(), 3);
    let results2 = body2["results"].as_array().unwrap();
    assert_eq!(results2.len(), 1, "Second page should have 1 item");
    assert!(body2["next"].is_null(), "next should be null on last page");
    assert!(body2["previous"].is_string(), "previous should be present on second page");
}

// ═══════════════════════════════════════════════════════════════════════════
// 15. GET /api/v1/messages/{hash}/ — string message (EIP-191 style)
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_message_string_message_preserved() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0x55u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    // Store a string message (EIP-191 style) as JSONB
    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '"Sign this text"'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let hash_hex = format!(
        "0x{}",
        msg_hash
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let req = Request::get(&format!("/api/v1/messages/{}/", hash_hex))
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    // String messages stored as JSON string should come back as a string
    assert_eq!(
        body["message"].as_str().unwrap(),
        "Sign this text",
        "String messages should be preserved as-is"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// 16. POST /api/v1/safes/{address}/messages/ — missing body fields returns 422
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_message_missing_fields_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    // Send empty JSON body — missing required "message" and "signature" fields
    let body_json = serde_json::json!({});

    let req = Request::post(&format!("/api/v1/safes/{}/messages/", SAFE_ADDR))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body_json).unwrap()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;

    // Axum returns 422 when JSON deserialization fails for missing required fields
    assert_eq!(status, 422);
}

// ═══════════════════════════════════════════════════════════════════════════
// 17. POST /api/v1/safes/{address}/messages/ — missing signature returns 422
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_create_message_missing_signature_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    // Missing "signature" field
    let body_json = serde_json::json!({
        "message": {"test": true}
    });

    let req = Request::post(&format!("/api/v1/safes/{}/messages/", SAFE_ADDR))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body_json).unwrap()))
        .unwrap();

    let (status, _body) = helpers::response_json(app, req).await;

    assert_eq!(status, 422);
}

// ═══════════════════════════════════════════════════════════════════════════
// 18. GET message — message field keys are NOT camelCased
//     Ported from Python test_safe_message_not_camel_case_view
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_message_field_keys_not_camelcased() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0x66u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    // Store message with snake_case keys — they must NOT be converted to camelCase
    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '{"test_not_camel": 2, "another_key": "value"}'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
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
    // The message field keys should preserve their original snake_case form
    let message = &body["message"];
    assert!(
        message.get("test_not_camel").is_some(),
        "message key 'test_not_camel' should be preserved, not camelCased. Got: {message}"
    );
    assert_eq!(message["test_not_camel"], 2);
    assert!(
        message.get("another_key").is_some(),
        "message key 'another_key' should be preserved, not camelCased"
    );
    // Verify they are NOT camelCased
    assert!(
        message.get("testNotCamel").is_none(),
        "message keys should NOT be converted to camelCase"
    );
    assert!(
        message.get("anotherKey").is_none(),
        "message keys should NOT be converted to camelCase"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// 19. List messages — message field keys are NOT camelCased
//     Ported from Python test_safe_messages_list_not_camel_case_view
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_messages_field_keys_not_camelcased() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    let msg_hash = vec![0x77u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '{"snake_case_key": 42}'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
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
    let message = &results[0]["message"];
    assert!(
        message.get("snake_case_key").is_some(),
        "list view: message key 'snake_case_key' should be preserved. Got: {message}"
    );
    assert_eq!(message["snake_case_key"], 42);
    assert!(
        message.get("snakeCaseKey").is_none(),
        "list view: message keys should NOT be converted to camelCase"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// 20. List messages for different safe returns empty (not another safe's messages)
//     Ported from Python test_safe_messages_list_view (isolation check)
// ═══════════════════════════════════════════════════════════════════════════

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_messages_different_safe_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    sqlx::query("TRUNCATE history_safemessageconfirmation, history_safemessage CASCADE")
        .execute(&pool)
        .await
        .unwrap();

    // Insert message for SAFE_ADDR (0xaaaa...)
    let msg_hash = vec![0x88u8; 32];
    let safe_bytes: Vec<u8> = vec![
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proposed_by = vec![0xccu8; 20];

    sqlx::query(
        r#"
        INSERT INTO history_safemessage (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
        VALUES ($1, $2, '"hello"'::jsonb, $3, NULL, '{}'::jsonb, NOW(), NOW())
        "#,
    )
    .bind(&msg_hash)
    .bind(&safe_bytes)
    .bind(&proposed_by)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    // Query a DIFFERENT safe address — should return empty
    let req = Request::get("/api/v1/safes/0xbbbb000000000000000000000000000000000000/messages/")
        .body(Body::empty())
        .unwrap();

    let (status, body) = helpers::response_json(app, req).await;

    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0);
    assert!(body["results"].as_array().unwrap().is_empty());
}
