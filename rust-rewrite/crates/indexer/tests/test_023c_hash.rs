/// Debug test: trace safeTxHash computation for Safe 0x023c5829...
/// Run with: DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test CHAIN_ID=146 \
///   cargo test -p indexer --test test_023c_hash -- --include-ignored --nocapture

#[tokio::test]
#[ignore]
async fn debug_023c_hash() {
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5433/safe_tx_test".into());
    let chain_id = std::env::var("CHAIN_ID").unwrap_or_else(|_| "146".into());

    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("Failed to connect");

    let safe_addr = hex_to_bytes("023c5829e59525a4744ab55f975cfc2747c8106f");

    // Clean up
    sqlx::query("DELETE FROM history_multisigconfirmation WHERE multisig_transaction_hash IN (SELECT safe_tx_hash FROM history_multisigtransaction WHERE safe = $1)")
        .bind(&safe_addr).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_multisigtransaction WHERE safe = $1")
        .bind(&safe_addr).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_safestatus WHERE address = $1")
        .bind(&safe_addr).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_safelaststatus WHERE address = $1")
        .bind(&safe_addr).execute(&pool).await.unwrap();
    sqlx::query("UPDATE history_internaltxdecoded SET processed = false WHERE safe_address = $1")
        .bind(&safe_addr).execute(&pool).await.unwrap();

    let processor = indexer::tx_processor::TxProcessorService {
        pool: pool.clone(),
        event_publisher: None,
        chain_id,
    };

    let processed = processor.process_for_safe(&safe_addr).await.unwrap();
    println!("Processed: {processed}");

    // Check nonce=0 hash
    let rows: Vec<(Vec<u8>, sqlx::types::BigDecimal)> = sqlx::query_as(
        "SELECT safe_tx_hash, nonce FROM history_multisigtransaction WHERE safe = $1 ORDER BY nonce"
    ).bind(&safe_addr).fetch_all(&pool).await.unwrap();

    for (hash, nonce) in &rows {
        println!("nonce={} safe_tx_hash=0x{}", nonce, hash.iter().map(|b| format!("{b:02x}")).collect::<String>());
    }

    // Check against Python's known hash for nonce=0
    let expected_nonce0 = hex_to_bytes("115b266eaf2f74cf451fdef67c1a5531b17ee9fc0474a7ea04f84032399c0b08");
    let actual_nonce0 = &rows[0].0;
    assert_eq!(actual_nonce0, &expected_nonce0, 
        "nonce=0 hash mismatch: got 0x{}, expected 0x115b26...",
        actual_nonce0.iter().map(|b| format!("{b:02x}")).collect::<String>());
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}
