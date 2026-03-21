use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use apalis::prelude::Data;

use common::config::AppConfig;
use common::events::EventPublisher;
use common::lock::{DistributedLock, sharded_lock_name};
use common::repositories::indexing_status::IndexingStatusRepo;
use common::types::saturating_i32;
use indexer::block_range::{AdaptiveThresholds, BlockRangeConfig, sharded_redis_key, helper_redis_key, load_helper_cursor, save_helper_cursor};
use indexer::cache::{BlockTimestampCache, ProcessedLogCache, SafeAddressCache};
use indexer::indexers::erc20::Erc20EventsIndexer;
use indexer::indexers::internal_tx::InternalTxIndexer;
use indexer::indexers::safe_events::SafeEventsIndexer;
use indexer::indexers::proxy_factory::ProxyFactoryIndexer;
use indexer::indexers::events::{extract_proxy_from_creation, is_proxy_creation_topic};
use indexer::provider::{RpcClient, parse_hex_u64};
use indexer::tx_enrichment;

/// Shared state injected into every job handler via `Data<WorkerState>`.
#[derive(Clone)]
pub struct WorkerState {
    pub pool: PgPool,
    pub config: Arc<AppConfig>,
    /// RPC client for blockchain queries. `None` when `ETHEREUM_NODE_URL` is not set.
    pub rpc: Option<Arc<RpcClient>>,
    /// Redis client for distributed locking.
    pub redis: redis::Client,
    /// AMQP event publisher for Safe transaction service events.
    pub event_publisher: Arc<EventPublisher>,
    /// Cached Safe addresses from `history_safecontract` (incremental refresh).
    pub safe_address_cache: SafeAddressCache,
    /// Cached block timestamps (bounded, evicts oldest half when full).
    pub block_timestamp_cache: BlockTimestampCache,
    /// Cached processed (tx_hash, log_index) pairs to skip duplicates.
    pub processed_log_cache: ProcessedLogCache,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexInternalTxsJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckSyncStatusJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReindexMastercopiesLastHoursJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReindexErc20LastHoursJob;

/// Manual reindex job — triggered via CLI, not cron.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReindexMasterCopiesJob {
    pub from_block: u64,
}

impl Default for ReindexMasterCopiesJob {
    fn default() -> Self {
        Self { from_block: 0 }
    }
}

/// Manual reindex job — triggered via CLI, not cron.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReindexErc20EventsJob {
    pub from_block: u64,
}

impl Default for ReindexErc20EventsJob {
    fn default() -> Self {
        Self { from_block: 0 }
    }
}

// ── Handlers ────────────────────────────────────────────────────────────────

