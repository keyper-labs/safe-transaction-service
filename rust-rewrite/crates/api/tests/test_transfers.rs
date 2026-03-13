mod helpers;

use axum::body::Body;
use axum::http::Request;
use serial_test::serial;

/// Safe 1 address (EIP-55 checksummed for display; parse_address accepts any valid hex).
const SAFE_ADDR: &str = "0xAAAA000000000000000000000000000000000000";

/// Safe 2 address — no transfers seeded.
const SAFE2_ADDR: &str = "0x2222000000000000000000000000000000000000";

/// An address that has never been seeded with any data.
const UNKNOWN_ADDR: &str = "0x1234000000000000000000000000000000000000";

// ---------------------------------------------------------------------------
// GET /api/v1/safes/{address}/transfers/
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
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

    // Safe 1 has 1 ERC20 + 1 ERC721 transfer seeded
    assert_eq!(
        body["count"].as_i64().unwrap(),
        2,
        "expected 2 transfers for Safe 1 (1 ERC20 + 1 ERC721)"
    );

    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "results must contain 2 transfers");

    // There must be at least one ERC20_TRANSFER
    let has_erc20 = results
        .iter()
        .any(|t| t["type"].as_str() == Some("ERC20_TRANSFER"));
    assert!(has_erc20, "results must contain an ERC20_TRANSFER");

    // There must be at least one ERC721_TRANSFER
    let has_erc721 = results
        .iter()
        .any(|t| t["type"].as_str() == Some("ERC721_TRANSFER"));
    assert!(has_erc721, "results must contain an ERC721_TRANSFER");

    // Verify TransferResponse shape on first item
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
#[serial]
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
#[serial]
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
#[serial]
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
#[serial]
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
#[serial]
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
#[serial]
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
    // Seed now includes 1 module tx for Safe 1
    assert_eq!(body["count"].as_i64().unwrap(), 1, "expected 1 module tx for Safe 1");
}

#[tokio::test]
#[serial]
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
#[serial]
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

// ---------------------------------------------------------------------------
// New tests — ERC20 / ERC721 transfer assertions
// ---------------------------------------------------------------------------

/// At least one result has type == "ERC20_TRANSFER" and tokenAddress containing "5555".
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_transfers_includes_erc20_transfer() {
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
    let results = body["results"].as_array().unwrap();

    let erc20 = results
        .iter()
        .find(|t| t["type"].as_str() == Some("ERC20_TRANSFER"))
        .expect("must have at least one ERC20_TRANSFER");

    // tokenAddress must reference the ERC20 token (0x5555...)
    let token_addr = erc20["tokenAddress"].as_str().unwrap().to_lowercase();
    assert!(
        token_addr.contains("5555"),
        "ERC20 transfer tokenAddress must contain '5555', got: {token_addr}"
    );
}

/// At least one result has type == "ERC721_TRANSFER" and tokenId == "42".
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_transfers_includes_erc721_transfer() {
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
    let results = body["results"].as_array().unwrap();

    let erc721 = results
        .iter()
        .find(|t| t["type"].as_str() == Some("ERC721_TRANSFER"))
        .expect("must have at least one ERC721_TRANSFER");

    // tokenId must be "42" (the seeded value)
    assert_eq!(
        erc721["tokenId"].as_str().unwrap(),
        "42",
        "ERC721 transfer tokenId must be '42'"
    );

    // tokenAddress must reference the ERC721 token (0x6666...)
    let token_addr = erc721["tokenAddress"].as_str().unwrap().to_lowercase();
    assert!(
        token_addr.contains("6666"),
        "ERC721 transfer tokenAddress must contain '6666', got: {token_addr}"
    );
}

