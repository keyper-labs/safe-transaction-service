//! Equivalent of Django's `manage.py setup_service`.
//!
//! Seeds the database with SafeMasterCopy and ProxyFactory records so the
//! indexer knows which contracts to watch. Also initializes the ERC20/721
//! indexing status cursor.
//!
//! Two modes:
//! 1. **Config file** (`--config-file path.json`): reads master copies and
//!    proxy factories from a JSON file. Useful for custom/private chains.
//! 2. **Auto-detect** (default): uses canonical Safe deployment addresses
//!    (deterministic CREATE2, same on all EVM chains) and checks on-chain
//!    with `eth_getCode` whether each address is actually deployed.

use std::sync::Arc;

use anyhow::Context;
use sqlx::PgPool;

use indexer::provider::RpcClient;

// ── Canonical Safe deployment addresses ─────────────────────────────────────
// These are deterministic (CREATE2) addresses from @safe-global/safe-deployments.
// They are the same on every EVM chain, though not all are deployed everywhere.

struct MasterCopyDef {
    address: &'static str,
    version: &'static str,
    l2: bool,
}

struct ProxyFactoryDef {
    address: &'static str,
}

/// Well-known Safe singleton (master copy) addresses.
const CANONICAL_MASTER_COPIES: &[MasterCopyDef] = &[
    // Safe v1.1.1
    MasterCopyDef {
        address: "0x34CfAC646f301356fAa8B21e94227e3583Fe3F5F",
        version: "1.1.1",
        l2: false,
    },
    // Safe v1.3.0
    MasterCopyDef {
        address: "0xd9Db270c1B5E3Bd161E8c8503c55cEABeE709552",
        version: "1.3.0",
        l2: false,
    },
    MasterCopyDef {
        address: "0x3E5c63644E683549055b9Be8653de26E0B4CD36E",
        version: "1.3.0+L2",
        l2: true,
    },
    // Safe v1.3.0 — alternative deployments (EIP-155 / canonical factories)
    MasterCopyDef {
        address: "0x69f4D1788e39c87893C980c06EdF4b7f686e2938",
        version: "1.3.0",
        l2: false,
    },
    MasterCopyDef {
        address: "0xfb1bffC9d739B8D520DaF37dF666da4C687191EA",
        version: "1.3.0+L2",
        l2: true,
    },
    // Safe v1.4.1
    MasterCopyDef {
        address: "0x41675C099F32341bf84BFc5382aF534df5C7461a",
        version: "1.4.1",
        l2: false,
    },
    MasterCopyDef {
        address: "0x29fcB43b46531BcA003ddC8FCB67FFE91900C762",
        version: "1.4.1+L2",
        l2: true,
    },
];

/// Well-known Safe proxy factory addresses.
const CANONICAL_PROXY_FACTORIES: &[ProxyFactoryDef] = &[
    // v1.1.1
    ProxyFactoryDef {
        address: "0x76E2cFc1F5Fa8F6a5b3fC4c8F4788F0116861F9B",
    },
    // v1.3.0
    ProxyFactoryDef {
        address: "0xa6B71E26C5e0845f74c812102Ca7114b6a896AB2",
    },
    // v1.3.0 — alternative (EIP-155)
    ProxyFactoryDef {
        address: "0xC22834581EbC8527d974F8a1c97E1bEA4EF910BC",
    },
    // v1.4.0
    ProxyFactoryDef {
        address: "0x4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67",
    },
];