pub async fn index_safe_events(
    _job: IndexSafeEventsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock_name = sharded_lock_name("index_safe_events", state.config.worker_shard_id, state.config.total_shards);
    let lock = DistributedLock::new(
        state.redis.clone(),
        &lock_name,
        Duration::from_secs(state.config.task_lock_timeout_secs),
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

        // Use the in-memory cache for Safe addresses (incremental refresh).
        let mut addresses: Vec<String> = state
            .safe_address_cache
            .get_hex_addresses(&state.pool)
            .await
            .map_err(|e| format!("failed to fetch Safe addresses: {e}"))?;

        // Also include ProxyFactory addresses so we catch ProxyCreation events.
        // This mirrors Django's SafeEventsIndexer which monitors both Safe
        // addresses and factory addresses (via IGNORE_ADDRESSES_ON_LOG_FILTER=True,
        // which effectively includes all addresses including factories).
        let factory_addresses: Vec<String> = sqlx::query_scalar(
            "SELECT encode(address, 'hex') FROM history_proxyfactory WHERE tx_block_number IS NOT NULL LIMIT 100",
        )
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|hex: String| format!("0x{hex}"))
        .collect();

        for fa in &factory_addresses {
            if !addresses.contains(fa) {
                addresses.push(fa.clone());
            }
        }

        if addresses.is_empty() {
            tracing::debug!("index_safe_events: no Safe contracts to index");
            return Ok(());
        }

        let redis_key = sharded_redis_key("safe_events", state.config.worker_shard_id, state.config.total_shards);
        let mut config = BlockRangeConfig {
            block_process_limit: state.config.eth_events_block_process_limit,
            block_process_limit_max: state.config.eth_events_block_process_limit_max,
            confirmations: state.config.eth_reorg_blocks,
            blocks_to_reindex_again: state.config.eth_events_blocks_to_reindex_again,
            updated_blocks_behind: state.config.eth_events_updated_block_behind,
        };
        config.load_adaptive_limit(&state.redis, &redis_key).await;

        let indexer = SafeEventsIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            config: config.clone(),
            event_publisher: Some(state.event_publisher.clone()),
            chain_id: state.config.chain_id.clone(),
        };

        // Determine the block range to scan.
        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;

        // Fetch the last scanned block from indexing status (type 1 = safe events).
        let shard_id = state.config.worker_shard_id as i64;
        let repo = IndexingStatusRepo { pool: &state.pool };
        let last_scanned = repo.get_block_number(1, shard_id)
            .await
            .map_err(|e| format!("failed to query safe events last block: {e}"))?
            .unwrap_or(0) as u64;

        // Cap batch size on first scan to avoid hanging eth_getLogs on dense mid-chain blocks.
        if last_scanned == 0 && state.config.total_shards > 1 {
            config.block_process_limit = config.block_process_limit.min(state.config.shard_initial_batch);
        }

        // Determine if we scan our own range or help another shard (work-stealing).
        // Work-stealing triggers when: (a) next_range_sharded returns None, or
        // (b) the returned range is tiny (at chain head) and another shard is behind.
        let (from, to, is_helping) = 'range: {
            let normal_range = config.next_range_sharded(last_scanned, current_block, state.config.worker_shard_id, state.config.total_shards);

            // Check if we should try work-stealing.
            let should_try_steal = state.config.total_shards > 1 && match normal_range {
                None => true,
                Some((f, t)) => (t - f + 1) <= config.updated_blocks_behind,
            };

            if should_try_steal {
                let behind = repo.find_most_behind_shard(1, shard_id)
                    .await
                    .map_err(|e| format!("failed to find behind shard: {e}"))?;

                if let Some((behind_shard_id, behind_block)) = behind {
                    let helper_key = helper_redis_key("safe_events", state.config.worker_shard_id);
                    let helper_cursor = load_helper_cursor(&state.redis, &helper_key).await;

                    if let Some((sf, st)) = config.work_stealing_range(
                        helper_cursor, behind_block as u64, current_block,
                        behind_shard_id as u64, state.config.total_shards,
                    ) {
                        tracing::info!(
                            from = sf, to = st,
                            behind_shard = behind_shard_id, behind_block, helper_cursor,
                            "index_safe_events: work-stealing from shard {}",
                            behind_shard_id
                        );
                        break 'range (sf, st, true);
                    }
                }
            }

            // No work-stealing available — use normal range or return.
            match normal_range {
                Some((f, t)) => (f, t, false),
                None => {
                    tracing::debug!("index_safe_events: already up to date");
                    return Ok(());
                }
            }
        };

        let start = std::time::Instant::now();

        let scan_result: Result<(), String> = async {
            let logs = indexer
                .find_safe_logs(&addresses, from, to)
                .await
                .map_err(|e| e.to_string())?;

            // Wrap all event inserts + scan progress in a single transaction so
            // that process_decoded_txs never sees a partial set of events.
            let mut tx = state.pool.begin().await
                .map_err(|e| format!("failed to begin transaction: {e}"))?;

            if !is_helping {
                // Defensive: re-check progress inside the transaction with a row lock
                // to prevent duplicate processing if two cron ticks race.
                // Skip for work-stealing since we don't touch the DB cursor.
                //
                // Compare against `to` (not `from`) because `from` may be rewound
                // by `blocks_to_reindex_again` for reorg safety. The rewind means
                // `from` can be LESS than `db_block` even for valid new scans.
                // What we actually need to check is: "has this entire range already
                // been committed?" — which is `db_block >= to`.
                let db_block = IndexingStatusRepo::get_block_number_for_update(&mut *tx, 1, shard_id)
                    .await
                    .map_err(|e| format!("failed to re-check safe events block: {e}"))?
                    .unwrap_or(0) as u64;
                if db_block >= to {
                    tracing::warn!(from, to, db_block, "index_safe_events: range already processed, skipping duplicate");
                    return Ok(());
                }
            }

            // Fetch block timestamps per unique block number, checking in-memory cache first.
            let mut block_timestamps = HashMap::new();
            for log in &logs {
                let bn = parse_hex_u64(&log.block_number).unwrap_or(0);
                if !block_timestamps.contains_key(&bn) {
                    let ts = if let Some(cached) = state.block_timestamp_cache.get(bn).await {
                        cached
                    } else {
                        match indexer.fetch_block_timestamp(bn).await {
                            Ok(fetched) => {
                                state.block_timestamp_cache.insert(bn, fetched).await;
                                fetched
                            }
                            Err(e) => {
                                tracing::error!(
                                    block = bn,
                                    error = %e,
                                    "index_safe_events: could not fetch block timestamp after retries, aborting batch"
                                );
                                return Err(e.to_string().into());
                            }
                        }
                    };
                    block_timestamps.insert(bn, ts);
                }
            }

            // Post-filter: only process logs from known Safe or factory addresses.
            // Since IGNORE_ADDRESSES_ON_LOG_FILTER=True (no address filter in eth_getLogs),
            // we receive logs from ALL contracts matching Safe event topics. We must
            // discard logs from non-Safe, non-factory addresses.
            //
            // ProxyCreation logs come from factory addresses and create new SafeContract
            // entries. After processing a ProxyCreation log, the new Safe's address is
            // added to known_safe_addrs so its events later in the same batch are processed.
            let mut known_safe_addrs: std::collections::HashSet<String> = addresses
                .iter()
                .map(|a| a.to_lowercase())
                .collect();

            // DEBUG: log cache size and check for specific address
            tracing::debug!(
                known_addrs = known_safe_addrs.len(),
                has_ee20 = known_safe_addrs.contains("0xee20ace3afc5f751b9c01dc43a24ce2cf669c812"),
                "index_safe_events: post-filter built"
            );

            // ── Enrich EthereumTx rows BEFORE processing events (match Django) ──
            // Collect unique tx hashes from logs that will be processed (known Safe
            // or ProxyCreation). Fetch full tx + receipt data from RPC, insert
            // complete EthereumTx rows so process_log never needs stubs.
            {
                let mut seen_hashes = std::collections::HashSet::new();
                let unique_tx_hashes: Vec<String> = logs
                    .iter()
                    .filter(|log| {
                        let log_addr = log.address.to_lowercase();
                        let topic0 = log.topics.first().map(String::as_str).unwrap_or("");
                        is_proxy_creation_topic(topic0) || known_safe_addrs.contains(&log_addr)
                    })
                    .filter_map(|log| {
                        if seen_hashes.insert(log.transaction_hash.clone()) {
                            Some(log.transaction_hash.clone())
                        } else {
                            None
                        }
                    })
                    .collect();

                if !unique_tx_hashes.is_empty() {
                    tracing::debug!(
                        total_hashes = unique_tx_hashes.len(),
                        from, to,
                        sample_hash = %unique_tx_hashes.first().unwrap_or(&String::new()),
                        "index_safe_events: starting EthereumTx enrichment"
                    );
                    let enrich_start = std::time::Instant::now();
                    match tx_enrichment::enrich_tx_hashes(&state.pool, rpc, &unique_tx_hashes).await {
                        Ok(enriched) => {
                            let enrich_ms = enrich_start.elapsed().as_millis() as u64;
                            let already_known = unique_tx_hashes.len() - enriched;
                            tracing::info!(
                                total_hashes = unique_tx_hashes.len(),
                                enriched,
                                already_known,
                                enrich_ms,
                                "index_safe_events: EthereumTx enrichment done"
                            );
                        }
                        Err(e) => {
                            tracing::error!(
                                error = %e,
                                total_hashes = unique_tx_hashes.len(),
                                from, to,
                                "index_safe_events: EthereumTx enrichment FAILED, skipping batch"
                            );
                            return Err(format!("EthereumTx enrichment failed: {e}"));
                        }
                    }
                } else {
                    tracing::debug!(from, to, "index_safe_events: no relevant tx hashes to enrich");
                }
            }

            let mut processed = 0usize;
            let mut skipped = 0usize;
            for log in &logs {
                let log_addr = log.address.to_lowercase();
                let topic0 = log.topics.first().map(String::as_str).unwrap_or("");

                // Always process ProxyCreation events (from factory addresses).
                // After processing, the new Safe address will be added to the set.
                let is_proxy_creation = is_proxy_creation_topic(topic0);

                if !is_proxy_creation && !known_safe_addrs.contains(&log_addr) {
                    // DEBUG: log first few skipped addresses to identify the pattern
                    if skipped < 3 {
                        tracing::debug!(log_addr, "index_safe_events: skipping unknown address");
                    }
                    skipped += 1;
                    continue;
                }

                let bn = parse_hex_u64(&log.block_number).unwrap_or(0);
                let ts = block_timestamps.get(&bn).copied().expect("block timestamp must be pre-fetched");
                indexer
                    .process_log(log, ts, &mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                processed += 1;

                // If this was a ProxyCreation event, the new Safe's address was just
                // inserted into history_safecontract. Add it to our known set so that
                // events for this Safe later in the same batch are NOT skipped.
                if is_proxy_creation {
                    if let Some((proxy_bytes, _)) = extract_proxy_from_creation(log) {
                        let proxy_hex = format!("0x{}", hex::encode(&proxy_bytes));
                        known_safe_addrs.insert(proxy_hex);
                    }
                }
            }

            // Advance master copy tx_block_number to match scan progress.
            // Mirrors Python SafeEventsIndexer which updates SafeMasterCopy.tx_block_number
            // after each cycle via the EthereumIndexer base class.
            sqlx::query(
                "UPDATE history_safemastercopy SET tx_block_number = $1 \
                 WHERE l2 = true AND tx_block_number < $1",
            )
            .bind(saturating_i32(to + 1))
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("failed to update master copy tx_block_number: {e}"))?;

            if is_helping {
                // Work-stealing: advance helper cursor in Redis (not the main DB cursor).
                let helper_key = helper_redis_key("safe_events", state.config.worker_shard_id);
                save_helper_cursor(&state.redis, &helper_key, to).await;
            } else {
                // Normal scan: advance the main DB cursor.
                IndexingStatusRepo::upsert_block_number_with_executor(&mut *tx, 1, shard_id, (to + 1) as i64)
                    .await
                    .map_err(|e| format!("failed to update safe events scan progress: {e}"))?;
            }

            tx.commit().await
                .map_err(|e| format!("failed to commit transaction: {e}"))?;

            let elapsed_ms = start.elapsed().as_millis() as u64;
            config.adjust_limit_with_thresholds(elapsed_ms, &AdaptiveThresholds {
                halve_ms: state.config.shard_adaptive_halve_ms,
                shrink_ms: state.config.shard_adaptive_shrink_ms,
                grow_ms: state.config.shard_adaptive_grow_ms,
                double_ms: state.config.shard_adaptive_double_ms,
            });
            config.save_adaptive_limit(&state.redis, &redis_key).await;

            let mode = if is_helping { "work-stealing" } else { "normal" };
            tracing::info!(from, to, total_logs = logs.len(), processed, skipped, elapsed_ms, new_limit = config.block_process_limit, mode, "index_safe_events: completed scan");
            Ok(())
        }.await;

        if let Err(ref e) = scan_result {
            // Shrink adaptive limit on error so the next retry uses a smaller
            // range. Without this, a limit that grew too large stays in Redis
            // and every retry fails with the same error forever.
            config.on_error();
            config.save_adaptive_limit(&state.redis, &redis_key).await;
            tracing::warn!(from, to, new_limit = config.block_process_limit, error = %e, "index_safe_events: error, halved adaptive limit");
        }

        scan_result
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
    let lock_name = sharded_lock_name("index_erc20_events", state.config.worker_shard_id, state.config.total_shards);
    let lock = DistributedLock::new(
        state.redis.clone(),
        &lock_name,
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        let Some(ref rpc) = state.rpc else {
            tracing::warn!("index_erc20_events: no RPC client configured (ETHEREUM_NODE_URL not set)");
            return Ok(());
        };

        let redis_key = sharded_redis_key("erc20_events", state.config.worker_shard_id, state.config.total_shards);
        let mut config = BlockRangeConfig {
            block_process_limit: state.config.eth_erc20_block_process_limit,
            block_process_limit_max: state.config.eth_erc20_block_process_limit_max,
            confirmations: state.config.eth_reorg_blocks,
            blocks_to_reindex_again: state.config.eth_events_blocks_to_reindex_again,
            updated_blocks_behind: state.config.eth_events_updated_block_behind,
        };
        config.load_adaptive_limit(&state.redis, &redis_key).await;

        let indexer = Erc20EventsIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            config: config.clone(),
            event_publisher: Some(state.event_publisher.clone()),
            chain_id: state.config.chain_id.clone(),
        };

        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;
        let shard_id = state.config.worker_shard_id as i64;
        let repo = IndexingStatusRepo { pool: &state.pool };
        let last_scanned = repo.get_block_number(0, shard_id)
            .await
            .map_err(|e| format!("failed to query erc20 last block: {e}"))?
            .unwrap_or(0) as u64;

        // Cap batch size on first scan to avoid hanging eth_getLogs on dense mid-chain blocks.
        if last_scanned == 0 && state.config.total_shards > 1 {
            config.block_process_limit = config.block_process_limit.min(state.config.shard_initial_batch);
        }

        // Determine if we scan our own range or help another shard (work-stealing).
        // Work-stealing triggers when: (a) next_range_sharded returns None, or
        // (b) the returned range is tiny (at chain head) and another shard is behind.
        let (from, to, is_helping) = 'range: {
            let normal_range = config.next_range_sharded(last_scanned, current_block, state.config.worker_shard_id, state.config.total_shards);

            let should_try_steal = state.config.total_shards > 1 && match normal_range {
                None => true,
                Some((f, t)) => (t - f + 1) <= config.updated_blocks_behind,
            };

            if should_try_steal {
                let behind = repo.find_most_behind_shard(0, shard_id)
                    .await
                    .map_err(|e| format!("failed to find behind shard: {e}"))?;

                if let Some((behind_shard_id, behind_block)) = behind {
                    let helper_key = helper_redis_key("erc20_events", state.config.worker_shard_id);
                    let helper_cursor = load_helper_cursor(&state.redis, &helper_key).await;

                    if let Some((sf, st)) = config.work_stealing_range(
                        helper_cursor, behind_block as u64, current_block,
                        behind_shard_id as u64, state.config.total_shards,
                    ) {
                        tracing::info!(
                            from = sf, to = st,
                            behind_shard = behind_shard_id, behind_block, helper_cursor,
                            "index_erc20_events: work-stealing from shard {}",
                            behind_shard_id
                        );
                        break 'range (sf, st, true);
                    }
                }
            }

            match normal_range {
                Some((f, t)) => (f, t, false),
                None => {
                    tracing::debug!("index_erc20_events: already up to date");
                    return Ok(());
                }
            }
        };

        let start = std::time::Instant::now();

        let scan_result: Result<(), String> = async {
            let logs = indexer
                .find_transfer_logs(from, to)
                .await
                .map_err(|e| e.to_string())?;

            // Use cached Safe addresses + block timestamps + processed log dedup.
            let safe_addrs = state
                .safe_address_cache
                .get_addresses(&state.pool)
                .await
                .map_err(|e| e.to_string())?;

            let inserted = indexer
                .process_logs_cached(
                    logs,
                    &safe_addrs,
                    &state.block_timestamp_cache,
                    &state.processed_log_cache,
                )
                .await
                .map_err(|e| e.to_string())?;

            if is_helping {
                // Work-stealing: advance helper cursor in Redis (not the main DB cursor).
                let helper_key = helper_redis_key("erc20_events", state.config.worker_shard_id);
                save_helper_cursor(&state.redis, &helper_key, to).await;
            } else {
                // Normal scan: advance the main DB cursor.
                repo.upsert_block_number(0, shard_id, (to + 1) as i64)
                    .await
                    .map_err(|e| format!("failed to update erc20 scan progress: {e}"))?;
            }

            let elapsed_ms = start.elapsed().as_millis() as u64;
            config.adjust_limit_with_thresholds(elapsed_ms, &AdaptiveThresholds {
                halve_ms: state.config.shard_adaptive_halve_ms,
                shrink_ms: state.config.shard_adaptive_shrink_ms,
                grow_ms: state.config.shard_adaptive_grow_ms,
                double_ms: state.config.shard_adaptive_double_ms,
            });
            config.save_adaptive_limit(&state.redis, &redis_key).await;

            let mode = if is_helping { "work-stealing" } else { "normal" };
            tracing::info!(from, to, inserted, elapsed_ms, new_limit = config.block_process_limit, mode, "index_erc20_events: completed scan");
            Ok(())
        }.await;

        if let Err(ref e) = scan_result {
            config.on_error();
            config.save_adaptive_limit(&state.redis, &redis_key).await;
            tracing::warn!(from, to, new_limit = config.block_process_limit, error = %e, "index_erc20_events: error, halved adaptive limit");
        }

        scan_result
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
    tracing::debug!("index_new_proxies: handler invoked");
    let lock_name = sharded_lock_name("index_new_proxies", state.config.worker_shard_id, state.config.total_shards);
    let lock = DistributedLock::new(
        state.redis.clone(),
        &lock_name,
        Duration::from_secs(state.config.task_lock_timeout_secs),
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

        let redis_key = sharded_redis_key("proxy_factory", state.config.worker_shard_id, state.config.total_shards);
        let mut config = BlockRangeConfig {
            block_process_limit: state.config.eth_proxy_block_process_limit,
            // Env: ETH_PROXY_BLOCK_PROCESS_LIMIT_MAX (default 10,000).
            // Prevents the adaptive limit from growing unbounded and hitting
            // freetier "ranges over 10000 blocks" rejections on public RPCs.
            block_process_limit_max: state.config.eth_proxy_block_process_limit_max,
            confirmations: state.config.eth_reorg_blocks,
            ..Default::default()
        };
        config.load_adaptive_limit(&state.redis, &redis_key).await;

        let indexer = ProxyFactoryIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            addresses: factory_addresses,
            config: config.clone(),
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

        // Cap batch size on first scan to avoid hanging eth_getLogs on dense mid-chain blocks.
        if last_scanned == 0 && state.config.total_shards > 1 {
            config.block_process_limit = config.block_process_limit.min(state.config.shard_initial_batch);
        }

        let Some((from, to)) = config.next_range_sharded(last_scanned, current_block, state.config.worker_shard_id, state.config.total_shards) else {
            tracing::debug!("index_new_proxies: already up to date");
            return Ok(());
        };

        let start = std::time::Instant::now();

        let scan_result: Result<(), String> = async {
            let logs = indexer.find_logs(from, to).await.map_err(|e| e.to_string())?;
            let processed = indexer.process_logs(logs).await.map_err(|e| e.to_string())?;

            // Advance scan progress so the next run continues where we left off.
            sqlx::query(
                "UPDATE history_proxyfactory SET tx_block_number = $1 WHERE tx_block_number < $1",
            )
            .bind(saturating_i32(to))
            .execute(&state.pool)
            .await
            .map_err(|e| format!("failed to update proxy factory scan progress: {e}"))?;

            let elapsed_ms = start.elapsed().as_millis() as u64;
            config.adjust_limit_with_thresholds(elapsed_ms, &AdaptiveThresholds {
                halve_ms: state.config.shard_adaptive_halve_ms,
                shrink_ms: state.config.shard_adaptive_shrink_ms,
                grow_ms: state.config.shard_adaptive_grow_ms,
                double_ms: state.config.shard_adaptive_double_ms,
            });
            config.save_adaptive_limit(&state.redis, &redis_key).await;

            tracing::info!(from, to, processed, elapsed_ms, new_limit = config.block_process_limit, "index_new_proxies: completed scan");
            Ok(())
        }.await;

        if let Err(ref e) = scan_result {
            config.on_error();
            config.save_adaptive_limit(&state.redis, &redis_key).await;
            tracing::warn!(from, to, new_limit = config.block_process_limit, error = %e, "index_new_proxies: error, halved adaptive limit");
        }

        scan_result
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
    // Global lock — check_reorgs operates on shared tables (history_ethereumblock)
    // with no shard-specific filtering, so only one worker should run it at a time.
    // Using a sharded lock caused deadlocks when multiple workers ran concurrently (BUG-1).
    let lock = DistributedLock::new(
        state.redis.clone(),
        "check_reorgs",
        Duration::from_secs(state.config.task_lock_timeout_secs),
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
            eth_reorg_rewind_blocks: state.config.eth_reorg_blocks_batch,
        };

        match service.run().await {
            Ok(Some(block)) => {
                tracing::info!(reorg_block = block, "check_reorgs: reorg detected and recovered");
                // Emit REORG_DETECTED event
                let event = common::events::SafeEvent::ReorgDetected {
                    block_number: block as i64,
                    chain_id: state.config.chain_id.clone(),
                };
                let _ = state.event_publisher.publish(&event).await;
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

/// Index internal transactions using `trace_filter` + `trace_transaction`.
/// Only runs when NOT in L2 mode (requires tracing node).
pub async fn index_internal_txs(
    _job: IndexInternalTxsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock_name = sharded_lock_name("index_internal_txs", state.config.worker_shard_id, state.config.total_shards);
    let lock = DistributedLock::new(
        state.redis.clone(),
        &lock_name,
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        if state.config.eth_l2_network {
            tracing::debug!("index_internal_txs: skipped (L2 mode — no tracing)");
            return Ok(());
        }

        let Some(ref rpc) = state.rpc else {
            tracing::warn!("index_internal_txs: no RPC client configured");
            return Ok(());
        };

        let redis_key = sharded_redis_key("internal_txs", state.config.worker_shard_id, state.config.total_shards);
        let mut config = BlockRangeConfig {
            block_process_limit: state.config.eth_internal_txs_block_process_limit,
            block_process_limit_max: state.config.eth_internal_txs_block_process_limit_max,
            confirmations: state.config.eth_reorg_blocks,
            blocks_to_reindex_again: state.config.eth_internal_txs_blocks_to_reindex_again,
            ..Default::default()
        };
        config.load_adaptive_limit(&state.redis, &redis_key).await;

        let indexer = InternalTxIndexer {
            client: Arc::clone(rpc),
            pool: state.pool.clone(),
            config: config.clone(),
            event_publisher: Some(state.event_publisher.clone()),
            chain_id: state.config.chain_id.clone(),
        };

        let addresses = indexer
            .get_master_copy_addresses()
            .await
            .map_err(|e| e.to_string())?;

        if addresses.is_empty() {
            tracing::debug!("index_internal_txs: no master copies to monitor");
            return Ok(());
        }

        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;
        let last_scanned = indexer
            .get_last_scanned_block()
            .await
            .map_err(|e| e.to_string())?;

        // Cap batch size on first scan to avoid hanging trace_filter on dense mid-chain blocks.
        if last_scanned == 0 && state.config.total_shards > 1 {
            config.block_process_limit = config.block_process_limit.min(state.config.shard_initial_batch);
        }

        let Some((from, to)) = config.next_range_sharded(last_scanned, current_block, state.config.worker_shard_id, state.config.total_shards) else {
            tracing::debug!("index_internal_txs: already up to date");
            return Ok(());
        };

        let start = std::time::Instant::now();

        let scan_result: Result<(), String> = async {
            let tx_hashes = indexer
                .find_relevant_tx_hashes(&addresses, from, to)
                .await
                .map_err(|e| e.to_string())?;

            let inserted = indexer
                .process_tx_hashes(&tx_hashes)
                .await
                .map_err(|e| e.to_string())?;

            indexer
                .update_scan_progress(to)
                .await
                .map_err(|e| e.to_string())?;

            let elapsed_ms = start.elapsed().as_millis() as u64;
            config.adjust_limit_with_thresholds(elapsed_ms, &AdaptiveThresholds {
                halve_ms: state.config.shard_adaptive_halve_ms,
                shrink_ms: state.config.shard_adaptive_shrink_ms,
                grow_ms: state.config.shard_adaptive_grow_ms,
                double_ms: state.config.shard_adaptive_double_ms,
            });
            config.save_adaptive_limit(&state.redis, &redis_key).await;

            tracing::info!(from, to, tx_hashes = tx_hashes.len(), inserted, elapsed_ms, new_limit = config.block_process_limit, "index_internal_txs: completed scan");
            Ok(())
        }.await;

        if let Err(ref e) = scan_result {
            config.on_error();
            config.save_adaptive_limit(&state.redis, &redis_key).await;
            tracing::warn!(from, to, new_limit = config.block_process_limit, error = %e, "index_internal_txs: error, halved adaptive limit");
        }

        scan_result
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("index_internal_txs: skipped (lock held by another instance)");
            Ok(())
        }
    }
}

/// Check sync status of all indexers. Logs warnings if any indexer is behind.
pub async fn check_sync_status(
    _job: CheckSyncStatusJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let Some(ref rpc) = state.rpc else {
        tracing::warn!("check_sync_status: no RPC client configured");
        return Ok(());
    };

    let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;
    let threshold = state.config.eth_reorg_blocks * 2;
    let reference_block = current_block.saturating_sub(threshold);
    let mut synced = true;

    // Check master copy scan progress
    let mc_block: Option<i32> = sqlx::query_scalar(
        "SELECT MIN(tx_block_number) FROM history_safemastercopy WHERE tx_block_number IS NOT NULL",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|e| format!("check_sync_status: failed to query master copies: {e}"))?
    .flatten();

    if let Some(mc) = mc_block {
        if (mc as u64) < reference_block {
            tracing::warn!(
                master_copy_block = mc,
                current_block,
                reference_block,
                "check_sync_status: master copies are out of sync"
            );
            synced = false;
        }
    }

    // Check ERC20/721 indexing status (indexing_type = 0).
    // Use MAX across all shards — with sharding, each shard only covers a portion
    // of the chain. The highest shard tracks chain head.
    let erc20_block: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 0",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|e| format!("check_sync_status: failed to query erc20 status: {e}"))?
    .flatten();

    if let Some(erc) = erc20_block {
        if (erc as u64) < reference_block {
            tracing::warn!(
                erc20_block = erc,
                current_block,
                reference_block,
                "check_sync_status: ERC20/721 indexer is out of sync"
            );
            synced = false;
        }
    }

    // Check Safe events indexing status (indexing_type = 1).
    // Use MAX across all shards for the same reason.
    let safe_events_block: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(block_number)::bigint FROM history_indexingstatus WHERE indexing_type = 1",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|e| format!("check_sync_status: failed to query safe events status: {e}"))?
    .flatten();

    if let Some(seb) = safe_events_block {
        if (seb as u64) < reference_block {
            tracing::warn!(
                safe_events_block = seb,
                current_block,
                reference_block,
                "check_sync_status: Safe events indexer is out of sync"
            );
            synced = false;
        }
    }

    if synced {
        tracing::info!(current_block, "check_sync_status: service is synced");
    } else {
        tracing::error!(current_block, "check_sync_status: service is out of sync");
    }

    Ok(())
}

/// Periodically reindex master copies for the last ~2 hours to catch any
/// missed blocks or short reorgs.
pub async fn reindex_mastercopies_last_hours(
    _job: ReindexMastercopiesLastHoursJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock_name = sharded_lock_name("reindex_mastercopies_last_hours", state.config.worker_shard_id, state.config.total_shards);
    let lock = DistributedLock::new(
        state.redis.clone(),
        &lock_name,
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        let Some(ref rpc) = state.rpc else {
            tracing::warn!("reindex_mastercopies_last_hours: no RPC client configured");
            return Ok(());
        };

        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;
        // Reindex ~2 hours of blocks. The reorg_blocks_batch controls how far back to go.
        let reindex_block = current_block.saturating_sub(state.config.eth_reorg_blocks_batch * 2);

        // Reset proxy factory scan progress
        let pf_result = sqlx::query(
            "UPDATE history_proxyfactory SET tx_block_number = $1 WHERE tx_block_number > $1",
        )
        .bind(saturating_i32(reindex_block))
        .execute(&state.pool)
        .await
        .map_err(|e| format!("failed to reset proxy factory: {e}"))?;

        // Reset master copy scan progress
        let mc_result = sqlx::query(
            "UPDATE history_safemastercopy SET tx_block_number = $1 WHERE tx_block_number > $1",
        )
        .bind(saturating_i32(reindex_block))
        .execute(&state.pool)
        .await
        .map_err(|e| format!("failed to reset master copies: {e}"))?;

        tracing::info!(
            reindex_block,
            current_block,
            proxy_factories_reset = pf_result.rows_affected(),
            master_copies_reset = mc_result.rows_affected(),
            "reindex_mastercopies_last_hours: completed"
        );
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("reindex_mastercopies_last_hours: skipped (lock held)");
            Ok(())
        }
    }
}

/// Periodically reindex ERC20/721 events for the last ~2 hours.
pub async fn reindex_erc20_last_hours(
    _job: ReindexErc20LastHoursJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    let lock_name = sharded_lock_name("reindex_erc20_last_hours", state.config.worker_shard_id, state.config.total_shards);
    let lock = DistributedLock::new(
        state.redis.clone(),
        &lock_name,
        Duration::from_secs(state.config.task_lock_timeout_secs),
    );
    let result = lock.run_exclusive(|| async {
        let Some(ref rpc) = state.rpc else {
            tracing::warn!("reindex_erc20_last_hours: no RPC client configured");
            return Ok(());
        };

        let current_block = rpc.block_number().await.map_err(|e| e.to_string())?;
        let reindex_block = current_block.saturating_sub(state.config.eth_reorg_blocks_batch * 2);

        // Reset ERC20/721 indexing status (indexing_type = 0)
        let shard_id = state.config.worker_shard_id as i64;
        let repo = IndexingStatusRepo { pool: &state.pool };
        let rows_reset = repo.reset_block_number(0, shard_id, reindex_block as i64)
            .await
            .map_err(|e| format!("failed to reset erc20 indexing status: {e}"))?;

        tracing::info!(
            reindex_block,
            current_block,
            rows_reset,
            "reindex_erc20_last_hours: completed"
        );
        Ok(())
    }).await;
    match result {
        Some(inner) => inner,
        None => {
            tracing::debug!("reindex_erc20_last_hours: skipped (lock held)");
            Ok(())
        }
    }
}

/// Manual reindex of master copies from a specific block number.
/// Triggered via CLI, not cron.
pub async fn reindex_master_copies(
    job: ReindexMasterCopiesJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    tracing::info!(from_block = job.from_block, "reindex_master_copies: starting");

    // Reset proxy factory scan progress
    sqlx::query(
        "UPDATE history_proxyfactory SET tx_block_number = $1 WHERE tx_block_number > $1",
    )
    .bind(saturating_i32(job.from_block))
    .execute(&state.pool)
    .await
    .map_err(|e| format!("failed to reset proxy factory: {e}"))?;

    // Reset master copy scan progress
    sqlx::query(
        "UPDATE history_safemastercopy SET tx_block_number = $1 WHERE tx_block_number > $1",
    )
    .bind(saturating_i32(job.from_block))
    .execute(&state.pool)
    .await
    .map_err(|e| format!("failed to reset master copies: {e}"))?;

    tracing::info!(from_block = job.from_block, "reindex_master_copies: scan progress reset");
    Ok(())
}

/// Manual reindex of ERC20/721 events from a specific block number.
/// Triggered via CLI, not cron.
pub async fn reindex_erc20_events(
    job: ReindexErc20EventsJob,
    state: Data<WorkerState>,
) -> Result<(), String> {
    tracing::info!(from_block = job.from_block, "reindex_erc20_events: starting");

    // Reset ERC20/721 indexing status
    let shard_id = state.config.worker_shard_id as i64;
    let repo = IndexingStatusRepo { pool: &state.pool };
    repo.reset_block_number(0, shard_id, job.from_block as i64)
        .await
        .map_err(|e| format!("failed to reset erc20 indexing status: {e}"))?;

    tracing::info!(from_block = job.from_block, "reindex_erc20_events: indexing status reset");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_types_are_default_constructible() {
        let _ = IndexSafeEventsJob::default();
        let _ = IndexErc20EventsJob::default();
        let _ = IndexNewProxiesJob::default();
        let _ = CheckReorgsJob::default();
        let _ = IndexInternalTxsJob::default();
        let _ = CheckSyncStatusJob::default();
        let _ = ReindexMastercopiesLastHoursJob::default();
        let _ = ReindexErc20LastHoursJob::default();
        let _ = ReindexMasterCopiesJob::default();
        let _ = ReindexErc20EventsJob::default();
    }

    #[test]
    fn job_types_are_serializable() {
        let json = serde_json::to_string(&IndexSafeEventsJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&IndexErc20EventsJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&IndexNewProxiesJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&CheckReorgsJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&IndexInternalTxsJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&CheckSyncStatusJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&ReindexMastercopiesLastHoursJob).unwrap();
        assert_eq!(json, "null");
        let json = serde_json::to_string(&ReindexErc20LastHoursJob).unwrap();
        assert_eq!(json, "null");
    }

    #[test]
    fn reindex_jobs_are_serializable_with_data() {
        let job = ReindexMasterCopiesJob { from_block: 12345 };
        let json = serde_json::to_string(&job).unwrap();
        assert!(json.contains("12345"));
        let deserialized: ReindexMasterCopiesJob = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.from_block, 12345);

        let job = ReindexErc20EventsJob { from_block: 67890 };
        let json = serde_json::to_string(&job).unwrap();
        assert!(json.contains("67890"));
        let deserialized: ReindexErc20EventsJob = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.from_block, 67890);
    }
}
