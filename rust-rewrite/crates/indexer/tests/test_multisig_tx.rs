/// Integration test: verifies that TxProcessorService creates MultisigTransaction
/// rows when processing execTransaction decoded events.
///
/// Requires running PostgreSQL on localhost:5435 with safe_tx_test database.
/// Run with: DATABASE_URL=postgres://postgres:postgres@localhost:5435/safe_tx_test CHAIN_ID=146 cargo test -p indexer --test test_multisig_tx -- --include-ignored

#[tokio::test]
#[ignore = "requires PostgreSQL with pre-seeded history_internaltxdecoded data for a specific Safe"]
async fn process_for_safe_creates_multisig_transactions() {
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5435/safe_tx_test".into());
    let chain_id = std::env::var("CHAIN_ID").unwrap_or_else(|_| "146".into());

    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("Failed to connect to test database");

    // Use a Safe that has pending decoded events
    let safe_addr = hex_to_bytes("adb5a1518713095c39dbca08da6656af7249dd20");

    // Reset decoded events for this Safe so TxProcessor re-processes them
    sqlx::query("UPDATE history_internaltxdecoded SET processed = false WHERE safe_address = $1")
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();
    // Delete existing state so processor re-derives from scratch
    sqlx::query("DELETE FROM history_safestatus WHERE address = $1")
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM history_safelaststatus WHERE address = $1")
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();
    // Delete any existing multisig txs/confirmations for this safe
    sqlx::query(
        "DELETE FROM history_multisigconfirmation WHERE multisig_transaction_hash IN (SELECT safe_tx_hash FROM history_multisigtransaction WHERE safe = $1)"
    )
    .bind(&safe_addr)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM history_multisigtransaction WHERE safe = $1")
        .bind(&safe_addr)
        .execute(&pool)
        .await
        .unwrap();

    // Count pending decoded events
    let (pending_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_internaltxdecoded WHERE safe_address = $1 AND processed = false",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();

    println!("Pending decoded events: {pending_count}");
    assert!(pending_count > 0, "Need pending decoded events to test");

    // Count multisig txs before
    let (before_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_multisigtransaction WHERE safe = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();

    println!("MultisigTransaction rows before: {before_count}");

    // Run the TxProcessor
    let processor = indexer::tx_processor::TxProcessorService {
        pool: pool.clone(),
        event_publisher: None,
        chain_id,
    };

    let processed = processor.process_for_safe(&safe_addr).await.unwrap();
    println!("Processed: {processed}");

    // Count multisig txs after
    let (after_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_multisigtransaction WHERE safe = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();

    println!("MultisigTransaction rows after: {after_count}");
    assert!(
        after_count > before_count,
        "Expected MultisigTransaction rows to increase (before={before_count}, after={after_count})"
    );

    // Count confirmations
    let (confirm_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_multisigconfirmation mc JOIN history_multisigtransaction mt ON mc.multisig_transaction_hash = mt.safe_tx_hash WHERE mt.safe = $1",
    )
    .bind(&safe_addr)
    .fetch_one(&pool)
    .await
    .unwrap();

    println!("MultisigConfirmation rows: {confirm_count}");
    assert!(
        confirm_count > 0,
        "Expected MultisigConfirmation rows to be created"
    );

    // Verify a sample MultisigTransaction has expected fields
    let sample: Option<(Vec<u8>, i16, bool, Option<bool>)> = sqlx::query_as(
        r#"SELECT safe_tx_hash, operation, trusted, failed FROM history_multisigtransaction WHERE safe = $1 LIMIT 1"#,
    )
    .bind(&safe_addr)
    .fetch_optional(&pool)
    .await
    .unwrap();

    if let Some((hash, _op, trusted, failed)) = sample {
        assert_eq!(hash.len(), 32, "safe_tx_hash should be 32 bytes");
        assert!(trusted, "trusted should be true");
        assert_eq!(failed, Some(false), "failed should be false for L2 events");
    }
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}
