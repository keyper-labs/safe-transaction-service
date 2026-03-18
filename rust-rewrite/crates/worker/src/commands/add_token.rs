//! Equivalent of Django's `manage.py add_token`.
//!
//! Given one or more token addresses, fetches ERC20 metadata (name, symbol,
//! decimals) via `eth_call` and inserts them into `tokens_token` as trusted.
//! If the token already exists, marks it as trusted if it isn't already.

use std::sync::Arc;

use anyhow::Context;
use sqlx::PgPool;

use indexer::eth_call::EthCallClient;
use indexer::provider::RpcClient;

pub async fn run(pool: &PgPool, rpc: &Arc<RpcClient>, addresses: &[String]) -> anyhow::Result<()> {
    if addresses.is_empty() {
        anyhow::bail!("--add-token requires at least one token address");
    }

    let eth = EthCallClient::new(Arc::clone(rpc));

    for addr_str in addresses {
        let addr_hex = addr_str.strip_prefix("0x").unwrap_or(addr_str);
        let addr_bytes = hex::decode(addr_hex)
            .context(format!("invalid hex address: {addr_str}"))?;
        if addr_bytes.len() != 20 {
            tracing::error!(address = %addr_str, "address must be 20 bytes, skipping");
            continue;
        }

        let checksummed = format!("0x{}", hex::encode(&addr_bytes));

        // Check if token already exists
        let existing: Option<(bool,)> = sqlx::query_as(
            "SELECT trusted FROM tokens_token WHERE address = $1",
        )
        .bind(&addr_bytes)
        .fetch_optional(pool)
        .await?;

        if let Some((trusted,)) = existing {
            if trusted {
                tracing::info!(address = %checksummed, "token already exists and is trusted");
            } else {
                sqlx::query("UPDATE tokens_token SET trusted = TRUE WHERE address = $1")
                    .bind(&addr_bytes)
                    .execute(pool)
                    .await?;
                tracing::info!(address = %checksummed, "marked existing token as trusted");
            }
            continue;
        }

        // Fetch ERC20 metadata via eth_call
        let name = eth.token_name(&checksummed).await;
        let symbol = eth.token_symbol(&checksummed).await;
        let decimals = eth.token_decimals(&checksummed).await;

        let (name, symbol, decimals) = match (&name, &symbol) {
            (Some(n), Some(s)) => (n.clone(), s.clone(), decimals),
            _ => {
                // Could be ERC721 (no decimals) — try with just name/symbol
                let n = name.unwrap_or_default();
                let s = symbol.unwrap_or_default();
                if n.is_empty() && s.is_empty() {
                    tracing::warn!(
                        address = %checksummed,
                        "could not fetch token metadata (not ERC20 or ERC721?), skipping"
                    );
                    continue;
                }
                (n, s, None) // ERC721: decimals = NULL
            }
        };

        sqlx::query(
            "INSERT INTO tokens_token (address, name, symbol, decimals, logo, logo_uri, \
             events_bugged, trusted, spam, copy_price) \
             VALUES ($1, $2, $3, $4, '', NULL, FALSE, TRUE, FALSE, NULL) \
             ON CONFLICT (address) DO UPDATE SET trusted = TRUE",
        )
        .bind(&addr_bytes)
        .bind(&name)
        .bind(&symbol)
        .bind(decimals)
        .execute(pool)
        .await
        .context("failed to insert token")?;

        tracing::info!(
            address = %checksummed,
            name,
            symbol,
            decimals,
            "added token as trusted"
        );
    }

    Ok(())
}
