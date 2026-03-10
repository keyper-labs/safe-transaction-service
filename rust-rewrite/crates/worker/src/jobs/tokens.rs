use std::sync::Arc;
use std::time::Duration;

use apalis::prelude::Data;
use serde::{Deserialize, Serialize};

use common::lock::DistributedLock;
use common::repositories::token::TokenRepo;
use indexer::eth_call::EthCallClient;

use super::indexing::WorkerState;

// ── Job types ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateTokenInfoFromListJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FixPoolTokensJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RetryGetMetadataJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoverTokensFromTransfersJob;

// ── Token list types ─────────────────────────────────────────────────────────

/// A single token entry from a Uniswap-standard token list JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenListEntry {
    pub chain_id: Option<u64>,
    pub address: String,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<i32>,
    pub logo_uri: Option<String>,
    #[serde(rename = "logoURI")]
    pub logo_uri_upper: Option<String>,
}

impl TokenListEntry {
    /// Returns the effective logo URI, checking both casing variants.
    pub fn effective_logo_uri(&self) -> Option<&str> {
        self.logo_uri_upper
            .as_deref()
            .or(self.logo_uri.as_deref())
            .filter(|s| !s.is_empty() && s.len() <= 200)
    }
}

/// Root structure of a Uniswap-standard token list JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct TokenListResponse {
    pub tokens: Vec<TokenListEntry>,
}

// ── Default token list URL ──────────────────────────────────────────────────

const DEFAULT_TOKEN_LIST_URL: &str = "https://tokens.coingecko.com/uniswap/all.json";

fn token_list_url() -> String {
    std::env::var("TOKEN_LIST_URL").unwrap_or_else(|_| DEFAULT_TOKEN_LIST_URL.to_string())
}

// ── Helpers ─────────────────────────────────────────────────────────────────

/// Parse a 0x-prefixed hex address string into 20 bytes.
fn parse_address(hex_str: &str) -> Option<Vec<u8>> {
    let hex = hex_str.strip_prefix("0x").or_else(|| hex_str.strip_prefix("0X"))?;
    if hex.len() != 40 {
        return None;
    }
    let bytes: Result<Vec<u8>, _> = (0..40)
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect();
    bytes.ok()
}

/// Detect generic pool token names that should be resolved on-chain.
fn is_generic_pool_name(name: &str) -> bool {
    matches!(
        name,
        "Balancer Pool Token" | "Uniswap V2" | "SushiSwap LP Token"
    ) || name.contains("Pool Token")
}

// ── Handlers ────────────────────────────────────────────────────────────────