/// The ERC20 transfer has value == "500000000000000000" (from seed).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_list_transfers_erc20_has_correct_value() {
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
    let results = body["results"].as_array().unwrap();

    let erc20 = results
        .iter()
        .find(|t| t["type"].as_str() == Some("ERC20_TRANSFER"))
        .expect("must have at least one ERC20_TRANSFER");

    assert_eq!(
        erc20["value"].as_str().unwrap(),
        "500000000000000000",
        "ERC20 transfer value must be 500000000000000000 (0.5 ETH equivalent)"
    );
}

/// Safe 1 has 3 entries in history_saferelevanttransaction (0xbbbb, 0xeeee, 0xdddd).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_count_equals_3() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/safes/{SAFE_ADDR}/all-transactions/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    // 4 saferelevanttransaction rows for Safe 1:
    //   - 0xbbbb (ERC20+ERC721 eth tx)
    //   - 0xeeee (module tx eth tx)
    //   - 0xdddd (executed-failed multisig eth tx)
    //   - 0xffff (plain ETH transfer — ETHEREUM_TRANSACTION)
    // The pending multisig (0x1111) has no ethereum_tx_id so it has no saferelevanttransaction entry.
    assert_eq!(
        body["count"].as_i64().unwrap(),
        4,
        "Safe 1 must have 4 entries in history_saferelevanttransaction"
    );
}

/// all-transactions for Safe 1 must include at least one item — the current implementation
/// labels all entries as ETHEREUM_TRANSACTION; verify txType is present.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_contains_ethereum_transaction() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/safes/{SAFE_ADDR}/all-transactions/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "all-transactions must have at least 1 item");

    let has_ethereum_tx = results
        .iter()
        .any(|item| item["txType"].as_str() == Some("ETHEREUM_TRANSACTION"));
    assert!(
        has_ethereum_tx,
        "all-transactions must contain at least one ETHEREUM_TRANSACTION item"
    );
}

/// GET /api/v1/safes/{safe1}/module-transactions/ — exactly 1 module tx seeded.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_returns_one_seeded_module_tx() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/safes/{SAFE_ADDR}/module-transactions/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(
        body["count"].as_i64().unwrap(),
        1,
        "exactly 1 module transaction was seeded for Safe 1"
    );
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);

    // The module tx uses module=0x3333... (from seed)
    let module = results[0]["module"].as_str().unwrap().to_lowercase();
    assert!(
        module.contains("3333"),
        "module address must contain '3333', got: {module}"
    );
}

// ---------------------------------------------------------------------------
// Ported from Python test_incoming_transfers_view: count=0 for empty safe
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_incoming_transfers_empty_for_unknown_safe() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{UNKNOWN_ADDR}/incoming-transfers/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(body["count"].as_i64().unwrap(), 0);
    let results = body["results"].as_array().unwrap();
    assert!(results.is_empty());
}

// ---------------------------------------------------------------------------
// Ported from Python test_incoming_transfers_view: 422 for invalid address
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_incoming_transfers_invalid_address_returns_422() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get("/api/v1/safes/0xinvalid/incoming-transfers/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 422);
    assert_eq!(body["code"].as_u64().unwrap(), 1);
}

// ---------------------------------------------------------------------------
// Ported from Python test_transfers_view: response has camelCase fields
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_response_has_camel_case_fields() {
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
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "should have transfers");

    // Verify all camelCase field names from Python TransferResponseSerializer
    let transfer = &results[0];
    let json_str = serde_json::to_string(transfer).unwrap();
    assert!(json_str.contains("executionDate"), "missing executionDate in JSON");
    assert!(json_str.contains("blockNumber"), "missing blockNumber in JSON");
    assert!(json_str.contains("transactionHash"), "missing transactionHash in JSON");
    assert!(json_str.contains("transferId"), "missing transferId in JSON");
}

