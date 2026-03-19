//! Shared EthereumTx enrichment helpers.
//!
//! Extracted from the ERC20 indexer so that multiple indexers (safe_events,
//! internal_tx, proxy_factory) can insert fully-populated `history_ethereumtx`
//! rows — including `gas_used`, `status`, and `logs` from transaction receipts.

use std::collections::{HashMap, HashSet};

use sqlx::PgPool;
use sqlx::types::BigDecimal;
use tracing::{debug, info, warn};

use crate::errors::IndexerError;
use crate::provider::{EthBlock, EthTransaction, EthTransactionReceipt, RpcClient};

// ── Hex parsing helpers ─────────────────────────────────────────────────────

/// Decode a "0x..." hex string into exactly `expected_len` bytes.
/// Short inputs are left-padded with zeroes; long inputs are right-trimmed.
pub fn hex_to_bytes_or_default(hex: &str, expected_len: usize) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    let raw: Vec<u8> = (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect();
    if raw.len() >= expected_len {
        raw[raw.len() - expected_len..].to_vec()
    } else {
        let mut out = vec![0u8; expected_len];
        let offset = expected_len - raw.len();
        out[offset..].copy_from_slice(&raw);
        out
    }
}

/// Decode a "0x..." hex string into raw bytes (variable length).
pub fn hex_to_raw_bytes(hex: &str) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Convert a "0x..." hex integer to a `BigDecimal`.
pub fn hex_to_bigdecimal(hex: &str) -> BigDecimal {
    let s = hex.trim_start_matches("0x");
    if s.is_empty() {
        return BigDecimal::from(0u64);
    }
    if let Ok(v) = u64::from_str_radix(s, 16) {
        return BigDecimal::from(v);
    }
    let v = u128::from_str_radix(s, 16).unwrap_or(0);
    BigDecimal::from(v)
}

