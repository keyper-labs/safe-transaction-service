use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use apalis::prelude::Data;

use common::config::AppConfig;
use common::lock::DistributedLock;
use indexer::block_range::BlockRangeConfig;
use indexer::indexers::erc20::Erc20EventsIndexer;
use indexer::indexers::safe_events::SafeEventsIndexer;
use indexer::indexers::proxy_factory::ProxyFactoryIndexer;
use indexer::provider::{RpcClient, parse_hex_u64};

/// Shared state injected into every job handler via `Data<WorkerState>`.
#[derive(Clone)]
pub struct WorkerState {
    pub pool: PgPool,
    pub config: Arc<AppConfig>,
    /// RPC client for blockchain queries. `None` when `ETHEREUM_NODE_URL` is not set.
    pub rpc: Option<Arc<RpcClient>>,
    /// Redis client for distributed locking.
    pub redis: redis::Client,
}

impl std::fmt::Debug for WorkerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerState")
            .field("pool_size", &self.pool.size())
            .field("has_rpc", &self.rpc.is_some())
            .finish()
    }
}

// ── Job types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexSafeEventsJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexErc20EventsJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexNewProxiesJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckReorgsJob;

// ── Handlers ────────────────────────────────────────────────────────────────

pub async fn index_safe_events(
    _job: IndexSafeEventsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "index_safe_events",
        Duration::from_secs(300),
    );
    let result = lock.run_exclusive(|| async {
        if !state.config.eth_l2_network {
            tracing::debug!("index_safe_events: skipped (not in L2 mode)");
            return Ok(());
        }

        let Some(ref rpc) = state.rpc else {
            tracing::warn!("index_safe_events: no RPC client configured (ETHEREUM_NODE_URL not set)");
            return Ok(());
        };

        // Query known Safe addresses from the database.
        let addresses: Vec<String> = sqlx::query_scalar(
            "SELECT encode(address, 'hex') FROM history_safecontract LIMIT 1000",
        )
        .fetch_all(&state.pool)
        .await
        .map_err(|e| format!("failed to fetch Safe addresses: {e}"))?
        .into_iter()
        .map(|hex: String| format!("0x{hex}"))
        .collect();

        if addresses.is_empty() {
            tracing::debug!("index_safe_events: no Safe contracts to index");
            return Ok(());
        }

        let indexer = SafeEventsIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            config: BlockRangeConfig {
                block_process_limit: 10_000,
                confirmations: state.config.eth_reorg_blocks,
                ..Default::default()
            },
        };

        // Determine the block range to scan.
        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;

        // Fetch the last scanned block from indexing status (type 1 = safe events).
        let last_scanned: Option<i32> = sqlx::query_scalar(
            "SELECT block_number FROM history_indexingstatus WHERE indexing_type = 1",
        )
        .fetch_optional(&state.pool)
        .await
        .map_err(|e| format!("failed to query safe events last block: {e}"))?;
        let last_scanned = last_scanned.unwrap_or(0) as u64;

        let Some((from, to)) = indexer.config.next_range(last_scanned, current_block) else {
            tracing::debug!("index_safe_events: already up to date");
            return Ok(());
        };

        let logs = indexer
            .find_safe_logs(&addresses, from, to)
            .await
            .map_err(|e| e.to_string())?;

        // Wrap all event inserts + scan progress in a single transaction so
        // that process_decoded_txs never sees a partial set of events.
        let mut tx = state.pool.begin().await
            .map_err(|e| format!("failed to begin transaction: {e}"))?;

        // Fetch block timestamps per unique block number to avoid redundant RPC calls
        let mut block_timestamps = HashMap::new();
        for log in &logs {
            let bn = parse_hex_u64(&log.block_number).unwrap_or(0);
            if !block_timestamps.contains_key(&bn) {
                block_timestamps.insert(bn, indexer.fetch_block_timestamp(bn).await);
            }
        }

        let mut processed = 0usize;
        for log in &logs {
            let bn = parse_hex_u64(&log.block_number).unwrap_or(0);
            let ts = block_timestamps.get(&bn).copied().unwrap_or_else(chrono::Utc::now);
            indexer
                .process_log(log, ts, &mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            processed += 1;
        }

        // Advance scan progress so the next run continues where we left off.
        sqlx::query(
            "INSERT INTO history_indexingstatus (indexing_type, block_number) \
             VALUES (1, $1) \
             ON CONFLICT (indexing_type) DO UPDATE SET block_number = $1",
        )
        .bind((to + 1) as i32)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("failed to update safe events scan progress: {e}"))?;

        tx.commit().await
            .map_err(|e| format!("failed to commit transaction: {e}"))?;

        tracing::info!(from, to, logs = logs.len(), processed, "index_safe_events: completed scan");
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("index_safe_events: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

pub async fn index_erc20_events(
    _job: IndexErc20EventsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "index_erc20_events",
        Duration::from_secs(300),
    );
    let result = lock.run_exclusive(|| async {
        let Some(ref rpc) = state.rpc else {
            tracing::warn!("index_erc20_events: no RPC client configured (ETHEREUM_NODE_URL not set)");
            return Ok(());
        };

        let indexer = Erc20EventsIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            config: BlockRangeConfig {
                block_process_limit: 10_000,
                confirmations: state.config.eth_reorg_blocks,
                ..Default::default()
            },
        };

        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;
        let last_scanned = indexer
            .get_last_scanned_block()
            .await
            .map_err(|e| e.to_string())?;

        let Some((from, to)) = indexer.config.next_range(last_scanned, current_block) else {
            tracing::debug!("index_erc20_events: already up to date");
            return Ok(());
        };

        let logs = indexer
            .find_transfer_logs(from, to)
            .await
            .map_err(|e| e.to_string())?;

        let inserted = indexer
            .process_logs(logs)
            .await
            .map_err(|e| e.to_string())?;

        // Update the indexing status so the next run picks up where we left off.
        indexer
            .update_last_scanned_block(to)
            .await
            .map_err(|e| e.to_string())?;

        tracing::info!(from, to, inserted, "index_erc20_events: completed scan");
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("index_erc20_events: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

pub async fn index_new_proxies(
    _job: IndexNewProxiesJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "index_new_proxies",
        Duration::from_secs(300),
    );
    let result = lock.run_exclusive(|| async {
        let Some(ref rpc) = state.rpc else {
            tracing::warn!("index_new_proxies: no RPC client configured (ETHEREUM_NODE_URL not set)");
            return Ok(());
        };

        // Fetch ProxyFactory addresses from the database.
        let factory_addresses: Vec<String> = sqlx::query_scalar(
            "SELECT encode(address, 'hex') FROM history_proxyfactory WHERE tx_block_number IS NOT NULL LIMIT 100",
        )
        .fetch_all(&state.pool)
        .await
        .map_err(|e| format!("failed to fetch ProxyFactory addresses: {e}"))?
        .into_iter()
        .map(|hex: String| format!("0x{hex}"))
        .collect();

        if factory_addresses.is_empty() {
            tracing::debug!("index_new_proxies: no ProxyFactory contracts to monitor");
            return Ok(());
        }

        let indexer = ProxyFactoryIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            addresses: factory_addresses,
            config: BlockRangeConfig {
                block_process_limit: 10_000,
                confirmations: state.config.eth_reorg_blocks,
                ..Default::default()
            },
        };

        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;

        // Fetch last scanned block for proxy factory indexing.
        // tx_block_number is INTEGER (INT4), so decode as i32 then widen to u64.
        let last_scanned: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MIN(tx_block_number), 0) FROM history_proxyfactory WHERE tx_block_number IS NOT NULL",
        )
        .fetch_one(&state.pool)
        .await
        .map_err(|e| format!("failed to query proxy factory last block: {e}"))?;
        let last_scanned = last_scanned as u64;

        let Some((from, to)) = indexer.config.next_range(last_scanned, current_block) else {
            tracing::debug!("index_new_proxies: already up to date");
            return Ok(());
        };

        let logs = indexer.find_logs(from, to).await.map_err(|e| e.to_string())?;
        let processed = indexer.process_logs(logs).await.map_err(|e| e.to_string())?;

        // Advance scan progress so the next run continues where we left off.
        sqlx::query(
            "UPDATE history_proxyfactory SET tx_block_number = $1 WHERE tx_block_number < $1",
        )
        .bind(to as i32)
        .execute(&state.pool)
        .await
        .map_err(|e| format!("failed to update proxy factory scan progress: {e}"))?;

        tracing::info!(from, to, processed, "index_new_proxies: completed scan");
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("index_new_proxies: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

pub async fn check_reorgs(
    _job: CheckReorgsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock = DistributedLock::new(
        state.redis.clone(),
        "check_reorgs",
        Duration::from_secs(600),
    );
    let result = lock.run_exclusive(|| async {
        let Some(ref rpc) = state.rpc else {
            tracing::warn!("check_reorgs: no RPC client configured (ETHEREUM_NODE_URL not set)");
            return Ok(());
        };

        let service = indexer::reorg::ReorgService {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            eth_reorg_blocks: state.config.eth_reorg_blocks,
            eth_reorg_rewind_blocks: 10,
        };

        match service.run().await {
            Ok(Some(block)) => {
                tracing::info!(reorg_block = block, "check_reorgs: reorg detected and recovered");
                Ok(())
            }
            Ok(None) => {
                tracing::debug!("check_reorgs: no reorg detected");
                Ok(())
            }
            Err(e) => {
                tracing::error!(error = %e, "check_reorgs: failed");
                Err(e.to_string())
            }
        }
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("check_reorgs: skipped (lock held by another instance)");
            Ok(())
        }
    }
}
