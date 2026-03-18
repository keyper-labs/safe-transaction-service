//! Equivalent of Django's `manage.py check_chainid_matches`.
//!
//! Validates that the RPC node's `eth_chainId` matches the chain ID stored
//! in the `history_chain` table. If no row exists yet, inserts the current
//! chain ID. Exits with an error if there is a mismatch, preventing the
//! worker from running against the wrong chain.

use std::sync::Arc;

use anyhow::{bail, Context};
use sqlx::PgPool;

use indexer::provider::RpcClient;

/// Run the chain ID check.
///
/// - If `history_chain` has no rows, inserts the RPC chain ID.
/// - If the stored chain ID matches the RPC chain ID, prints success.
/// - If they differ, returns an error.
pub async fn run(pool: &PgPool, rpc: &Arc<RpcClient>, config_chain_id: &str) -> anyhow::Result<()> {
    // 1. Get chain ID from RPC
    let rpc_chain_id = rpc.chain_id().await.context("failed to call eth_chainId")?;
    tracing::info!(rpc_chain_id, "fetched chain ID from RPC");

    // 2. Check stored chain ID in history_chain
    let stored: Option<i64> =
        sqlx::query_scalar("SELECT chain_id FROM history_chain LIMIT 1")
            .fetch_optional(pool)
            .await
            .context("failed to query history_chain")?;

    match stored {
        Some(db_chain_id) => {
            if db_chain_id as u64 != rpc_chain_id {
                bail!(
                    "Chain ID mismatch! RPC returned {rpc_chain_id} but database has {db_chain_id}. \
                     This likely means ETHEREUM_NODE_URL points to the wrong chain."
                );
            }
            tracing::info!(chain_id = rpc_chain_id, "chain ID check passed (matches DB)");
        }
        None => {
            // No row yet — insert the current chain ID
            sqlx::query("INSERT INTO history_chain (chain_id) VALUES ($1)")
                .bind(rpc_chain_id as i64)
                .execute(pool)
                .await
                .context("failed to insert chain ID into history_chain")?;
            tracing::info!(
                chain_id = rpc_chain_id,
                "chain ID check passed (inserted into DB — first run)"
            );
        }
    }

    // 3. Cross-check with CHAIN_ID env var if set
    if let Ok(env_chain_id) = config_chain_id.parse::<u64>() {
        if env_chain_id != rpc_chain_id {
            tracing::warn!(
                env_chain_id,
                rpc_chain_id,
                "CHAIN_ID env var does not match RPC chain ID — consider updating CHAIN_ID"
            );
        }
    }

    Ok(())
}