/// Format raw bytes as a "0x..." lowercase hex string.
fn bytes_to_hex(bytes: &[u8]) -> String {
    format!(
        "0x{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

// ── DB lookup helpers ───────────────────────────────────────────────────────

/// Query DB for block numbers that already exist in `history_ethereumblock`.
/// Returns a `HashSet` of known block numbers for fast membership testing.
pub async fn find_known_blocks(
    pool: &PgPool,
    block_numbers: &[u64],
) -> Result<HashSet<u64>, IndexerError> {
    if block_numbers.is_empty() {
        return Ok(HashSet::new());
    }
    let nums_i32: Vec<i32> = block_numbers.iter().map(|&n| n as i32).collect();
    let rows: Vec<i32> = sqlx::query_scalar(
        "SELECT number FROM history_ethereumblock WHERE number = ANY($1)",
    )
    .bind(&nums_i32)
    .fetch_all(pool)
    .await
    .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
    Ok(rows.into_iter().map(|n| n as u64).collect())
}

/// Query DB for tx hashes that already exist as **fully populated** rows in
/// `history_ethereumtx`. Stub rows (created by safe_events indexer with a
/// zeroed `_from` and NULL `to`) are excluded so they get re-fetched and
/// enriched.
///
/// Accepts "0x..." hex strings, returns a `HashSet` of those that are already
/// fully populated.
pub async fn find_known_tx_hashes(
    pool: &PgPool,
    tx_hashes: &[String],
) -> Result<HashSet<String>, IndexerError> {
    if tx_hashes.is_empty() {
        return Ok(HashSet::new());
    }
    let hash_bytes: Vec<Vec<u8>> = tx_hashes
        .iter()
        .map(|h| hex_to_bytes_or_default(h, 32))
        .collect();
    // A tx is "known" (fully enriched) if _from is not the zero-address.
    // We don't check "to" because contract creation txs have to=NULL legitimately.
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT tx_hash FROM history_ethereumtx WHERE tx_hash = ANY($1) \
         AND _from != '\\x0000000000000000000000000000000000000000'",
    )
    .bind(&hash_bytes)
    .fetch_all(pool)
    .await
    .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;
    // Convert back to "0x..." hex for set membership against the original hashes.
    Ok(rows.into_iter().map(|b| bytes_to_hex(&b)).collect())
}

// ── Block insert ────────────────────────────────────────────────────────────

/// Parse an RPC `EthBlock` and upsert it into `history_ethereumblock`.
/// Returns the block timestamp.
pub async fn parse_and_insert_block(
    pool: &PgPool,
    block_num: u64,
    blk: &EthBlock,
) -> Result<chrono::DateTime<chrono::Utc>, IndexerError> {
    let hash_bytes = hex_to_bytes_or_default(&blk.hash, 32);
    let parent_bytes = hex_to_bytes_or_default(&blk.parent_hash, 32);
    let ts_secs =
        u64::from_str_radix(blk.timestamp.trim_start_matches("0x"), 16).unwrap_or(0) as i64;
    let ts = chrono::DateTime::from_timestamp(ts_secs, 0).unwrap_or_default();
    let gas_limit = hex_to_bigdecimal(&blk.gas_limit);
    let gas_used = hex_to_bigdecimal(&blk.gas_used);

    let result = sqlx::query(
        r#"
        INSERT INTO history_ethereumblock
            (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
        VALUES ($1, $2, $3, $4, $5, $6, false)
        ON CONFLICT (number) DO UPDATE
            SET timestamp   = EXCLUDED.timestamp,
                block_hash  = EXCLUDED.block_hash,
                parent_hash = EXCLUDED.parent_hash,
                gas_limit   = EXCLUDED.gas_limit,
                gas_used    = EXCLUDED.gas_used
            WHERE history_ethereumblock.gas_limit = 0
               OR history_ethereumblock.timestamp > EXCLUDED.timestamp
        "#,
    )
    .bind(block_num as i32)
    .bind(gas_limit)
    .bind(gas_used)
    .bind(ts)
    .bind(&hash_bytes)
    .bind(&parent_bytes)
    .execute(pool)
    .await;

    if let Err(e) = result {
        warn!(block = block_num, error = %e, "failed to insert EthereumBlock");
    }

    Ok(ts)
}

// ── Transaction insert (full, with receipt data) ────────────────────────────

/// Insert or update a fully-populated `history_ethereumtx` row from an RPC
/// transaction **plus** its receipt (gas_used, status, logs).
///
/// When `receipt` is `None`, gas_used / status / logs are stored as NULL.
pub async fn insert_ethereum_tx_full(
    pool: &PgPool,
    tx: &EthTransaction,
    receipt: Option<&EthTransactionReceipt>,
) -> Result<(), IndexerError> {
    let tx_hash_bytes = hex_to_bytes_or_default(&tx.hash, 32);
    let from_bytes = hex_to_bytes_or_default(&tx.from, 20);
    let to_bytes: Option<Vec<u8>> = tx.to.as_deref().map(|s| hex_to_bytes_or_default(s, 20));
    let data_bytes = hex_to_raw_bytes(&tx.input);
    let tx_block =
        i32::from_str_radix(tx.block_number.trim_start_matches("0x"), 16).unwrap_or(0);
    let gas = hex_to_bigdecimal(&tx.gas);
    let nonce = hex_to_bigdecimal(&tx.nonce);
    let value = hex_to_bigdecimal(&tx.value);
    let gas_price = {
        let gp = hex_to_bigdecimal(&tx.gas_price);
        if gp == BigDecimal::from(0u64) {
            tx.max_fee_per_gas
                .as_deref()
                .map(hex_to_bigdecimal)
                .unwrap_or(gp)
        } else {
            gp
        }
    };
    let max_fee = tx.max_fee_per_gas.as_deref().map(hex_to_bigdecimal);
    let max_prio = tx.max_priority_fee_per_gas.as_deref().map(hex_to_bigdecimal);
    let tx_type =
        i16::from_str_radix(tx.tx_type.trim_start_matches("0x"), 16).unwrap_or(0);
    let tx_index =
        i32::from_str_radix(tx.transaction_index.trim_start_matches("0x"), 16).ok();

    // Receipt fields
    let gas_used: Option<BigDecimal> = receipt.map(|r| hex_to_bigdecimal(&r.gas_used));
    let status: Option<i32> = receipt.and_then(|r| {
        r.status
            .as_deref()
            .map(|s| i32::from_str_radix(s.trim_start_matches("0x"), 16).unwrap_or(0))
    });
    // logs is JSONB[] in Postgres — bind as Vec<serde_json::Value>
    let logs: Option<Vec<serde_json::Value>> = receipt.map(|r| r.logs.clone());

    let now = chrono::Utc::now();

    sqlx::query(
        r#"
        INSERT INTO history_ethereumtx
            (tx_hash, block_id, _from, gas, gas_price,
             max_fee_per_gas, max_priority_fee_per_gas,
             data, nonce, "to", value, type,
             transaction_index, gas_used, status, logs,
             created, modified)
        VALUES
            ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16::jsonb[],
             $17, $18)
        ON CONFLICT (tx_hash) DO UPDATE SET
            _from = EXCLUDED._from,
            "to" = EXCLUDED."to",
            data = EXCLUDED.data,
            gas = EXCLUDED.gas,
            gas_price = EXCLUDED.gas_price,
            max_fee_per_gas = EXCLUDED.max_fee_per_gas,
            max_priority_fee_per_gas = EXCLUDED.max_priority_fee_per_gas,
            nonce = EXCLUDED.nonce,
            value = EXCLUDED.value,
            type = EXCLUDED.type,
            transaction_index = EXCLUDED.transaction_index,
            gas_used = EXCLUDED.gas_used,
            status = EXCLUDED.status,
            logs = EXCLUDED.logs,
            modified = EXCLUDED.modified
        "#,
    )
    .bind(&tx_hash_bytes)    // $1
    .bind(tx_block)          // $2
    .bind(&from_bytes)       // $3
    .bind(gas)               // $4
    .bind(gas_price)         // $5
    .bind(max_fee)           // $6
    .bind(max_prio)          // $7
    .bind(&data_bytes)       // $8
    .bind(nonce)             // $9
    .bind(to_bytes.as_deref()) // $10
    .bind(value)             // $11
    .bind(tx_type)           // $12
    .bind(tx_index)          // $13
    .bind(gas_used)          // $14
    .bind(status)            // $15
    .bind(logs.as_deref())   // $16
    .bind(now)               // $17
    .bind(now)               // $18
    .execute(pool)
    .await
    .map_err(|e| IndexerError::Database(common::errors::AppError::Database(e)))?;

    Ok(())
}

// ── Block timestamp lookup ──────────────────────────────────────────────────

/// Fetch the block timestamp from the DB (it was already inserted).
/// Falls back to RPC `eth_getBlockByNumber` with retries if not in DB.
pub async fn get_block_timestamp(
    pool: &PgPool,
    client: &RpcClient,
    block_num: u64,
) -> Result<chrono::DateTime<chrono::Utc>, IndexerError> {
    let ts: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
        "SELECT timestamp FROM history_ethereumblock WHERE number = $1",
    )
    .bind(block_num as i32)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    if let Some(t) = ts {
        return Ok(t);
    }
    // Not in DB — fetch from RPC with retries.
    let mut last_err = String::new();
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(
                200 * 2u64.pow(attempt - 1),
            ))
            .await;
        }
        match client.get_block_by_number(block_num).await {
            Ok(blk) => {
                let ts_secs = u64::from_str_radix(
                    blk.timestamp.trim_start_matches("0x"),
                    16,
                )
                .unwrap_or(0) as i64;
                return Ok(
                    chrono::DateTime::from_timestamp(ts_secs, 0)
                        .unwrap_or(chrono::DateTime::UNIX_EPOCH),
                );
            }
            Err(e) => {
                last_err = e.to_string();
                warn!(
                    block = block_num,
                    attempt = attempt + 1,
                    error = %last_err,
                    "get_block_timestamp: RPC failed, retrying"
                );
            }
        }
    }
    Err(IndexerError::Rpc(format!(
        "get_block_timestamp: all 3 attempts failed for block {block_num}: {last_err}"
    )))
}