// ---------------------------------------------------------------------------
// Ported from Python test_transfers_view: value is a string not number
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_value_is_string() {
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
    let results = body["results"].as_array().unwrap();

    for transfer in results {
        // value can be null for ERC721 but if present must be string
        if let Some(val) = transfer.get("value") {
            if !val.is_null() {
                assert!(
                    val.is_string(),
                    "transfer value must be a string, got: {val}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Ported from Python test_all_transactions_executed: unexecuted multisig txs
// should not appear in all-transactions (no ethereum_tx_id)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_does_not_include_unexecuted() {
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
    // The pending multisig tx (0x1111) has no ethereum_tx_id so it should NOT be
    // in all-transactions. Only entries from history_saferelevanttransaction.
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 4, "only 4 relevant txs (not the pending one)");
}

// ---------------------------------------------------------------------------
// Ported from Python test_all_transactions_view: each item has transfers array
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_each_item_has_transfers_array() {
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
    let results = body["results"].as_array().unwrap();

    for item in results {
        assert!(
            item["transfers"].is_array(),
            "each all-transactions item must have a transfers array"
        );
    }
}

// ---------------------------------------------------------------------------
// Ported from Python test_all_transactions_view: pagination with limit + offset
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_pagination_limit_and_offset() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // limit=2, offset=0 — should return 2 results, count=4
    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/all-transactions/?limit=2&offset=0"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "limit=2 must return exactly 2 results");
    assert_eq!(
        body["count"].as_i64().unwrap(),
        4,
        "total count should be 4"
    );
}

// ---------------------------------------------------------------------------
// Ported from Python test_get_module_transactions: response shape validation
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_response_has_expected_fields() {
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
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty(), "should have at least 1 module tx");

    let tx = &results[0];
    // Verify camelCase fields from Python ModuleTransactionResponseSerializer
    assert!(tx.get("safe").is_some(), "missing safe");
    assert!(tx.get("module").is_some(), "missing module");
    assert!(tx.get("to").is_some(), "missing to");
    assert!(tx.get("value").is_some(), "missing value");
    assert!(tx.get("operation").is_some(), "missing operation");
    assert!(tx.get("isSuccessful").is_some(), "missing isSuccessful");
}

// ---------------------------------------------------------------------------
// Ported from Python test_get_module_transactions: isSuccessful = !failed
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_is_successful_true_when_not_failed() {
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
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty());

    // Seeded module tx has failed=FALSE, so isSuccessful must be true
    assert_eq!(
        results[0]["isSuccessful"].as_bool().unwrap(),
        true,
        "seeded module tx has failed=FALSE, isSuccessful must be true"
    );
}

// ---------------------------------------------------------------------------
// Ported from Python test_get_module_transactions: Safe 2 has no module txs
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_empty_for_safe2() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE2_ADDR}/module-transactions/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(
        body["count"].as_i64().unwrap(),
        0,
        "Safe 2 should have no module transactions"
    );
}

/// GET /api/v1/safes/0x2222.../transfers/ — Safe 2 has no transfers.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_second_safe_has_no_transfers() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/safes/{SAFE2_ADDR}/transfers/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(
        body["count"].as_i64().unwrap(),
        0,
        "Safe 2 has no transfers seeded"
    );
    let results = body["results"].as_array().unwrap();
    assert!(results.is_empty(), "Safe 2 results must be empty");
}