// ── JSON config file format ─────────────────────────────────────────────────

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct SetupConfig {
    #[serde(default)]
    pub master_copies: Vec<MasterCopyEntry>,
    #[serde(default)]
    pub proxy_factories: Vec<ProxyFactoryEntry>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct MasterCopyEntry {
    pub address: String,
    pub initial_block_number: i32,
    pub version: String,
    #[serde(default)]
    pub l2: bool,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ProxyFactoryEntry {
    pub address: String,
    pub initial_block_number: i32,
}

// ── Implementation ──────────────────────────────────────────────────────────

/// Run the setup-service command.
///
/// If `config_file` is provided, reads deployment data from JSON.
/// Otherwise auto-detects canonical addresses on-chain.
pub async fn run(
    pool: &PgPool,
    rpc: &Arc<RpcClient>,
    config_file: Option<&str>,
    l2_mode: bool,
) -> anyhow::Result<()> {
    if let Some(path) = config_file {
        tracing::info!(path, "loading deployment config from file");
        let content = tokio::fs::read_to_string(path)
            .await
            .context("failed to read config file")?;
        let config: SetupConfig =
            serde_json::from_str(&content).context("failed to parse config JSON")?;
        setup_from_config(pool, &config).await?;
    } else {
        tracing::info!("auto-detecting canonical Safe deployments on-chain");
        setup_auto_detect(pool, rpc).await?;
    }

    // Initialize ERC20/721 indexing status
    setup_erc20_indexing(pool, l2_mode).await?;

    // Verify we have at least some records
    let mc_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_safemastercopy")
            .fetch_one(pool)
            .await?;
    let pf_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM history_proxyfactory")
            .fetch_one(pool)
            .await?;

    if mc_count == 0 || pf_count == 0 {
        tracing::warn!(
            master_copies = mc_count,
            proxy_factories = pf_count,
            "setup-service: no SafeMasterCopy or ProxyFactory records found! \
             The indexer will not scan any contracts. Use --config-file to provide \
             chain-specific deployment addresses."
        );
    } else {
        tracing::info!(
            master_copies = mc_count,
            proxy_factories = pf_count,
            "setup-service: complete"
        );
    }

    Ok(())
}

/// Seed from a user-provided JSON config file.
async fn setup_from_config(pool: &PgPool, config: &SetupConfig) -> anyhow::Result<()> {
    for mc in &config.master_copies {
        upsert_master_copy(pool, &mc.address, mc.initial_block_number, &mc.version, mc.l2)
            .await?;
    }
    for pf in &config.proxy_factories {
        upsert_proxy_factory(pool, &pf.address, pf.initial_block_number).await?;
    }
    Ok(())
}

/// Auto-detect canonical addresses by checking `eth_getCode` on-chain.
async fn setup_auto_detect(pool: &PgPool, rpc: &Arc<RpcClient>) -> anyhow::Result<()> {
    // Check master copies
    for def in CANONICAL_MASTER_COPIES {
        if is_contract(rpc, def.address).await? {
            tracing::info!(
                address = def.address,
                version = def.version,
                l2 = def.l2,
                "found deployed Safe singleton"
            );
            // initial_block_number = 0 since we can't determine deployment block
            // from eth_getCode alone. The indexer will scan from block 0 or
            // the user can update via --config-file with exact block numbers.
            upsert_master_copy(pool, def.address, 0, def.version, def.l2).await?;
        } else {
            tracing::debug!(
                address = def.address,
                version = def.version,
                "canonical singleton not deployed on this chain"
            );
        }
    }

    // Check proxy factories
    for def in CANONICAL_PROXY_FACTORIES {
        if is_contract(rpc, def.address).await? {
            tracing::info!(address = def.address, "found deployed proxy factory");
            upsert_proxy_factory(pool, def.address, 0).await?;
        } else {
            tracing::debug!(
                address = def.address,
                "canonical proxy factory not deployed on this chain"
            );
        }
    }

    Ok(())
}

/// Check if an address has code deployed (is a contract, not an EOA).
async fn is_contract(rpc: &Arc<RpcClient>, address: &str) -> anyhow::Result<bool> {
    let result = rpc
        .call_raw("eth_getCode", serde_json::json!([address, "latest"]))
        .await
        .context("eth_getCode failed")?;

    let code = result.as_str().unwrap_or("0x");
    // An EOA returns "0x" or "0x0"; a contract returns the bytecode
    Ok(code.len() > 2 && code != "0x0")
}

/// Insert or update a SafeMasterCopy record (upsert by address).
async fn upsert_master_copy(
    pool: &PgPool,
    address: &str,
    initial_block_number: i32,
    version: &str,
    l2: bool,
) -> anyhow::Result<()> {
    let addr_hex = address.strip_prefix("0x").unwrap_or(address);
    let addr_bytes = hex::decode(addr_hex).context("invalid master copy address hex")?;

    sqlx::query(
        "INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2) \
         VALUES ($1, $2, $2, $3, '', $4) \
         ON CONFLICT (address) DO UPDATE SET \
           version = EXCLUDED.version, \
           l2 = EXCLUDED.l2 \
         WHERE history_safemastercopy.version = '' OR history_safemastercopy.version IS NULL",
    )
    .bind(&addr_bytes)
    .bind(initial_block_number)
    .bind(version)
    .bind(l2)
    .execute(pool)
    .await
    .context("failed to upsert master copy")?;

    Ok(())
}

/// Insert or ignore a ProxyFactory record.
async fn upsert_proxy_factory(
    pool: &PgPool,
    address: &str,
    initial_block_number: i32,
) -> anyhow::Result<()> {
    let addr_hex = address.strip_prefix("0x").unwrap_or(address);
    let addr_bytes = hex::decode(addr_hex).context("invalid proxy factory address hex")?;

    sqlx::query(
        "INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number) \
         VALUES ($1, $2, $2) \
         ON CONFLICT (address) DO NOTHING",
    )
    .bind(&addr_bytes)
    .bind(initial_block_number)
    .execute(pool)
    .await
    .context("failed to upsert proxy factory")?;

    Ok(())
}

/// Initialize ERC20/721 indexing status if the current block cursor is behind
/// the earliest SafeMasterCopy deployment block.
///
/// Mirrors Django's `_setup_erc20_indexing()`.
async fn setup_erc20_indexing(pool: &PgPool, l2_mode: bool) -> anyhow::Result<()> {
    // Find the minimum initial_block_number across master copies
    let min_block: Option<i32> = if l2_mode {
        sqlx::query_scalar(
            "SELECT MIN(initial_block_number) FROM history_safemastercopy WHERE l2 = TRUE",
        )
        .fetch_one(pool)
        .await?
    } else {
        sqlx::query_scalar("SELECT MIN(initial_block_number) FROM history_safemastercopy")
            .fetch_one(pool)
            .await?
    };

    let target_block = min_block.unwrap_or(0);

    // indexing_type = 0 means ERC20/721 events
    // shard_id = 0 for the default/initial shard
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT block_number FROM history_indexingstatus \
         WHERE indexing_type = 0 AND shard_id = 0",
    )
    .fetch_optional(pool)
    .await?;

    match current {
        Some(block) if block >= target_block => {
            tracing::info!(
                current_block = block,
                target_block,
                "ERC20 indexing status already at or ahead of master copy deployment"
            );
        }
        Some(block) => {
            sqlx::query(
                "UPDATE history_indexingstatus SET block_number = $1 \
                 WHERE indexing_type = 0 AND shard_id = 0",
            )
            .bind(target_block)
            .execute(pool)
            .await?;
            tracing::info!(
                old_block = block,
                new_block = target_block,
                "updated ERC20 indexing status to match master copy deployment"
            );
        }
        None => {
            sqlx::query(
                "INSERT INTO history_indexingstatus (indexing_type, shard_id, block_number) \
                 VALUES (0, 0, $1) \
                 ON CONFLICT (indexing_type, shard_id) DO NOTHING",
            )
            .bind(target_block)
            .execute(pool)
            .await?;
            tracing::info!(
                block = target_block,
                "initialized ERC20 indexing status"
            );
        }
    }

    Ok(())
}