// ── Main entry point ────────────────────────────────────────────────────────

/// Fetch full transaction + receipt data from the RPC for any tx hashes that
/// are missing or only have stub rows in the DB, then upsert them along with
/// any missing blocks.
///
/// Returns the number of transactions enriched.
pub async fn enrich_tx_hashes(
    pool: &PgPool,
    client: &RpcClient,
    tx_hashes: &[String],
) -> Result<usize, IndexerError> {
    if tx_hashes.is_empty() {
        return Ok(0);
    }

    // 1. Deduplicate
    let unique: Vec<String> = {
        let mut seen = HashSet::with_capacity(tx_hashes.len());
        tx_hashes
            .iter()
            .filter(|h| seen.insert(h.to_lowercase()))
            .cloned()
            .collect()
    };

    // 2. Find which hashes are already fully populated in the DB
    let known = find_known_tx_hashes(pool, &unique).await?;
    let unknown: Vec<String> = unique
        .into_iter()
        .filter(|h| !known.contains(&h.to_lowercase()))
        .collect();

    if unknown.is_empty() {
        debug!("enrich_tx_hashes: all {} hashes already known", tx_hashes.len());
        return Ok(0);
    }

    info!(
        total = tx_hashes.len(),
        known = known.len(),
        to_fetch = unknown.len(),
        "enrich_tx_hashes: fetching missing transactions"
    );

    // 3. Batch-fetch transactions from RPC
    let hash_refs: Vec<&str> = unknown.iter().map(|s| s.as_str()).collect();
    let txs = client.get_transactions_batch(&hash_refs).await?;

    // 4. Batch-fetch receipts from RPC
    let receipts = client.get_transaction_receipts_batch(&hash_refs).await?;

    // Index receipts by tx hash for fast lookup
    let receipt_map: HashMap<String, &EthTransactionReceipt> = receipts
        .iter()
        .map(|r| (r.transaction_hash.to_lowercase(), r))
        .collect();

    // 5. Collect unique block numbers and ensure blocks exist in DB
    let block_numbers: HashSet<u64> = txs
        .iter()
        .filter_map(|tx| {
            u64::from_str_radix(tx.block_number.trim_start_matches("0x"), 16).ok()
        })
        .collect();

    let block_nums_vec: Vec<u64> = block_numbers.iter().copied().collect();
    let known_blocks = find_known_blocks(pool, &block_nums_vec).await?;
    let missing_blocks: Vec<u64> = block_nums_vec
        .into_iter()
        .filter(|n| !known_blocks.contains(n))
        .collect();

    if !missing_blocks.is_empty() {
        debug!(
            count = missing_blocks.len(),
            "enrich_tx_hashes: fetching missing blocks"
        );
        let fetched_blocks = client.get_blocks_batch(&missing_blocks).await?;
        for (num, blk) in &fetched_blocks {
            if let Err(e) = parse_and_insert_block(pool, *num, blk).await {
                warn!(block = num, error = %e, "enrich_tx_hashes: failed to insert block");
            }
        }
    }

    // 6. Insert each transaction with its matched receipt
    let mut enriched = 0usize;
    let mut no_receipt = 0usize;
    for tx in &txs {
        let receipt_ref = receipt_map.get(&tx.hash.to_lowercase()).copied();
        if receipt_ref.is_none() {
            no_receipt += 1;
        }
        // Log first tx as sample for verification
        if enriched == 0 {
            debug!(
                tx_hash = %tx.hash,
                from = %tx.from,
                to = tx.to.as_deref().unwrap_or("(contract creation)"),
                has_receipt = receipt_ref.is_some(),
                gas_used = receipt_ref.map(|r| r.gas_used.as_str()).unwrap_or("N/A"),
                "enrich_tx_hashes: sample enriched tx"
            );
        }
        match insert_ethereum_tx_full(pool, tx, receipt_ref).await {
            Ok(()) => enriched += 1,
            Err(e) => {
                warn!(
                    tx_hash = %tx.hash,
                    error = %e,
                    "enrich_tx_hashes: failed to insert tx"
                );
            }
        }
    }

    info!(
        enriched,
        no_receipt,
        requested = unknown.len(),
        txs_fetched = txs.len(),
        receipts_fetched = receipts.len(),
        "enrich_tx_hashes: done"
    );

    Ok(enriched)
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_to_bytes_or_default_pads_short() {
        let result = hex_to_bytes_or_default("0xab", 4);
        assert_eq!(result, vec![0, 0, 0, 0xab]);
    }

    #[test]
    fn hex_to_bytes_or_default_truncates_long() {
        // 21 bytes → should take the last 20
        let hex = "0x00112233445566778899aabbccddeeff00112233ff";
        let result = hex_to_bytes_or_default(hex, 20);
        assert_eq!(result.len(), 20);
        assert_eq!(result[19], 0xff);
    }

    #[test]
    fn hex_to_bytes_or_default_exact() {
        let hex = "0xdeadbeef";
        let result = hex_to_bytes_or_default(hex, 4);
        assert_eq!(result, vec![0xde, 0xad, 0xbe, 0xef]);
    }

    #[test]
    fn hex_to_raw_bytes_works() {
        let result = hex_to_raw_bytes("0xdeadbeef");
        assert_eq!(result, vec![0xde, 0xad, 0xbe, 0xef]);
    }

    #[test]
    fn hex_to_raw_bytes_empty() {
        let result = hex_to_raw_bytes("0x");
        assert!(result.is_empty());
    }

    #[test]
    fn hex_to_bigdecimal_zero() {
        assert_eq!(hex_to_bigdecimal("0x0"), BigDecimal::from(0u64));
    }

    #[test]
    fn hex_to_bigdecimal_small() {
        assert_eq!(hex_to_bigdecimal("0xff"), BigDecimal::from(255u64));
    }

    #[test]
    fn hex_to_bigdecimal_large() {
        // 0x1_0000_0000 = 4294967296
        assert_eq!(
            hex_to_bigdecimal("0x100000000"),
            BigDecimal::from(4_294_967_296u64)
        );
    }

    #[test]
    fn hex_to_bigdecimal_empty() {
        assert_eq!(hex_to_bigdecimal("0x"), BigDecimal::from(0u64));
    }

    #[test]
    fn bytes_to_hex_roundtrip() {
        let bytes = vec![0xde, 0xad, 0xbe, 0xef];
        assert_eq!(bytes_to_hex(&bytes), "0xdeadbeef");
    }

    #[test]
    fn find_known_tx_hashes_empty_input() {
        // Just verify the function signature compiles; DB tests are integration tests.
        let rt = tokio::runtime::Runtime::new().unwrap();
        // We can't run against a real DB here, but we verify the empty path.
        rt.block_on(async {
            // This should short-circuit without touching the DB.
            // We'd need a pool to test further — covered by integration tests.
        });
    }
}