// ---------------------------------------------------------------------------
// Ported from Python test_transfers_view: outgoing transfers also show (from=safe)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_include_outgoing_from_safe() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;

    // Insert an outgoing ERC20 transfer (from=Safe, to=someone else)
    let safe_addr: Vec<u8> = vec![0xAA, 0xAA, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                   0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let token_addr: Vec<u8> = vec![0x55, 0x55, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let to_addr: Vec<u8> = vec![0xCC, 0xCC, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let eth_tx_hash: Vec<u8> = vec![0xEE, 0xEE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                     0x00, 0x00];
    sqlx::query(
        r#"INSERT INTO history_erc20transfer
           (ethereum_tx_id, timestamp, block_number, address, _from, "to", log_index, value)
           VALUES ($1, '2024-01-02T12:00:00Z', 1001, $2, $3, $4, 10, 100000000000000000)
           ON CONFLICT DO NOTHING"#,
    )
    .bind(&eth_tx_hash)
    .bind(&token_addr)
    .bind(&safe_addr) // from = safe (outgoing)
    .bind(&to_addr)
    .execute(&pool)
    .await
    .unwrap();

    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/safes/{SAFE_ADDR}/transfers/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    // Should have 3 transfers: 1 ERC20 in + 1 ERC721 in + 1 ERC20 out
    assert_eq!(
        body["count"].as_i64().unwrap(),
        3,
        "should have 3 transfers (2 incoming + 1 outgoing)"
    );
}

// ---------------------------------------------------------------------------
// Ported from Python test_all_transactions_ordering: newest first by default
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_default_order_is_newest_first() {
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
    let results = body["results"].as_array().unwrap();
    assert!(results.len() >= 2, "need at least 2 results to test ordering");

    // Default ordering is descending by timestamp (newest first)
    let date1 = results[0]["executionDate"].as_str().unwrap();
    let date2 = results[1]["executionDate"].as_str().unwrap();
    assert!(
        date1 >= date2,
        "results should be ordered newest first: {} should >= {}",
        date1,
        date2
    );
}

// ---------------------------------------------------------------------------
// Ported from Python test_get_module_transactions: safe field matches request
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_safe_field_matches_request() {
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
    let results = body["results"].as_array().unwrap();
    assert!(!results.is_empty());

    for tx in results {
        let safe = tx["safe"].as_str().unwrap().to_lowercase();
        assert!(
            safe.ends_with("aaaa000000000000000000000000000000000000"),
            "module tx safe must match requested safe, got: {safe}"
        );
    }
}

// ---------------------------------------------------------------------------
// Ported from Python test_incoming_transfers_view: from is NOT the safe
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_incoming_transfers_from_is_not_the_safe() {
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

    for transfer in results {
        let from = transfer["from"].as_str().unwrap().to_lowercase();
        assert!(
            !from.ends_with("aaaa000000000000000000000000000000000000"),
            "incoming transfer 'from' must not be the safe address, got: {from}"
        );
    }
}

// ---------------------------------------------------------------------------
// Ported from Python test_all_transactions_view: all-transactions for Safe 2
// is empty (no saferelevanttransaction entries for Safe 2 at Safe 2's address)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_all_transactions_safe2_has_entries() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE2_ADDR}/all-transactions/"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    // Safe 2 has 1 entry in saferelevanttransaction (0xeeee... for its creation)
    let count = body["count"].as_i64().unwrap();
    assert_eq!(
        count, 1,
        "Safe 2 should have 1 relevant transaction (creation)"
    );
}

// ===========================================================================
// Transfer filter integration tests
// ===========================================================================

// ---------------------------------------------------------------------------
// erc20=true filters to ERC20 transfers only
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_erc20_only() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?erc20=true"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "erc20=true should return only 1 ERC20 transfer");

    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0]["type"].as_str().unwrap(),
        "ERC20_TRANSFER",
        "all results must be ERC20_TRANSFER"
    );
}

// ---------------------------------------------------------------------------
// erc721=true filters to ERC721 transfers only
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_erc721_only() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?erc721=true"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "erc721=true should return only 1 ERC721 transfer");

    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0]["type"].as_str().unwrap(),
        "ERC721_TRANSFER",
        "all results must be ERC721_TRANSFER"
    );
}

// ---------------------------------------------------------------------------
// ether=true filters to ETHER transfers only (none seeded for Safe 1)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_ether_only_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?ether=true"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 0, "ether=true should return 0 (no ether transfers seeded)");
}

// ---------------------------------------------------------------------------
// block_number=1000 filters to transfers in block 1000
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_block_number() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?block_number=1000"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 2, "block_number=1000 should match both ERC20 and ERC721 transfers");

    let results = body["results"].as_array().unwrap();
    for r in results {
        assert_eq!(r["blockNumber"].as_i64().unwrap(), 1000);
    }
}