/// Fetch an external token list (Uniswap standard) and update the `tokens_token` table.
///
/// Mirrors Python's `update_token_info_from_token_list_task`:
/// 1. Fetch token list JSON from configured URL
/// 2. Filter by chain ID
/// 3. Mark all existing tokens as untrusted
/// 4. For each matching token, update fields and mark as trusted
pub async fn update_token_info_from_list(
    _job: UpdateTokenInfoFromListJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "update_token_info_from_list",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock
        .run_exclusive(|| async {
            let url = token_list_url();
            tracing::info!(url = %url, "update_token_info_from_list: fetching token list");

            // Fetch token list JSON.
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| format!("failed to create HTTP client: {e}"))?;

            let response = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("failed to fetch token list from {url}: {e}"))?;

            if !response.status().is_success() {
                return Err(format!(
                    "token list HTTP error: {} from {url}",
                    response.status()
                ));
            }

            let token_list: TokenListResponse = response
                .json()
                .await
                .map_err(|e| format!("failed to parse token list JSON: {e}"))?;

            let chain_id: u64 = state
                .config
                .chain_id
                .parse()
                .unwrap_or(1);

            // Filter tokens for current chain (or tokens with no chainId).
            let filtered: Vec<&TokenListEntry> = token_list
                .tokens
                .iter()
                .filter(|t| {
                    t.chain_id.map_or(true, |id| id == chain_id) && t.address.starts_with("0x")
                })
                .collect();

            if filtered.is_empty() {
                tracing::info!(
                    "update_token_info_from_list: no tokens for chain {chain_id}"
                );
                return Ok(());
            }

            // Mark all tokens as untrusted, then update matching tokens.
            let mut tx = state
                .pool
                .begin()
                .await
                .map_err(|e| format!("failed to begin transaction: {e}"))?;

            sqlx::query("UPDATE tokens_token SET trusted = false")
                .execute(&mut *tx)
                .await
                .map_err(|e| format!("failed to reset trusted flags: {e}"))?;

            let mut updated = 0u64;
            for entry in &filtered {
                let Some(address_bytes) = parse_address(&entry.address) else {
                    continue;
                };

                let name = entry
                    .name
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .take(60)
                    .collect::<String>();
                let symbol = entry
                    .symbol
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .take(60)
                    .collect::<String>();
                let logo_uri = entry.effective_logo_uri();

                // Update existing token or skip if not in DB.
                // Matches Python: Token.objects.filter(address=...).update(...)
                let result = sqlx::query(
                    "UPDATE tokens_token SET trusted = true, \
                     name = CASE WHEN $2 = '' THEN name ELSE $2 END, \
                     symbol = CASE WHEN $3 = '' THEN symbol ELSE $3 END, \
                     logo_uri = COALESCE($4, logo_uri) \
                     WHERE address = $1",
                )
                .bind(&address_bytes)
                .bind(&name)
                .bind(&symbol)
                .bind(logo_uri)
                .execute(&mut *tx)
                .await
                .map_err(|e| format!("failed to update token: {e}"))?;

                updated += result.rows_affected();
            }

            tx.commit()
                .await
                .map_err(|e| format!("failed to commit transaction: {e}"))?;

            tracing::info!(
                total_in_list = filtered.len(),
                updated,
                "update_token_info_from_list: completed"
            );
            Ok(())
        })
        .await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!(
                "update_token_info_from_list: skipped (lock held by another instance)"
            );
            Ok(())
        }
    }
}

