//! Equivalent of Django's `manage.py check_index_problems`.
//!
//! Compares the nonce stored in `SafeLastStatus` with the on-chain nonce
//! retrieved via batch `eth_call` to detect indexing drift. Optionally
//! reprocesses affected Safes to rebuild their state.

use std::sync::Arc;

use anyhow::Context;
use sqlx::PgPool;

use indexer::provider::{parse_hex_u64, RpcClient};

/// Safe v1.3.0 `nonce()` function selector: keccak256("nonce()")[0..4]
const NONCE_SELECTOR: &str = "0xaffed0e0";

/// Options for the check-index-problems command.
pub struct CheckOptions {
    /// If true, reprocess Safes with nonce mismatches (reset SafeStatus, mark
    /// InternalTxDecoded as unprocessed).
    pub fix: bool,
    /// Batch size for DB queries and RPC calls.
    pub batch_size: usize,
    /// If true, also report Safes where the RPC call failed (e.g. destroyed Safes).
    pub report_rpc_failures: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            fix: false,
            batch_size: 500,
            report_rpc_failures: false,
        }
    }
}

/// A single SafeLastStatus row with address + stored nonce.
/// We read nonce as NUMERIC and cast to bigint in the query to avoid needing bigdecimal.
#[derive(Debug, sqlx::FromRow)]
struct SafeNonceRow {
    address: Vec<u8>,
    nonce: i64,
}

pub async fn run(
    pool: &PgPool,
    rpc: &Arc<RpcClient>,
    l2_mode: bool,
    opts: CheckOptions,
) -> anyhow::Result<()> {
    // Count total Safes to check
    let count: i64 = if l2_mode {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM history_safelaststatus WHERE nonce > 0",
        )
        .fetch_one(pool)
        .await?
    } else {
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safelaststatus")
            .fetch_one(pool)
            .await?
    };

    if count == 0 {
        tracing::info!("no SafeLastStatus records to check");
        return Ok(());
    }

    tracing::info!(total = count, batch_size = opts.batch_size, fix = opts.fix, "starting nonce check");

    let mut offset: i64 = 0;
    let mut total_mismatches = 0u64;
    let mut total_rpc_failures = 0u64;
    let mut all_problematic: Vec<Vec<u8>> = Vec::new();

    loop {
        // Fetch a batch of SafeLastStatus records (cast NUMERIC nonce to bigint)
        let rows: Vec<SafeNonceRow> = if l2_mode {
            sqlx::query_as(
                "SELECT address, nonce::bigint AS nonce FROM history_safelaststatus \
                 WHERE nonce > 0 \
                 ORDER BY address \
                 LIMIT $1 OFFSET $2",
            )
            .bind(opts.batch_size as i64)
            .bind(offset)
            .fetch_all(pool)
            .await
            .context("failed to query SafeLastStatus")?
        } else {
            sqlx::query_as(
                "SELECT address, nonce::bigint AS nonce FROM history_safelaststatus \
                 ORDER BY address \
                 LIMIT $1 OFFSET $2",
            )
            .bind(opts.batch_size as i64)
            .bind(offset)
            .fetch_all(pool)
            .await
            .context("failed to query SafeLastStatus")?
        };

        if rows.is_empty() {
            break;
        }

        let batch_len = rows.len();
        tracing::info!(
            processed = offset,
            total = count,
            batch = batch_len,
            "checking batch"
        );

        // Build batch eth_call requests for nonce()
        let calls: Vec<(&str, serde_json::Value)> = rows
            .iter()
            .map(|row| {
                let addr = format!("0x{}", hex::encode(&row.address));
                (
                    "eth_call",
                    serde_json::json!([{"to": addr, "data": NONCE_SELECTOR}, "latest"]),
                )
            })
            .collect();

        let rpc_results = rpc
            .call_raw_batch(&calls)
            .await
            .context("batch eth_call for nonce() failed")?;

        // Compare stored nonce vs on-chain nonce
        let mut batch_problematic: Vec<Vec<u8>> = Vec::new();

        for (row, result) in rows.iter().zip(rpc_results.iter()) {
            let addr_hex = format!("0x{}", hex::encode(&row.address));
            let stored_nonce = row.nonce as u64;

            if result.is_null() {
                total_rpc_failures += 1;
                if opts.report_rpc_failures {
                    tracing::warn!(
                        safe = %addr_hex,
                        stored_nonce,
                        "RPC returned null for nonce() — contract may be destroyed or not a Safe"
                    );
                }
                continue;
            }

            let hex_str = match result.as_str() {
                Some(s) => s,
                None => {
                    total_rpc_failures += 1;
                    tracing::debug!(safe = %addr_hex, "unexpected RPC result type for nonce()");
                    continue;
                }
            };

            let on_chain_nonce = match parse_hex_u64(hex_str) {
                Ok(n) => n,
                Err(_) => {
                    total_rpc_failures += 1;
                    tracing::debug!(
                        safe = %addr_hex,
                        result = hex_str,
                        "failed to parse nonce hex"
                    );
                    continue;
                }
            };

            if stored_nonce != on_chain_nonce {
                total_mismatches += 1;
                tracing::warn!(
                    safe = %addr_hex,
                    stored_nonce,
                    on_chain_nonce,
                    behind = on_chain_nonce.saturating_sub(stored_nonce),
                    "NONCE MISMATCH"
                );
                batch_problematic.push(row.address.clone());
            }
        }

        // Fix problematic Safes in this batch
        if opts.fix && !batch_problematic.is_empty() {
            tracing::info!(
                count = batch_problematic.len(),
                "reprocessing problematic Safes in this batch"
            );
            for addr in &batch_problematic {
                reprocess_safe(pool, addr).await?;
            }
        }

        all_problematic.extend(batch_problematic);
        offset += batch_len as i64;
    }

    // Summary
    if all_problematic.is_empty() {
        tracing::info!(
            checked = count,
            rpc_failures = total_rpc_failures,
            "check-index-problems: all nonces match"
        );
    } else {
        let addrs: Vec<String> = all_problematic
            .iter()
            .map(|a| format!("0x{}", hex::encode(a)))
            .collect();
        tracing::warn!(
            checked = count,
            mismatches = total_mismatches,
            rpc_failures = total_rpc_failures,
            fixed = opts.fix,
            "check-index-problems: found nonce mismatches"
        );
        for addr in &addrs {
            tracing::warn!(safe = %addr, "problematic Safe");
        }
    }

    Ok(())
}

/// Reset a single Safe's processed state so the TxProcessor rebuilds it.
///
/// Equivalent to `IndexService.reprocess_addresses()` in Django.
async fn reprocess_safe(pool: &PgPool, address: &[u8]) -> anyhow::Result<()> {
    let d1 = sqlx::query("DELETE FROM history_safestatus WHERE address = $1")
        .bind(address)
        .execute(pool)
        .await
        .context("delete safestatus")?;

    let d2 = sqlx::query("DELETE FROM history_safelaststatus WHERE address = $1")
        .bind(address)
        .execute(pool)
        .await
        .context("delete safelaststatus")?;

    let u = sqlx::query(
        "UPDATE history_internaltxdecoded SET processed = FALSE WHERE safe_address = $1",
    )
    .bind(address)
    .execute(pool)
    .await
    .context("reset processed flags")?;

    let addr_hex = format!("0x{}", hex::encode(address));
    tracing::info!(
        safe = %addr_hex,
        safestatus_deleted = d1.rows_affected(),
        safelaststatus_deleted = d2.rows_affected(),
        decoded_reset = u.rows_affected(),
        "reprocessed Safe"
    );

    Ok(())
}