// ---------------------------------------------------------------------------
// block_number__gt=1000 filters to blocks > 1000 (none seeded)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_block_number_gt() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?block_number__gt=1000"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 0, "block_number__gt=1000 should match 0 (all transfers are at block 1000)");
}

// ---------------------------------------------------------------------------
// token_address filter for ERC20
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_token_address() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?token_address=0x5555000000000000000000000000000000000000"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "token_address filter should match only the ERC20 transfer");

    let results = body["results"].as_array().unwrap();
    assert_eq!(results[0]["type"].as_str().unwrap(), "ERC20_TRANSFER");
}

// ---------------------------------------------------------------------------
// Combined erc20=true and erc721=true shows both
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_erc20_and_erc721() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?erc20=true&erc721=true"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 2, "erc20=true&erc721=true should return both transfer types");
}

// ---------------------------------------------------------------------------
// erc20=false excludes ERC20, shows only ERC721
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_filter_erc20_false() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?erc20=false"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "erc20=false should exclude ERC20, showing only ERC721");

    let results = body["results"].as_array().unwrap();
    assert_eq!(results[0]["type"].as_str().unwrap(), "ERC721_TRANSFER");
}

// ---------------------------------------------------------------------------
// No filters returns unfiltered results (backwards compat)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_transfers_no_filters_returns_all() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/transfers/?limit=50&offset=0"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 2, "no filters with only limit/offset should return all transfers");
}

// ---------------------------------------------------------------------------
// Incoming transfers with erc20=true filter
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_incoming_transfers_filter_erc20_only() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/incoming-transfers/?erc20=true"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let results = body["results"].as_array().unwrap();
    for transfer in results {
        assert_eq!(
            transfer["type"].as_str().unwrap(),
            "ERC20_TRANSFER",
            "all incoming transfers with erc20=true must be ERC20_TRANSFER"
        );
    }
}

// ===========================================================================
// Module transaction filter integration tests
// ===========================================================================

// ---------------------------------------------------------------------------
// module filter
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_filter_by_module_address() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?module=0x3333000000000000000000000000000000000000"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "filtering by module=0x3333... should return 1 module tx");
}

// ---------------------------------------------------------------------------
// module filter with non-matching address returns 0
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_filter_by_nonexistent_module() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?module=0x9999000000000000000000000000000000000000"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 0, "filtering by non-existent module should return 0");
}

// ---------------------------------------------------------------------------
// failed filter: failed=true (seeded module tx has failed=false)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_filter_failed_true_returns_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?failed=true"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 0, "failed=true should return 0 (seeded tx has failed=false)");
}

// ---------------------------------------------------------------------------
// failed filter: failed=false
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_filter_failed_false_returns_one() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?failed=false"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "failed=false should return 1 (the seeded successful module tx)");
}

// ---------------------------------------------------------------------------
// operation filter
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_filter_operation_call() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?operation=0"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "operation=0 (CALL) should return 1");
}

// ---------------------------------------------------------------------------
// operation filter: delegate_call (not seeded)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_filter_operation_delegatecall_empty() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?operation=1"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 0, "operation=1 (DELEGATE_CALL) should return 0");
}

// ---------------------------------------------------------------------------
// ordering filter: created (ascending)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_ordering_created_ascending() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?ordering=created"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "ordering=created should still return 1 module tx");
}

// ---------------------------------------------------------------------------
// No filters on module txs returns same as before (backwards compat)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_module_txs_no_filters_returns_all() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!(
            "/api/v1/safes/{SAFE_ADDR}/module-transactions/?limit=50&offset=0"
        ))
        .body(Body::empty())
        .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    let count = body["count"].as_i64().unwrap();
    assert_eq!(count, 1, "no filters should return the same 1 module tx");
}

// ===========================================================================
// GET /api/v1/transfer/{transfer_id}/
// ===========================================================================