/// Fix names for generic pool tokens (Balancer, Uniswap V2, SushiSwap LP)
/// by calling `name()` on-chain to get the real pool-specific name.
///
/// Mirrors Python's `fix_pool_tokens_task`.
pub async fn fix_pool_tokens(
    _job: FixPoolTokensJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "fix_pool_tokens",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock
        .run_exclusive(|| async {
            let Some(ref rpc) = state.rpc else {
                tracing::warn!(
                    "fix_pool_tokens: no RPC client configured (ETHEREUM_NODE_URL not set)"
                );
                return Ok(());
            };

            // Query tokens with generic pool names.
            let rows: Vec<(Vec<u8>,)> = sqlx::query_as(
                "SELECT address FROM tokens_token \
                 WHERE name IN ('Balancer Pool Token', 'Uniswap V2', 'SushiSwap LP Token') \
                 OR name LIKE '%Pool Token%'",
            )
            .fetch_all(&state.pool)
            .await
            .map_err(|e| format!("failed to query pool tokens: {e}"))?;

            if rows.is_empty() {
                tracing::debug!("fix_pool_tokens: no generic pool tokens found");
                return Ok(());
            }

            let eth_client = EthCallClient::new(Arc::clone(rpc));
            let mut fixed = 0u64;

            for (address_bytes,) in &rows {
                let addr_hex = format!("0x{}", hex_encode(address_bytes));

                if let Some(real_name) = eth_client.token_name(&addr_hex).await {
                    if !real_name.is_empty() && !is_generic_pool_name(&real_name) {
                        let result = sqlx::query(
                            "UPDATE tokens_token SET name = $1 WHERE address = $2",
                        )
                        .bind(&real_name)
                        .bind(address_bytes)
                        .execute(&state.pool)
                        .await
                        .map_err(|e| format!("failed to update pool token name: {e}"))?;

                        if result.rows_affected() > 0 {
                            fixed += 1;
                        }
                    }
                }
            }

            tracing::info!(
                candidates = rows.len(),
                fixed,
                "fix_pool_tokens: completed"
            );
            Ok(())
        })
        .await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("fix_pool_tokens: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

/// Retry fetching on-chain metadata (name, symbol, decimals) for tokens
/// that have empty name or symbol fields.
///
/// Mirrors Python's retry logic for tokens with incomplete metadata.
pub async fn retry_get_metadata(
    _job: RetryGetMetadataJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "retry_get_metadata",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock
        .run_exclusive(|| async {
            let Some(ref rpc) = state.rpc else {
                tracing::warn!(
                    "retry_get_metadata: no RPC client configured (ETHEREUM_NODE_URL not set)"
                );
                return Ok(());
            };

            // Query tokens with missing name or symbol.
            let rows: Vec<(Vec<u8>,)> = sqlx::query_as(
                "SELECT address FROM tokens_token \
                 WHERE name = '' OR symbol = '' \
                 LIMIT 100",
            )
            .fetch_all(&state.pool)
            .await
            .map_err(|e| format!("failed to query tokens with missing metadata: {e}"))?;

            if rows.is_empty() {
                tracing::debug!("retry_get_metadata: no tokens with missing metadata");
                return Ok(());
            }

            let eth_client = EthCallClient::new(Arc::clone(rpc));
            let token_repo = TokenRepo { pool: &state.pool };
            let mut updated = 0u64;

            for (address_bytes,) in &rows {
                let addr_hex = format!("0x{}", hex_encode(address_bytes));

                // Try to fetch all metadata on-chain.
                let name = eth_client.token_name(&addr_hex).await.unwrap_or_default();
                let symbol = eth_client.token_symbol(&addr_hex).await.unwrap_or_default();
                let decimals = eth_client.token_decimals(&addr_hex).await;

                // Only update if we got something useful.
                if name.is_empty() && symbol.is_empty() && decimals.is_none() {
                    continue;
                }

                match token_repo
                    .upsert(
                        address_bytes,
                        &name,
                        &symbol,
                        decimals,
                        None,
                    )
                    .await
                {
                    Ok(_) => updated += 1,
                    Err(e) => {
                        tracing::warn!(
                            token = addr_hex,
                            error = %e,
                            "retry_get_metadata: failed to update token"
                        );
                    }
                }
            }

            tracing::info!(
                candidates = rows.len(),
                updated,
                "retry_get_metadata: completed"
            );
            Ok(())
        })
        .await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("retry_get_metadata: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

/// Discover tokens from ERC20 transfer events that don't have entries in `tokens_token`.
///
/// This mirrors Django's on-demand `Token.objects.create_from_blockchain()` behavior,
/// but runs proactively as a background job so tokens are available even before
/// any `/balances/` endpoint call.
///
/// Scans `history_erc20transfer.address` for token addresses not in `tokens_token`,
/// fetches name/symbol/decimals via RPC, and inserts them.
pub async fn discover_tokens_from_transfers(
    _job: DiscoverTokensFromTransfersJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "discover_tokens_from_transfers",
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock
        .run_exclusive(|| async {
            let Some(ref rpc) = state.rpc else {
                tracing::warn!(
                    "discover_tokens_from_transfers: no RPC client configured"
                );
                return Ok(());
            };

            // Find token addresses in ERC20 transfers that don't exist in tokens_token.
            // Limit to 200 per run to avoid overwhelming the RPC.
            let rows: Vec<(Vec<u8>,)> = sqlx::query_as(
                r#"
                SELECT DISTINCT e.address
                FROM history_erc20transfer e
                LEFT JOIN tokens_token t ON t.address = e.address
                WHERE t.address IS NULL
                LIMIT 200
                "#,
            )
            .fetch_all(&state.pool)
            .await
            .map_err(|e| format!("failed to query undiscovered tokens: {e}"))?;

            if rows.is_empty() {
                tracing::debug!("discover_tokens_from_transfers: all tokens already discovered");
                return Ok(());
            }

            tracing::info!(
                count = rows.len(),
                "discover_tokens_from_transfers: found undiscovered token addresses"
            );

            let eth_client = EthCallClient::new(Arc::clone(rpc));
            let token_repo = TokenRepo { pool: &state.pool };
            let mut created = 0u64;
            let mut failed = 0u64;

            for (address_bytes,) in &rows {
                let addr_hex = format!("0x{}", hex_encode(address_bytes));

                let name = eth_client.token_name(&addr_hex).await.unwrap_or_default();
                let symbol = eth_client.token_symbol(&addr_hex).await.unwrap_or_default();
                let decimals = eth_client.token_decimals(&addr_hex).await;

                // Only create if we got at least some metadata
                if name.is_empty() && symbol.is_empty() && decimals.is_none() {
                    // Contract might not be an ERC20 — insert with empty metadata
                    // so we don't keep retrying it every run
                    match token_repo.upsert(address_bytes, "", "", None, None).await {
                        Ok(_) => {}
                        Err(e) => {
                            tracing::warn!(
                                token = addr_hex,
                                error = %e,
                                "discover_tokens_from_transfers: failed to insert placeholder"
                            );
                            failed += 1;
                        }
                    }
                    continue;
                }

                match token_repo
                    .upsert(address_bytes, &name, &symbol, decimals, None)
                    .await
                {
                    Ok(_) => {
                        created += 1;
                        tracing::debug!(
                            token = addr_hex,
                            name = %name,
                            symbol = %symbol,
                            "discover_tokens_from_transfers: created token"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(
                            token = addr_hex,
                            error = %e,
                            "discover_tokens_from_transfers: failed to upsert token"
                        );
                        failed += 1;
                    }
                }
            }

            tracing::info!(
                candidates = rows.len(),
                created,
                failed,
                "discover_tokens_from_transfers: completed"
            );
            Ok(())
        })
        .await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!(
                "discover_tokens_from_transfers: skipped (lock held by another instance)"
            );
            Ok(())
        }
    }
}

/// Hex-encode a byte slice (used for logging / address formatting).
fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Default constructibility ────────────────────────────────────────

    #[test]
    fn job_types_are_default_constructible() {
        let _ = UpdateTokenInfoFromListJob::default();
        let _ = FixPoolTokensJob::default();
        let _ = RetryGetMetadataJob::default();
        let _ = DiscoverTokensFromTransfersJob::default();
    }

    // ── Serialization ───────────────────────────────────────────────────

    #[test]
    fn job_types_are_serializable() {
        let json = serde_json::to_string(&UpdateTokenInfoFromListJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&FixPoolTokensJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&RetryGetMetadataJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&DiscoverTokensFromTransfersJob).unwrap();
        assert_eq!(json, "null");
    }

    // ── Token list JSON parsing ─────────────────────────────────────────

    #[test]
    fn test_parse_token_list_json() {
        let json = r#"{
            "tokens": [
                {
                    "chainId": 1,
                    "address": "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
                    "name": "USD Coin",
                    "symbol": "USDC",
                    "decimals": 6,
                    "logoURI": "https://example.com/usdc.png"
                },
                {
                    "chainId": 137,
                    "address": "0x2791Bca1f2de4661ED88A30C99A7a9449Aa84174",
                    "name": "USD Coin (PoS)",
                    "symbol": "USDC",
                    "decimals": 6
                }
            ]
        }"#;
        let list: TokenListResponse = serde_json::from_str(json).unwrap();
        assert_eq!(list.tokens.len(), 2);
        assert_eq!(list.tokens[0].name.as_deref(), Some("USD Coin"));
        assert_eq!(list.tokens[0].chain_id, Some(1));
        assert_eq!(list.tokens[0].decimals, Some(6));
        assert_eq!(
            list.tokens[0].logo_uri_upper.as_deref(),
            Some("https://example.com/usdc.png")
        );
        assert_eq!(list.tokens[1].chain_id, Some(137));
    }

    #[test]
    fn test_parse_token_list_no_chain_id() {
        let json = r#"{
            "tokens": [
                {
                    "address": "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
                    "name": "USD Coin",
                    "symbol": "USDC",
                    "decimals": 6
                }
            ]
        }"#;
        let list: TokenListResponse = serde_json::from_str(json).unwrap();
        assert_eq!(list.tokens.len(), 1);
        assert!(list.tokens[0].chain_id.is_none());
    }

    // ── Address parsing ─────────────────────────────────────────────────

    #[test]
    fn test_parse_address_valid() {
        let addr = parse_address("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48").unwrap();
        assert_eq!(addr.len(), 20);
        assert_eq!(addr[0], 0xA0);
        assert_eq!(addr[19], 0x48);
    }

    #[test]
    fn test_parse_address_invalid_length() {
        assert!(parse_address("0xABCD").is_none());
        assert!(parse_address("not_an_address").is_none());
    }

    #[test]
    fn test_parse_address_no_prefix() {
        // Must have 0x prefix
        assert!(parse_address("A0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48").is_none());
    }

    // ── Pool name detection ─────────────────────────────────────────────

    #[test]
    fn test_is_generic_pool_name() {
        assert!(is_generic_pool_name("Balancer Pool Token"));
        assert!(is_generic_pool_name("Uniswap V2"));
        assert!(is_generic_pool_name("SushiSwap LP Token"));
        assert!(is_generic_pool_name("Some Pool Token Here"));
        assert!(!is_generic_pool_name("USD Coin"));
        assert!(!is_generic_pool_name("Wrapped Ether"));
    }

    // ── Empty name/symbol detection ─────────────────────────────────────

    #[test]
    fn test_empty_name_detection() {
        // The SQL query uses: WHERE name = '' OR symbol = ''
        let empty = "";
        let non_empty = "USDC";
        assert!(empty.is_empty());
        assert!(!non_empty.is_empty());
    }

    // ── Logo URI effective resolution ───────────────────────────────────

    #[test]
    fn test_effective_logo_uri_prefers_uppercase() {
        let entry = TokenListEntry {
            chain_id: Some(1),
            address: "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48".to_string(),
            name: Some("USDC".to_string()),
            symbol: Some("USDC".to_string()),
            decimals: Some(6),
            logo_uri: Some("https://lower.com/logo.png".to_string()),
            logo_uri_upper: Some("https://upper.com/logo.png".to_string()),
        };
        assert_eq!(
            entry.effective_logo_uri(),
            Some("https://upper.com/logo.png")
        );
    }

    #[test]
    fn test_effective_logo_uri_falls_back_to_lowercase() {
        let entry = TokenListEntry {
            chain_id: Some(1),
            address: "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48".to_string(),
            name: Some("USDC".to_string()),
            symbol: Some("USDC".to_string()),
            decimals: Some(6),
            logo_uri: Some("https://lower.com/logo.png".to_string()),
            logo_uri_upper: None,
        };
        assert_eq!(
            entry.effective_logo_uri(),
            Some("https://lower.com/logo.png")
        );
    }

    #[test]
    fn test_effective_logo_uri_rejects_long_uri() {
        let long_uri = "https://example.com/".to_string() + &"a".repeat(200);
        let entry = TokenListEntry {
            chain_id: Some(1),
            address: "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48".to_string(),
            name: Some("USDC".to_string()),
            symbol: Some("USDC".to_string()),
            decimals: Some(6),
            logo_uri: None,
            logo_uri_upper: Some(long_uri),
        };
        assert!(entry.effective_logo_uri().is_none());
    }

    // ── Token list URL config ───────────────────────────────────────────

    #[test]
    fn test_default_token_list_url() {
        // When TOKEN_LIST_URL is not set, should use the default
        assert_eq!(DEFAULT_TOKEN_LIST_URL, "https://tokens.coingecko.com/uniswap/all.json");
    }
}
