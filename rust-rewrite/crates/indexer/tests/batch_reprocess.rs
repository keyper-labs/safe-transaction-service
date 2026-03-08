/// Batch re-processing: processes all pending decoded events to create MultisigTransaction rows.
///
/// Run with:
/// DATABASE_URL=postgres://postgres:postgres@localhost:5433/safe_tx_test CHAIN_ID=146 \
///   cargo test -p indexer --test batch_reprocess -- --include-ignored --nocapture

#[tokio::test]
#[ignore]
async fn reprocess_all_decoded_events() {
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5433/safe_tx_test".into());
    let chain_id = std::env::var("CHAIN_ID").unwrap_or_else(|_| "146".into());

    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("Failed to connect to test database");

    let processor = indexer::tx_processor::TxProcessorService {
        pool: pool.clone(),
        event_publisher: None,
        chain_id,
    };

    // Full reset: mark all decoded events as unprocessed and clear derived state
    sqlx::query("UPDATE history_internaltxdecoded SET processed = false")
        .execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_safestatus")
        .execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_safelaststatus")
        .execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_multisigconfirmation")
        .execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM history_multisigtransaction")
        .execute(&pool).await.unwrap();

    // Fetch all distinct Safe addresses with pending decoded events
    let pending_safes: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT DISTINCT safe_address FROM history_internaltxdecoded WHERE processed = false ORDER BY safe_address",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    println!("Processing {} Safes...", pending_safes.len());

    let mut total_processed = 0usize;
    let mut errors = 0usize;
    for (i, safe_addr) in pending_safes.iter().enumerate() {
        match processor.process_for_safe(safe_addr).await {
            Ok(n) => total_processed += n,
            Err(e) => {
                errors += 1;
                let hex: String = safe_addr.iter().map(|b| format!("{b:02x}")).collect();
                eprintln!("[{}/{}] Error processing 0x{}: {}", i + 1, pending_safes.len(), hex, e);
            }
        }
        if (i + 1) % 100 == 0 {
            println!("[{}/{}] processed {} events so far ({} errors)", i + 1, pending_safes.len(), total_processed, errors);
        }
    }

    // Final stats
    let (multisig_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_multisigtransaction",
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let (confirm_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_multisigconfirmation",
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let (remaining,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM history_internaltxdecoded WHERE processed = false",
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    println!("\n=== Results ===");
    println!("Safes processed: {}", pending_safes.len());
    println!("Decoded events processed: {total_processed}");
    println!("Errors: {errors}");
    println!("MultisigTransaction rows: {multisig_count}");
    println!("MultisigConfirmation rows: {confirm_count}");
    println!("Remaining unprocessed: {remaining}");
}