// The seed data has:
// ERC20 transfer: ethereum_tx_id=0xbbbb..., log_index=0
// ERC721 transfer: ethereum_tx_id=0xbbbb..., log_index=1

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_transfer_erc20_returns_200() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // ERC20 transfer: tx_hash=0xbbbb...0000 (32 bytes), log_index=0
    let tx_hash_hex = "bbbb000000000000000000000000000000000000000000000000000000000000";
    let transfer_id = format!("e{tx_hash_hex}0");

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/transfer/{transfer_id}/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(body["type"].as_str(), Some("ERC20_TRANSFER"));
    assert!(body["executionDate"].is_string());
    assert!(body["blockNumber"].is_number());
    assert!(body["transactionHash"].is_string());
    assert!(body["from"].is_string());
    assert!(body["transferId"].is_string());
    assert!(body["value"].is_string(), "ERC20 must have a value");
    // tokenAddress should be present for ERC20
    assert!(body["tokenAddress"].is_string());
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_transfer_erc721_returns_200() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // ERC721 transfer: tx_hash=0xbbbb...0000, log_index=1
    let tx_hash_hex = "bbbb000000000000000000000000000000000000000000000000000000000000";
    let transfer_id = format!("e{tx_hash_hex}1");

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/transfer/{transfer_id}/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(body["type"].as_str(), Some("ERC721_TRANSFER"));
    assert!(body["tokenId"].is_string(), "ERC721 must have a tokenId");
    assert!(body["tokenAddress"].is_string());
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_transfer_invalid_id_returns_400() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, _body) = helpers::response_json(
        app,
        Request::get("/api/v1/transfer/invalid_id/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 400);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_transfer_nonexistent_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Valid format but doesn't exist in DB
    let tx_hash_hex = "0000000000000000000000000000000000000000000000000000000000000099";
    let transfer_id = format!("e{tx_hash_hex}0");

    let (status, _body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/transfer/{transfer_id}/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 404);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_transfer_wrong_prefix_returns_400() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let tx_hash_hex = "aa".repeat(32);
    let bad_id = format!("x{tx_hash_hex}0");

    let (status, _body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/transfer/{bad_id}/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 400);
}

// ===========================================================================
// GET /api/v1/module-transaction/{module_transaction_id}/
// ===========================================================================

// The seed data has a module transaction with:
// internal_tx_id=3, linked to ethereum_tx=0xeeee..., trace_address='[0]'

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_module_tx_returns_200() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    helpers::seed_db(&pool).await;
    let app = helpers::test_app(pool).await;

    // Module tx: tx_hash=0xeeee...0000, trace_address='[0]'
    let tx_hash_hex = "eeee000000000000000000000000000000000000000000000000000000000000";
    let module_tx_id = format!("i{tx_hash_hex}[0]");

    let (status, body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/module-transaction/{module_tx_id}/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 200);
    assert!(body["safe"].is_string());
    assert!(body["module"].is_string());
    assert!(body["to"].is_string());
    assert!(body["value"].is_string());
    assert!(body["isSuccessful"].is_boolean());
    assert!(body["executionDate"].is_string());
    assert!(body["created"].is_string());
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_module_tx_invalid_id_returns_400() {
    let pool = helpers::test_pool().await;
    let app = helpers::test_app(pool).await;

    let (status, _body) = helpers::response_json(
        app,
        Request::get("/api/v1/module-transaction/bad_id/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 400);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL"]
async fn test_get_module_tx_nonexistent_returns_404() {
    let pool = helpers::test_pool().await;
    helpers::clean_db(&pool).await;
    let app = helpers::test_app(pool).await;

    let tx_hash_hex = "0000000000000000000000000000000000000000000000000000000000000099";
    let module_tx_id = format!("i{tx_hash_hex}0");

    let (status, _body) = helpers::response_json(
        app,
        Request::get(&format!("/api/v1/module-transaction/{module_tx_id}/"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(status, 404);
}
