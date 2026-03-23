use std::str::FromStr;
use std::sync::Arc;

use sqlx::types::BigDecimal;
use tracing::{debug, info, trace, warn};

use common::{
    errors::AppError,
    events::{EventPublisher, SafeEvent},
    repositories::{
        internal_tx_decoded::InternalTxDecodedRepo,
        safe_last_status::SafeLastStatusRepo,
    },
};
use safe_protocol::{
    SafeFunction, SafeProcessor, SafeSignature, SafeSignatureType, SafeState, SafeTx, SafeVersion,
};

/// Processes pending decoded transactions for a Safe and updates its on-chain
/// state snapshot (`history_safelaststatus`).
///
/// Equivalent to Python's `IndexService.process_decoded_txs_for_safe()`.
pub struct TxProcessorService {
    pub pool: sqlx::PgPool,
    /// Optional event publisher. If `Some`, emits events after state changes.
    pub event_publisher: Option<Arc<EventPublisher>>,
    /// Chain ID for event payloads.
    pub chain_id: String,
}

/// Mutable context carried through the processing loop for a single Safe.
///
/// Groups the state variables that are threaded through each decoded-tx
/// iteration, avoiding a long parameter list on every helper method.
struct ProcessingContext {
    /// Current Safe state being built up.
    state: SafeState,
    /// Number of decoded txs successfully applied so far.
    processed: usize,
    /// The internal_tx_id of the last tx that actually changed Safe state.
    /// Module txs and approveHash should NOT overwrite this.
    last_state_change_itx_id: i64,
    /// Whether we have established Safe state (either from DB or from
    /// processing a setup event in this batch).
    has_state: bool,
    /// Pre-formatted "0x..." hex of the Safe address for log messages.
    safe_hex: String,
}

impl ProcessingContext {
    fn new(
        safe_address: &[u8],
        current_status: &Option<common::models::safe_last_status::SafeLastStatus>,
    ) -> Self {
        let has_prior_status = current_status.is_some();
        let state = match current_status {
            Some(ref s) => safe_state_from_status(s, safe_address),
            None => initial_safe_state(safe_address),
        };
        let last_state_change_itx_id = current_status
            .as_ref()
            .map(|s| s.internal_tx_id)
            .unwrap_or(0);

        Self {
            state,
            processed: 0,
            last_state_change_itx_id,
            has_state: has_prior_status,
            safe_hex: format!("0x{}", hex::encode(safe_address)),
        }
    }
}

/// Check if a function name corresponds to a module transaction.
fn is_module_function(function_name: &str) -> bool {
    function_name == "execTransactionFromModule"
        || function_name == "execTransactionFromModuleReturnData"
}

impl TxProcessorService {
    /// Create a new `TxProcessorService` backed by the given connection pool.
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self {
            pool,
            event_publisher: None,
            chain_id: "1".to_string(),
        }
    }

    /// Create a `TxProcessorService` with an event publisher.
    pub fn with_events(
        pool: sqlx::PgPool,
        publisher: Arc<EventPublisher>,
        chain_id: String,
    ) -> Self {
        Self {
            pool,
            event_publisher: Some(publisher),
            chain_id,
        }
    }

    /// Process all pending `InternalTxDecoded` rows for `safe_address`.
    ///
    /// Steps:
    /// 1. Load the current `SafeLastStatus` (or initialise an empty state).
    /// 2. Fetch all unprocessed decoded txs ordered for correct replay.
    /// 3. For each decoded tx, convert to a `SafeFunction`, apply it via
    ///    `SafeProcessor::apply`, and mark the row as processed.
    /// 4. Persist the updated `SafeLastStatus`.
    ///
    /// Returns the number of transactions that were successfully applied.
    pub async fn process_for_safe(&self, safe_address: &[u8]) -> Result<usize, AppError> {
        let itd_repo = InternalTxDecodedRepo { pool: &self.pool };
        let status_repo = SafeLastStatusRepo { pool: &self.pool };

        // 1. Load pending decoded transactions.
        let pending = itd_repo.pending_for_safe(safe_address).await?;

        if pending.is_empty() {
            debug!(
                safe = format!("0x{}", hex::encode(safe_address)),
                "no pending decoded txs, skipping"
            );
            return Ok(0);
        }

        // 2. Load or build initial Safe state.
        let current_status = status_repo.find_by_address(safe_address).await?;
        let mut ctx = ProcessingContext::new(safe_address, &current_status);

        info!(
            safe = %ctx.safe_hex,
            pending = pending.len(),
            has_prior_status = current_status.is_some(),
            "processing decoded txs"
        );

        // 3. Iterate over each decoded tx and apply.
        for decoded in &pending {
            self.process_single_decoded_tx(
                decoded,
                safe_address,
                &mut ctx,
                &itd_repo,
                &status_repo,
            )
            .await?;
        }

        // 4. Persist final state and emit events.
        if ctx.processed > 0 {
            self.persist_final_state(
                &ctx,
                &current_status,
                &status_repo,
            )
            .await?;

            self.emit_state_change_event(
                safe_address,
                &ctx,
                current_status.is_none(),
            )
            .await;
        }

        Ok(ctx.processed)
    }

    /// Process a single decoded transaction within the processing loop.
    ///
    /// Dispatches to the appropriate handler based on function name and current
    /// state, then marks the decoded tx as processed.
    async fn process_single_decoded_tx(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &mut ProcessingContext,
        itd_repo: &InternalTxDecodedRepo<'_>,
        status_repo: &SafeLastStatusRepo<'_>,
    ) -> Result<(), AppError> {
        // If we have no Safe state and the current event is NOT "setup",
        // skip state update but still mark as processed (matches Python behavior).
        if !ctx.has_state && decoded.function_name != "setup" {
            self.handle_no_state_tx(decoded, safe_address, ctx, itd_repo).await?;
            return Ok(());
        }

        // Module transactions: no state change, just insert rows.
        if is_module_function(&decoded.function_name) {
            self.handle_module_tx(decoded, safe_address, ctx, itd_repo).await?;
            return Ok(());
        }

        // Decode to SafeFunction; skip unknown functions.
        let func = match decode_to_safe_function(decoded) {
            Some(f) => {
                trace!(
                    safe = %ctx.safe_hex,
                    function = %decoded.function_name,
                    itx_id = decoded.internal_tx_id,
                    "decoded → {:?}",
                    std::mem::discriminant(&f)
                );
                f
            }
            None => {
                warn!(
                    safe = %ctx.safe_hex,
                    function = %decoded.function_name,
                    itx_id = decoded.internal_tx_id,
                    args_keys = ?decoded.arguments.as_object().map(|o| o.keys().collect::<Vec<_>>()),
                    "unknown function name, skipping"
                );
                itd_repo.mark_processed(decoded.internal_tx_id).await?;
                return Ok(());
            }
        };

        let is_exec = decoded.function_name == "execTransaction";

        // Guard against out-of-order processing (sharded indexing).
        if is_exec {
            if self
                .handle_out_of_order_exec(decoded, safe_address, ctx, itd_repo)
                .await?
            {
                return Ok(());
            }
        }

        // Apply state transition via SafeProcessor.
        self.apply_state_transition(
            decoded,
            safe_address,
            func,
            is_exec,
            ctx,
            itd_repo,
            status_repo,
        )
        .await?;

        Ok(())
    }

    /// Handle a decoded tx when no Safe state has been established yet.
    ///
    /// Module transactions are still inserted (mirrors Django behavior).
    /// All other non-setup txs are simply marked as processed without state update.
    async fn handle_no_state_tx(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &ProcessingContext,
        itd_repo: &InternalTxDecodedRepo<'_>,
    ) -> Result<(), AppError> {
        warn!(
            safe = %ctx.safe_hex,
            function = %decoded.function_name,
            itx_id = decoded.internal_tx_id,
            "no Safe state and no setup processed yet, marking as processed without state update"
        );

        // Module transactions don't need Safe state — insert them even
        // when we have no SafeLastStatus yet (mirrors Django which always
        // creates the ModuleTransaction row regardless of state).
        if is_module_function(&decoded.function_name) {
            if let Err(e) = insert_module_tx(&self.pool, decoded, safe_address).await {
                warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e, "failed to insert ModuleTransaction (no state)");
            } else {
                self.emit_module_tx_event(decoded, safe_address).await;
            }
            if let Err(e) = insert_relevant_tx(&self.pool, decoded.internal_tx_id, safe_address).await {
                warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e, "failed to insert SafeRelevantTransaction (no state)");
            }
        }

        itd_repo.mark_processed(decoded.internal_tx_id).await?;
        Ok(())
    }

    /// Handle a module transaction (execTransactionFromModule / execTransactionFromModuleReturnData).
    ///
    /// Module txs do NOT modify Safe state (nonce, owners, threshold, etc.).
    /// We skip the state machine entirely and just create ModuleTransaction +
    /// SafeRelevantTransaction rows.
    async fn handle_module_tx(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &mut ProcessingContext,
        itd_repo: &InternalTxDecodedRepo<'_>,
    ) -> Result<(), AppError> {
        debug!(
            safe = %ctx.safe_hex,
            function = %decoded.function_name,
            itx_id = decoded.internal_tx_id,
            "module tx — inserting without state change"
        );
        if let Err(e) = insert_module_tx(&self.pool, decoded, safe_address).await {
            warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e,
                "failed to insert ModuleTransaction");
        } else {
            self.emit_module_tx_event(decoded, safe_address).await;
        }
        if let Err(e) = insert_relevant_tx(&self.pool, decoded.internal_tx_id, safe_address).await {
            warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e,
                "failed to insert SafeRelevantTransaction for module tx");
        }
        itd_repo.mark_processed(decoded.internal_tx_id).await?;
        ctx.processed += 1;
        Ok(())
    }

    /// Handle an execTransaction whose nonce is already behind the current state.
    ///
    /// This occurs during sharded indexing when a later batch already advanced the
    /// state past this event. We still create the MultisigTransaction row but do
    /// NOT rewind the state.
    ///
    /// Returns `true` if the event was handled as out-of-order (caller should skip
    /// further processing), `false` if it should proceed normally.
    async fn handle_out_of_order_exec(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &mut ProcessingContext,
        itd_repo: &InternalTxDecodedRepo<'_>,
    ) -> Result<bool, AppError> {
        let event_nonce = match decoded.arguments.get("nonce").and_then(|v| v.as_u64()) {
            Some(n) if n < ctx.state.nonce => n,
            _ => return Ok(false),
        };

        info!(
            safe = %ctx.safe_hex,
            event_nonce,
            state_nonce = ctx.state.nonce,
            itx_id = decoded.internal_tx_id,
            "out-of-order event: nonce already processed, creating MultisigTx without state change"
        );

        // Create MultisigTransaction + confirmations for this event
        // even though the state already advanced past it.
        let chain_id_u64: u64 = self.chain_id.parse().unwrap_or(1);
        if let Err(e) = insert_multisig_tx(
            &self.pool, decoded, &ctx.state, chain_id_u64,
        ).await {
            warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e,
                "failed to insert MultisigTransaction (out-of-order)");
        }
        if let Err(e) = insert_relevant_tx(
            &self.pool, decoded.internal_tx_id, safe_address,
        ).await {
            warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e,
                "failed to insert SafeRelevantTransaction (out-of-order)");
        }

        // Build the correct SafeStatus for this nonce using the
        // event's nonce rather than rewinding the live state.
        let mut snapshot = ctx.state.clone();
        snapshot.nonce = event_nonce + 1;
        if let Err(e) = insert_safe_status(
            &self.pool, decoded.internal_tx_id, &snapshot,
        ).await {
            warn!(safe = %ctx.safe_hex, itx_id = decoded.internal_tx_id, error = %e,
                "failed to insert SafeStatus (out-of-order)");
        }

        itd_repo.mark_processed(decoded.internal_tx_id).await?;
        ctx.processed += 1;
        Ok(true)
    }

    /// Apply a SafeFunction via SafeProcessor and handle the resulting state transition.
    ///
    /// On success: updates state, inserts SafeStatus, handles setup checkpointing,
    /// and inserts MultisigTransaction rows for execTransaction.
    /// On error: logs warning and marks as processed.
    async fn apply_state_transition(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        func: SafeFunction,
        is_exec: bool,
        ctx: &mut ProcessingContext,
        itd_repo: &InternalTxDecodedRepo<'_>,
        status_repo: &SafeLastStatusRepo<'_>,
    ) -> Result<(), AppError> {
        match SafeProcessor::apply(&ctx.state, func) {
            Ok(new_state) => {
                debug!(
                    safe = %ctx.safe_hex,
                    function = %decoded.function_name,
                    itx_id = decoded.internal_tx_id,
                    nonce = new_state.nonce,
                    owners = new_state.owners.len(),
                    threshold = new_state.threshold,
                    master_copy = %format!("0x{}", hex::encode(new_state.master_copy.as_slice())),
                    "state transition OK"
                );
                ctx.state = new_state;
                itd_repo.mark_processed(decoded.internal_tx_id).await?;
                ctx.processed += 1;

                // Insert SafeStatus snapshot for state-changing functions only.
                // approveHash does NOT change Safe state (nonce/owners/threshold)
                // — Django never calls store_new_safe_status for approveHash.
                let is_approve_hash = decoded.function_name == "approveHash";
                if !is_approve_hash {
                    self.insert_safe_status_and_checkpoint(
                        decoded,
                        safe_address,
                        ctx,
                        status_repo,
                    )
                    .await;
                }

                // For execTransaction, also create SafeRelevantTransaction
                // and MultisigTransaction + MultisigConfirmation rows.
                if is_exec {
                    self.insert_exec_transaction_rows(decoded, safe_address, ctx).await;
                }
            }
            Err(e) => {
                warn!(
                    safe = %ctx.safe_hex,
                    function = %decoded.function_name,
                    itx_id = decoded.internal_tx_id,
                    error = %e,
                    "SafeProcessor::apply error, marking as processed"
                );
                itd_repo.mark_processed(decoded.internal_tx_id).await?;
            }
        }
        Ok(())
    }

    /// Insert a SafeStatus snapshot and, if this is a "setup" event, persist a
    /// crash-safe SafeLastStatus checkpoint.
    async fn insert_safe_status_and_checkpoint(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &mut ProcessingContext,
        status_repo: &SafeLastStatusRepo<'_>,
    ) {
        if let Err(e) = insert_safe_status(
            &self.pool,
            decoded.internal_tx_id,
            &ctx.state,
        )
        .await
        {
            warn!(
                safe = %ctx.safe_hex,
                itx_id = decoded.internal_tx_id,
                error = %e,
                "failed to insert SafeStatus row"
            );
        }
        ctx.last_state_change_itx_id = decoded.internal_tx_id;

        // After processing setup, immediately persist SafeLastStatus
        // so that if the batch is interrupted (OOM, restart), the
        // next batch will see has_prior_status=true and won't skip
        // all remaining events.
        if decoded.function_name == "setup" {
            self.persist_setup_checkpoint(
                decoded,
                safe_address,
                ctx,
                status_repo,
            )
            .await;
        }
    }

    /// Persist SafeLastStatus and SafeContract immediately after processing a "setup" event.
    ///
    /// This is a crash-safe checkpoint: if the batch is interrupted after setup
    /// was marked processed, the next batch will see has_prior_status=true.
    async fn persist_setup_checkpoint(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &mut ProcessingContext,
        status_repo: &SafeLastStatusRepo<'_>,
    ) {
        // Safety net: ensure SafeContract exists for this Safe.
        // Mirrors Django's TxProcessor which calls
        // SafeContract.objects.create() if it doesn't exist
        // (tx_processor.py:496). This catches any Safe that was
        // discovered via events but not yet registered.
        if let Err(e) = ensure_safe_contract(
            &self.pool,
            safe_address,
            decoded.internal_tx_id,
        ).await {
            warn!(
                safe = %ctx.safe_hex,
                itx_id = decoded.internal_tx_id,
                error = %e,
                "failed to ensure SafeContract on setup"
            );
        }

        let setup_status = safe_last_status_from_state(
            &ctx.state, decoded.internal_tx_id,
        );
        if let Err(e) = status_repo.upsert(&setup_status).await {
            warn!(
                safe = %ctx.safe_hex,
                itx_id = decoded.internal_tx_id,
                error = %e,
                "failed to upsert SafeLastStatus after setup"
            );
        } else {
            ctx.has_state = true;
            info!(
                safe = %ctx.safe_hex,
                itx_id = decoded.internal_tx_id,
                "persisted SafeLastStatus after setup (crash-safe checkpoint)"
            );
        }
    }

    /// Insert SafeRelevantTransaction and MultisigTransaction + MultisigConfirmation
    /// rows for an execTransaction event.
    async fn insert_exec_transaction_rows(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
        ctx: &ProcessingContext,
    ) {
        if let Err(e) = insert_relevant_tx(
            &self.pool,
            decoded.internal_tx_id,
            safe_address,
        )
        .await
        {
            warn!(
                safe = %ctx.safe_hex,
                itx_id = decoded.internal_tx_id,
                error = %e,
                "failed to insert SafeRelevantTransaction"
            );
        }

        // Insert MultisigTransaction + MultisigConfirmation rows
        let chain_id_u64: u64 = self.chain_id.parse().unwrap_or(1);
        if let Err(e) = insert_multisig_tx(
            &self.pool,
            decoded,
            &ctx.state,
            chain_id_u64,
        )
        .await
        {
            warn!(
                safe = %ctx.safe_hex,
                itx_id = decoded.internal_tx_id,
                error = %e,
                "failed to insert MultisigTransaction"
            );
        }
    }

    /// Persist the final SafeLastStatus after all decoded txs have been processed.
    async fn persist_final_state(
        &self,
        ctx: &ProcessingContext,
        current_status: &Option<common::models::safe_last_status::SafeLastStatus>,
        status_repo: &SafeLastStatusRepo<'_>,
    ) -> Result<(), AppError> {
        let is_new = current_status.is_none();
        let new_status = safe_last_status_from_state(&ctx.state, ctx.last_state_change_itx_id);
        info!(
            safe = %ctx.safe_hex,
            last_itx_id = ctx.last_state_change_itx_id,
            is_new,
            "UPSERTING SafeLastStatus"
        );
        status_repo.upsert(&new_status).await?;

        info!(
            safe = %ctx.safe_hex,
            processed = ctx.processed,
            nonce = ctx.state.nonce,
            owners = ctx.state.owners.len(),
            threshold = ctx.state.threshold,
            master_copy = %format!("0x{}", hex::encode(ctx.state.master_copy.as_slice())),
            "Safe state updated"
        );
        Ok(())
    }

    /// Emit a SafeCreated or ExecutedMultisigTransaction event after state changes.
    async fn emit_state_change_event(
        &self,
        safe_address: &[u8],
        ctx: &ProcessingContext,
        is_new_safe: bool,
    ) {
        let Some(ref publisher) = self.event_publisher else { return };

        let addr_hex = format!("0x{}", hex::encode(safe_address));

        // Fetch ethereum_tx_id, block_number, and timestamp from the last
        // state-changing InternalTx (timestamp used for staleness filter).
        let itx_meta: Option<(Vec<u8>, i32, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
            "SELECT ethereum_tx_id, block_number, timestamp FROM history_internaltx WHERE id = $1",
        )
        .bind(ctx.last_state_change_itx_id)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten();

        let tx_hash_hex = itx_meta
            .as_ref()
            .map(|(h, _, _)| format!("0x{}", hex::encode(h)))
            .unwrap_or_default();
        let block_num = itx_meta
            .as_ref()
            .map(|(_, b, _)| *b as i64)
            .unwrap_or(0);
        let itx_timestamp = itx_meta
            .as_ref()
            .map(|(_, _, t)| *t)
            .unwrap_or_else(chrono::Utc::now);

        let event = if is_new_safe {
            SafeEvent::SafeCreated {
                address: addr_hex,
                tx_hash: tx_hash_hex,
                block_number: block_num,
                chain_id: self.chain_id.clone(),
            }
        } else {
            self.build_executed_multisig_event(
                safe_address,
                addr_hex,
                tx_hash_hex,
            )
            .await
        };
        let max_age = chrono::Duration::minutes(common::events::EVENT_MAX_AGE_MINUTES);
        if let Err(e) = publisher.publish_if_recent(&event, itx_timestamp, max_age).await {
            warn!(error = %e, "failed to publish event");
        }

        // Note: IncomingEther/OutgoingEther events are emitted directly by the
        // SafeEventsIndexer (L2) and InternalTxIndexer (L1) at insertion time.
    }

    /// Build an ExecutedMultisigTransaction event by fetching the most recent
    /// MultisigTransaction for the Safe.
    async fn build_executed_multisig_event(
        &self,
        safe_address: &[u8],
        addr_hex: String,
        tx_hash_hex: String,
    ) -> SafeEvent {
        let mtx_meta: Option<(Vec<u8>, Option<bool>)> = sqlx::query_as(
            "SELECT safe_tx_hash, failed FROM history_multisigtransaction \
             WHERE safe = $1 ORDER BY nonce DESC LIMIT 1",
        )
        .bind(safe_address)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten();

        let safe_tx_hash_hex = mtx_meta
            .as_ref()
            .map(|(h, _)| format!("0x{}", hex::encode(h)))
            .unwrap_or_default();
        let failed_str = mtx_meta
            .as_ref()
            .and_then(|(_, f)| *f)
            .unwrap_or(false)
            .to_string();

        SafeEvent::ExecutedMultisigTransaction {
            address: addr_hex,
            safe_tx_hash: safe_tx_hash_hex,
            tx_hash: tx_hash_hex,
            failed: failed_str,
            chain_id: self.chain_id.clone(),
        }
    }

    /// Emit a `MODULE_TRANSACTION` event after a successful `insert_module_tx`.
    async fn emit_module_tx_event(
        &self,
        decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
        safe_address: &[u8],
    ) {
        let Some(ref publisher) = self.event_publisher else { return };
        let module_hex = decoded.arguments.get("module")
            .and_then(|v| v.as_str())
            .map(|s| {
                let h = s.strip_prefix("0x").unwrap_or(s);
                let bytes: Vec<u8> = (0..h.len()).step_by(2)
                    .filter_map(|i| u8::from_str_radix(&h[i..i+2], 16).ok())
                    .collect();
                format!("0x{}", hex::encode(&bytes))
            })
            .unwrap_or_default();
        let itx_meta: Option<(Vec<u8>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
            "SELECT ethereum_tx_id, timestamp FROM history_internaltx WHERE id = $1",
        )
        .bind(decoded.internal_tx_id)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten();

        let tx_hash_hex = itx_meta
            .as_ref()
            .map(|(h, _)| format!("0x{}", hex::encode(h)))
            .unwrap_or_default();
        let itx_timestamp = itx_meta
            .as_ref()
            .map(|(_, t)| *t)
            .unwrap_or_else(chrono::Utc::now);

        let event = SafeEvent::ModuleTransaction {
            address: format!("0x{}", hex::encode(safe_address)),
            module: module_hex,
            tx_hash: tx_hash_hex,
            chain_id: self.chain_id.clone(),
        };
        let max_age = chrono::Duration::minutes(common::events::EVENT_MAX_AGE_MINUTES);
        if let Err(e) = publisher.publish_if_recent(&event, itx_timestamp, max_age).await {
            warn!(error = %e, "failed to publish ModuleTransaction event");
        }
    }
}

// ─── Transaction failure detection ───────────────────────────────────────────

/// Execution failure event topic0 values.
///
/// Safe < 1.1.1: `ExecutionFailed(bytes32 txHash)` — topic0 only
/// Safe >= 1.1.1: `ExecutionFailure(bytes32 txHash, uint256 payment)` — txHash in data (v1.3.0)
///   or indexed (v1.4.1)
#[cfg(test)]
const EXECUTION_FAILED_TOPIC: &str =
    "0xabfd711ecdd15ae3a6b3ad16ff2e9d81aec026a39d16725ee164be4fbf857a7c";
#[cfg(test)]
const EXECUTION_FAILURE_TOPIC: &str =
    "0x23428b18acfb3ea64b08dc0c1d296ea9c09702c09083ca5272e64d115b687d23";

/// Check if a transaction is a failed Safe execution by examining log topics/data.
///
/// Mirrors Python's `SafeTxProcessor.is_failed()`:
/// - For Safe < 1.1.1: look for `ExecutionFailed(bytes32)` where data == safe_tx_hash
/// - For Safe >= 1.1.1 (v1.3.0 layout): look for `ExecutionFailure(bytes32, uint256)` where
///   `data[0..66]` == safe_tx_hash
/// - For Safe >= 1.4.1: look for `ExecutionFailure` where `topics[1]` == safe_tx_hash
#[cfg(test)]
pub(crate) fn is_failed(logs: &[serde_json::Value], safe_tx_hash: &str) -> bool {
    let safe_tx_hash_lower = safe_tx_hash.to_lowercase();

    for log_entry in logs {
        let topics = match log_entry.get("topics").and_then(|t| t.as_array()) {
            Some(t) => t,
            None => continue,
        };
        let data = log_entry
            .get("data")
            .and_then(|d| d.as_str())
            .unwrap_or("");

        let topic0 = match topics.first().and_then(|t| t.as_str()) {
            Some(t) => t.to_lowercase(),
            None => continue,
        };

        // Safe < 1.1.1: ExecutionFailed(bytes32 txHash) -- txHash in data
        if topic0 == EXECUTION_FAILED_TOPIC {
            if data.to_lowercase() == safe_tx_hash_lower {
                return true;
            }
        }

        // Safe >= 1.1.1, v1.3.0 layout: ExecutionFailure(bytes32 txHash, uint256 payment)
        // txHash is in data[0..66] (0x + 64 hex chars)
        if topic0 == EXECUTION_FAILURE_TOPIC {
            let data_lower = data.to_lowercase();
            // v1.3.0: txHash in data -- first 64 hex chars after "0x" prefix
            let data_trimmed = data_lower.strip_prefix("0x").unwrap_or(&data_lower);
            if data_trimmed.len() >= 64 {
                let tx_hash_from_data = &data_trimmed[..64];
                let safe_hash_trimmed = safe_tx_hash_lower
                    .strip_prefix("0x")
                    .unwrap_or(&safe_tx_hash_lower);
                if tx_hash_from_data == safe_hash_trimmed {
                    return true;
                }
            }
            // v1.4.1: txHash is indexed in topics[1]
            if topics.len() >= 2 {
                if let Some(topic1) = topics.get(1).and_then(|t| t.as_str()) {
                    if topic1.to_lowercase() == safe_tx_hash_lower {
                        return true;
                    }
                }
            }
        }
    }

    false
}

// ─── Version breaking signatures ────────────────────────────────────────────

/// Check if migrating between two Safe versions crosses a signature-breaking boundary.
///
/// Mirrors Python's `SafeTxProcessor.is_version_breaking_signatures()`.
/// Breaking boundaries: V0 -> V1.0.0 (baseGas rename) and V1.0.0/V1.2.x -> V1.3.0 (chainId).
#[cfg(test)]
pub(crate) fn is_version_breaking_signatures(old_version: &str, new_version: &str) -> bool {
    use safe_protocol::SafeVersion;
    let old_v = match SafeVersion::from_str(old_version) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let new_v = match SafeVersion::from_str(new_version) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let (lo, hi) = if new_v < old_v {
        (new_v, old_v)
    } else {
        (old_v, new_v)
    };
    // Breaking boundary 1: V0_0_1 -> V1_0_0 (baseGas rename)
    if lo < SafeVersion::V1_0_0 && hi >= SafeVersion::V1_0_0 {
        return true;
    }
    // Breaking boundary 2: V1_0_0/V1_2_x -> V1_3_0 (chainId added)
    if lo < SafeVersion::V1_3_0 && hi >= SafeVersion::V1_3_0 {
        return true;
    }
    false
}

// ─── SafeStatus / SafeRelevantTransaction persistence ────────────────────────

/// Ensure a `history_safecontract` row exists for the given Safe address.
///
/// Mirrors Django's TxProcessor which calls `SafeContract.objects.create()` when
/// processing a `setup` event for an unregistered Safe (tx_processor.py:496).
/// Uses ON CONFLICT DO NOTHING so it's safe to call for already-registered Safes.
async fn ensure_safe_contract(
    pool: &sqlx::PgPool,
    safe_address: &[u8],
    internal_tx_id: i64,
) -> Result<(), AppError> {
    // Get the ethereum_tx_id (tx_hash bytes) from the InternalTx that this
    // decoded event belongs to.
    let tx_hash: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT ethereum_tx_id FROM history_internaltx WHERE id = $1",
    )
    .bind(internal_tx_id)
    .fetch_optional(pool)
    .await
    .map_err(AppError::Database)?
    .flatten();

    let tx_hash = tx_hash.unwrap_or_default();

    let result = sqlx::query(
        r#"INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
           VALUES ($1, $2, NOW(), false)
           ON CONFLICT (address) DO NOTHING"#,
    )
    .bind(safe_address)
    .bind(&tx_hash)
    .execute(pool)
    .await
    .map_err(AppError::Database)?;

    if result.rows_affected() > 0 {
        info!(
            safe = format!("0x{}", hex::encode(safe_address)),
            "TxProcessor: created SafeContract on setup (safety net)"
        );
    }

    Ok(())
}

/// Insert a `history_safestatus` row capturing the Safe state at this internal tx.
///
/// Mirrors the Django signal that creates a SafeStatus whenever SafeLastStatus is saved.
async fn insert_safe_status(
    pool: &sqlx::PgPool,
    internal_tx_id: i64,
    state: &SafeState,
) -> Result<(), AppError> {
    let owners: Vec<Vec<u8>> = state.owners.iter().map(|a| a.as_slice().to_vec()).collect();
    let modules: Vec<Vec<u8>> = state
        .enabled_modules
        .iter()
        .map(|a| a.as_slice().to_vec())
        .collect();
    let guard: Option<Vec<u8>> = state.guard.as_ref().map(|g| g.as_slice().to_vec());

    sqlx::query(
        r#"
        INSERT INTO history_safestatus (
            internal_tx_id, address, owners, threshold, nonce,
            master_copy, fallback_handler, guard, enabled_modules
        ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
        ON CONFLICT (internal_tx_id) DO NOTHING
        "#,
    )
    .bind(internal_tx_id)
    .bind(state.address.as_slice())
    .bind(&owners)
    .bind(&BigDecimal::from(state.threshold))
    .bind(&BigDecimal::from(state.nonce))
    .bind(state.master_copy.as_slice())
    .bind(state.fallback_handler.as_slice())
    .bind(&guard)
    .bind(&modules)
    .execute(pool)
    .await
    .map_err(AppError::Database)?;

    Ok(())
}

/// Insert a `history_saferelevanttransaction` row linking this tx to the Safe.
///
/// Uses a sub-select to pull timestamp and ethereum_tx_id from the InternalTx row.
/// Insert a `ModuleTransaction` row from a decoded `execTransactionFromModule` event.
/// Mirrors Django's `tx_processor.py` lines 644–656.
async fn insert_module_tx(
    pool: &sqlx::PgPool,
    decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
    safe_address: &[u8],
) -> Result<(), AppError> {
    let args = &decoded.arguments;

    let module = json_to_addr_bytes(args.get("module").unwrap_or(&serde_json::Value::Null))
        .unwrap_or_else(|| vec![0u8; 20]);
    let to = json_to_addr_bytes(args.get("to").unwrap_or(&serde_json::Value::Null))
        .unwrap_or_else(|| vec![0u8; 20]);

    let value = match args.get("value") {
        Some(v) => {
            let u = json_to_u256(v);
            u256_to_bigdecimal(&u)
        }
        None => BigDecimal::from(0),
    };

    let operation = args
        .get("operation")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as i16;

    let data: Option<Vec<u8>> = args.get("data").and_then(|v| {
        let hex = v.as_str()?;
        let bytes = hex_str_to_bytes(hex);
        if bytes.is_empty() { None } else { Some(bytes) }
    });

    sqlx::query(
        r#"
        INSERT INTO history_moduletransaction
            (internal_tx_id, safe, module, "to", value, data, operation, failed, created, modified)
        SELECT $1, $2, $3, $4, $5, $6, $7, $8, it.timestamp, it.timestamp
        FROM history_internaltx it WHERE it.id = $1
        ON CONFLICT (internal_tx_id) DO NOTHING
        "#,
    )
    .bind(decoded.internal_tx_id)
    .bind(safe_address)
    .bind(&module)
    .bind(&to)
    .bind(&value)
    .bind(&data)
    .bind(operation)
    .bind(false) // failed = false (Django checks ExecutionFromModuleFailure, we default to false for L2)
    .execute(pool)
    .await
    .map_err(AppError::Database)?;

    debug!(
        safe = format!("0x{}", hex::encode(safe_address)),
        itx_id = decoded.internal_tx_id,
        module = format!("0x{}", hex::encode(&module)),
        "inserted ModuleTransaction"
    );
    Ok(())
}

async fn insert_relevant_tx(
    pool: &sqlx::PgPool,
    internal_tx_id: i64,
    safe_address: &[u8],
) -> Result<(), AppError> {
    sqlx::query(
        r#"
        INSERT INTO history_saferelevanttransaction (timestamp, ethereum_tx_id, safe)
        SELECT it.timestamp, it.ethereum_tx_id, $2
        FROM history_internaltx it
        WHERE it.id = $1
        ON CONFLICT (ethereum_tx_id, safe) DO NOTHING
        "#,
    )
    .bind(internal_tx_id)
    .bind(safe_address)
    .execute(pool)
    .await
    .map_err(AppError::Database)?;

    Ok(())
}

// ─── MultisigTransaction + MultisigConfirmation persistence ──────────────────

/// Look up the Safe version string for a given master copy address.
async fn get_safe_version(
    pool: &sqlx::PgPool,
    master_copy: &[u8],
) -> Option<String> {
    sqlx::query_as::<_, (String,)>(
        "SELECT version FROM history_safemastercopy WHERE address = $1",
    )
    .bind(master_copy)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|(v,)| v)
}

/// Parse a JSON value to alloy U256 (handles both integer and string forms).
fn json_to_u256(val: &serde_json::Value) -> alloy_primitives::U256 {
    use alloy_primitives::U256;
    match val {
        serde_json::Value::Number(n) => U256::from(n.as_u64().unwrap_or(0)),
        serde_json::Value::String(s) => {
            let s = s.trim();
            if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                U256::from_str_radix(hex, 16).unwrap_or(U256::ZERO)
            } else {
                s.parse::<U256>().unwrap_or(U256::ZERO)
            }
        }
        _ => alloy_primitives::U256::ZERO,
    }
}

/// Parse hex string to raw bytes (e.g. "0xabcd" → [0xab, 0xcd]).
fn hex_str_to_bytes(hex: &str) -> Vec<u8> {
    let s = hex
        .strip_prefix("0x")
        .or_else(|| hex.strip_prefix("0X"))
        .unwrap_or(hex);
    if s.is_empty() || s.len() % 2 != 0 {
        return vec![];
    }
    (0..s.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Parse a JSON address value to 20-byte Vec.
fn json_to_addr_bytes(val: &serde_json::Value) -> Option<Vec<u8>> {
    let hex = val.as_str()?;
    let bytes = hex_str_to_bytes(hex);
    if bytes.len() == 20 {
        Some(bytes)
    } else {
        None
    }
}

/// Convert alloy U256 to BigDecimal for DB storage.
fn u256_to_bigdecimal(val: &alloy_primitives::U256) -> BigDecimal {
    val.to_string()
        .parse()
        .unwrap_or_else(|_| BigDecimal::from(0))
}

/// Insert a `MultisigTransaction` and associated `MultisigConfirmation` rows
/// from an `execTransaction` decoded event.
///
/// Mirrors Python's `SafeTxProcessor.__process_decoded_transaction()` for execTransaction:
/// builds a SafeTx from decoded args, computes the EIP-712 safe_tx_hash, inserts
/// the MultisigTransaction row, then parses signatures into MultisigConfirmation rows.
async fn insert_multisig_tx(
    pool: &sqlx::PgPool,
    decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
    state: &SafeState,
    chain_id: u64,
) -> Result<(), AppError> {
    use alloy_primitives::{Address, Bytes, U256};

    let args = &decoded.arguments;

    // 1. Get timestamp and ethereum_tx_id from the internal_tx
    let itx_info: Option<(chrono::DateTime<chrono::Utc>, Vec<u8>)> = sqlx::query_as(
        "SELECT timestamp, ethereum_tx_id FROM history_internaltx WHERE id = $1",
    )
    .bind(decoded.internal_tx_id)
    .fetch_optional(pool)
    .await?;

    let (timestamp, ethereum_tx_id) = match itx_info {
        Some(info) => info,
        None => {
            warn!(
                itx_id = decoded.internal_tx_id,
                "InternalTx not found for multisig_tx insert"
            );
            return Ok(());
        }
    };

    // 2. Parse execTransaction arguments
    let to_addr = json_to_addr_bytes(&args["to"]).unwrap_or_else(|| vec![0u8; 20]);
    let value = json_to_u256(&args["value"]);
    let data_hex = args["data"].as_str().unwrap_or("0x");
    let data_bytes = hex_str_to_bytes(data_hex);
    let operation = args["operation"].as_u64().unwrap_or(0) as u8;
    let safe_tx_gas = json_to_u256(&args["safeTxGas"]);
    let gas_price = json_to_u256(&args["gasPrice"]);
    let gas_token_bytes =
        json_to_addr_bytes(&args["gasToken"]).unwrap_or_else(|| vec![0u8; 20]);
    let refund_receiver_bytes =
        json_to_addr_bytes(&args["refundReceiver"]).unwrap_or_else(|| vec![0u8; 20]);
    let signatures_hex = args["signatures"].as_str().unwrap_or("0x");
    let signatures_bytes = hex_str_to_bytes(signatures_hex);

    // baseGas vs dataGas (pre-1.0.0 used dataGas)
    let (base_gas, version_hint) = if args.get("baseGas").is_some() {
        (json_to_u256(&args["baseGas"]), None)
    } else if args.get("dataGas").is_some() {
        (json_to_u256(&args["dataGas"]), Some("0.0.1"))
    } else {
        (U256::ZERO, None)
    };

    // Nonce: from decoded args if available, otherwise from state (post-increment − 1)
    let nonce = match args.get("nonce") {
        Some(v) if !v.is_null() => json_to_u256(v),
        _ => U256::from(state.nonce.saturating_sub(1)),
    };

    // 3. Determine Safe version from master copy
    let version_str = get_safe_version(pool, state.master_copy.as_slice()).await;
    let safe_version = match version_hint {
        Some(hint) => SafeVersion::from_str(hint).unwrap_or(SafeVersion::V1_3_0),
        None => version_str
            .as_deref()
            .and_then(|v| SafeVersion::from_str(v).ok())
            .unwrap_or(SafeVersion::V1_3_0),
    };

    // 4. Build SafeTx and compute safe_tx_hash (EIP-712)
    let safe_tx = SafeTx {
        safe: state.address,
        to: Address::from_slice(&to_addr),
        value,
        data: Bytes::from(data_bytes.clone()),
        operation,
        safe_tx_gas,
        base_gas,
        gas_price,
        gas_token: Address::from_slice(&gas_token_bytes),
        refund_receiver: Address::from_slice(&refund_receiver_bytes),
        nonce,
    };

    let safe_tx_hash = safe_tx.safe_tx_hash(chain_id, &safe_version);
    let safe_tx_hash_bytes = safe_tx_hash.as_slice().to_vec();

    debug!(
        safe = %format!("0x{}", hex::encode(&decoded.safe_address)),
        safe_tx_hash = %safe_tx_hash,
        nonce = %nonce,
        "computed safe_tx_hash for execTransaction"
    );

    // 5. For L2 events mode, failed = false (SafeMultiSigTransaction event fires only on success)
    let failed = false;

    // 6. Insert MultisigTransaction (upsert: if exists from off-chain proposal, update execution fields)
    let now = chrono::Utc::now();
    sqlx::query(
        r#"
        INSERT INTO history_multisigtransaction (
            safe_tx_hash, safe, ethereum_tx_id, "to", value, data,
            operation, safe_tx_gas, base_gas, gas_price, gas_token,
            refund_receiver, signatures, nonce, failed, origin,
            trusted, created, modified
        ) VALUES (
            $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15,
            '{}'::jsonb, TRUE, $16, $17
        )
        ON CONFLICT (safe_tx_hash) DO UPDATE SET
            ethereum_tx_id = COALESCE(EXCLUDED.ethereum_tx_id, history_multisigtransaction.ethereum_tx_id),
            failed = EXCLUDED.failed,
            signatures = EXCLUDED.signatures,
            trusted = TRUE,
            modified = EXCLUDED.modified
        WHERE history_multisigtransaction.ethereum_tx_id IS NULL
        "#,
    )
    .bind(&safe_tx_hash_bytes)
    .bind(&decoded.safe_address)
    .bind(&ethereum_tx_id)
    .bind(to_addr.as_slice())
    .bind(u256_to_bigdecimal(&value))
    .bind((!data_bytes.is_empty()).then_some(data_bytes.as_slice()))
    .bind(operation as i16)
    .bind(u256_to_bigdecimal(&safe_tx_gas))
    .bind(u256_to_bigdecimal(&base_gas))
    .bind(u256_to_bigdecimal(&gas_price))
    .bind(gas_token_bytes.as_slice())
    .bind(refund_receiver_bytes.as_slice())
    .bind((!signatures_bytes.is_empty()).then_some(signatures_bytes.as_slice()))
    .bind(u256_to_bigdecimal(&nonce))
    .bind(Some(failed))
    .bind(timestamp)
    .bind(now)
    .execute(pool)
    .await
    .map_err(AppError::Database)?;

    // 7. Parse signatures and insert MultisigConfirmation rows
    if !signatures_bytes.is_empty() {
        match SafeSignature::parse_signatures(&signatures_bytes, safe_tx_hash) {
            Ok(sigs) => {
                // Filter out unrecoverable signatures (external safe-eth-rust crate
                // maps ECDSA recovery failures to Address::ZERO instead of Err)
                let sigs: Vec<_> = sigs
                    .into_iter()
                    .filter(|s| s.owner != alloy_primitives::Address::ZERO)
                    .collect();
                for sig in &sigs {
                    let sig_type_val: i16 = match sig.sig_type {
                        SafeSignatureType::Contract => 0,
                        SafeSignatureType::ApprovedHash => 1,
                        SafeSignatureType::Eoa => 2,
                        SafeSignatureType::EthSign => 3,
                    };
                    if let Err(e) = sqlx::query(
                        r#"
                        INSERT INTO history_multisigconfirmation (
                            owner, multisig_transaction_hash, multisig_transaction_id,
                            signature, signature_type, created, modified
                        ) VALUES ($1, $2, $3, $4, $5, $6, $7)
                        ON CONFLICT (multisig_transaction_hash, owner) DO UPDATE SET
                            signature = EXCLUDED.signature,
                            signature_type = EXCLUDED.signature_type,
                            multisig_transaction_id = EXCLUDED.multisig_transaction_id,
                            modified = EXCLUDED.modified
                        "#,
                    )
                    .bind(sig.owner.as_slice())
                    .bind(&safe_tx_hash_bytes)
                    .bind(&safe_tx_hash_bytes) // FK to multisig_transaction
                    .bind(sig.signature_bytes.as_ref())
                    .bind(sig_type_val)
                    .bind(timestamp)
                    .bind(now)
                    .execute(pool)
                    .await
                    {
                        warn!(
                            owner = %sig.owner,
                            error = %e,
                            "failed to insert MultisigConfirmation"
                        );
                    }
                }
                debug!(
                    safe = %format!("0x{}", hex::encode(&decoded.safe_address)),
                    confirmations = sigs.len(),
                    "inserted MultisigConfirmation rows"
                );
            }
            Err(e) => {
                warn!(
                    safe = %format!("0x{}", hex::encode(&decoded.safe_address)),
                    error = %e,
                    "failed to parse signatures for confirmations"
                );
            }
        }
    }

    // 8. Enrich EthereumTx._from with the sender (executor) from decoded args.
    // This handles both fresh indexing and batch reprocessing of existing data.
    if let Some(sender_hex) = args.get("sender").and_then(|v| v.as_str()) {
        let sender_bytes = hex_str_to_bytes(sender_hex);
        if sender_bytes.len() == 20 {
            let _ = sqlx::query(
                "UPDATE history_ethereumtx SET _from = $1 WHERE tx_hash = $2 AND _from = '\\x0000000000000000000000000000000000000000'",
            )
            .bind(&sender_bytes)
            .bind(&ethereum_tx_id)
            .execute(pool)
            .await;
        }
    }

    Ok(())
}

// ─── Conversion helpers ──────────────────────────────────────────────────────

/// Build an empty `SafeState` for a Safe we haven't seen before.
fn initial_safe_state(safe_address: &[u8]) -> SafeState {
    use alloy_primitives::Address;

    let mut addr_bytes = [0u8; 20];
    let len = safe_address.len().min(20);
    addr_bytes[..len].copy_from_slice(&safe_address[..len]);

    SafeState {
        address: Address::from(addr_bytes),
        owners: vec![],
        threshold: 0,
        nonce: 0,
        master_copy: Address::ZERO,
        fallback_handler: Address::ZERO,
        guard: None,
        enabled_modules: vec![],
    }
}

/// Reconstruct a `SafeState` from the stored `SafeLastStatus`.
fn safe_state_from_status(
    status: &common::models::safe_last_status::SafeLastStatus,
    safe_address: &[u8],
) -> SafeState {
    use alloy_primitives::Address;

    let to_address = |b: &[u8]| -> Address {
        let mut arr = [0u8; 20];
        let len = b.len().min(20);
        arr[..len].copy_from_slice(&b[..len]);
        Address::from(arr)
    };

    let state_addr = to_address(safe_address);
    let owners: Vec<Address> = status.owners.iter().map(|o| to_address(o)).collect();
    let master_copy = to_address(&status.master_copy);
    let fallback_handler = to_address(&status.fallback_handler);
    let guard = status.guard.as_deref().map(to_address);
    let enabled_modules: Vec<Address> =
        status.enabled_modules.iter().map(|m| to_address(m)).collect();

    let threshold: u64 = status.threshold.to_string().parse().unwrap_or(0);
    let nonce: u64 = status.nonce.to_string().parse().unwrap_or(0);

    SafeState {
        address: state_addr,
        owners,
        threshold,
        nonce,
        master_copy,
        fallback_handler,
        guard,
        enabled_modules,
    }
}

/// Convert an updated `SafeState` back into a `SafeLastStatus` row.
fn safe_last_status_from_state(
    state: &SafeState,
    internal_tx_id: i64,
) -> common::models::safe_last_status::SafeLastStatus {
    use sqlx::types::BigDecimal;

    let addr_bytes = |a: &alloy_primitives::Address| -> Vec<u8> {
        a.as_slice().to_vec()
    };

    common::models::safe_last_status::SafeLastStatus {
        address: addr_bytes(&state.address),
        internal_tx_id,
        owners: state.owners.iter().map(addr_bytes).collect(),
        threshold: BigDecimal::from(state.threshold),
        nonce: BigDecimal::from(state.nonce),
        master_copy: addr_bytes(&state.master_copy),
        fallback_handler: addr_bytes(&state.fallback_handler),
        guard: state.guard.as_ref().map(addr_bytes),
        enabled_modules: state.enabled_modules.iter().map(addr_bytes).collect(),
    }
}

/// Map a `function_name` + JSON args into a `SafeFunction` variant.
///
/// Returns `None` for unknown / un-mappable function names.
fn decode_to_safe_function(
    decoded: &common::models::internal_tx_decoded::InternalTxDecoded,
) -> Option<SafeFunction> {
    use alloy_primitives::Address;

    let args = &decoded.arguments;

    let parse_addr = |field: &str| -> Option<Address> {
        let hex = args[field].as_str()?;
        let s = hex.strip_prefix("0x").unwrap_or(hex);
        if s.len() != 40 {
            return None;
        }
        let mut b = [0u8; 20];
        for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
            b[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        }
        Some(Address::from(b))
    };

    let parse_u64 = |field: &str| -> Option<u64> {
        if let Some(n) = args[field].as_u64() {
            return Some(n);
        }
        if let Some(s) = args[field].as_str() {
            return s.parse().ok();
        }
        None
    };

    match decoded.function_name.as_str() {
        "setup" => {
            let owners: Vec<Address> = args["_owners"]
                .as_array()?
                .iter()
                .filter_map(|v| {
                    let hex = v.as_str()?;
                    let s = hex.strip_prefix("0x").unwrap_or(hex);
                    if s.len() != 40 {
                        return None;
                    }
                    let mut b = [0u8; 20];
                    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
                        b[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
                    }
                    Some(Address::from(b))
                })
                .collect();
            let threshold = parse_u64("_threshold")?;
            let fallback_handler =
                parse_addr("fallbackHandler").unwrap_or(Address::ZERO);
            // master_copy comes from SafeSetup event topics[1] (initiator),
            // injected as "masterCopy" by decode_safe_setup_args.
            // Falls back to "_to" for tracing mode compatibility.
            let master_copy = parse_addr("masterCopy")
                .or_else(|| parse_addr("_to"))
                .unwrap_or(Address::ZERO);
            Some(SafeFunction::Setup {
                owners,
                threshold,
                fallback_handler,
                master_copy,
            })
        }
        "addOwnerWithThreshold" => Some(SafeFunction::AddOwnerWithThreshold {
            owner: parse_addr("owner")?,
            // L2 events (AddedOwner) don't carry threshold → None preserves current.
            threshold: parse_u64("_threshold"),
        }),
        // Python handles both names in the same branch (BUG-P3-006 fix).
        "removeOwner" | "removeOwnerWithThreshold" => Some(SafeFunction::RemoveOwner {
            prev_owner: parse_addr("prevOwner").unwrap_or(Address::ZERO),
            owner: parse_addr("owner")?,
            // L2 events (RemovedOwner) don't carry threshold → None preserves current.
            threshold: parse_u64("_threshold"),
        }),
        "swapOwner" => Some(SafeFunction::SwapOwner {
            prev_owner: parse_addr("prevOwner").unwrap_or(Address::ZERO),
            old_owner: parse_addr("oldOwner")?,
            new_owner: parse_addr("newOwner")?,
        }),
        "changeThreshold" => Some(SafeFunction::ChangeThreshold {
            threshold: parse_u64("_threshold")?,
        }),
        "changeMasterCopy" => Some(SafeFunction::ChangeMasterCopy {
            master_copy: parse_addr("_masterCopy")?,
        }),
        "setFallbackHandler" => Some(SafeFunction::SetFallbackHandler {
            handler: parse_addr("handler")?,
        }),
        "setGuard" => {
            let guard = parse_addr("guard");
            Some(SafeFunction::SetGuard {
                guard: guard.filter(|a| !a.is_zero()),
            })
        }
        "enableModule" => Some(SafeFunction::EnableModule {
            module: parse_addr("module")?,
        }),
        "disableModule" => Some(SafeFunction::DisableModule {
            prev_module: parse_addr("prevModule").unwrap_or(Address::ZERO),
            module: parse_addr("module")?,
        }),
        "execTransaction" => {
            // nonce comes from additionalInfo decode; None → use current state nonce.
            let nonce = parse_u64("nonce");
            Some(SafeFunction::ExecTransaction { nonce })
        }
        // L2 module tx events — no state change.  Return None so the caller
        // handles them in the dedicated module-tx path (insert ModuleTransaction
        // + SafeRelevantTransaction) without creating a spurious SafeStatus row.
        "execTransactionFromModule" | "execTransactionFromModuleReturnData" => None,
        "approveHash" => {
            let hash_hex = args["hashToApprove"].as_str()?;
            let s = hash_hex.strip_prefix("0x").unwrap_or(hash_hex);
            if s.len() != 64 {
                return None;
            }
            let mut b = [0u8; 32];
            for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
                b[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
            }
            let owner = parse_addr("owner")?;
            Some(SafeFunction::ApproveHash {
                hash: alloy_primitives::B256::from(b),
                owner,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_processor_is_constructible() {
        let _ = std::marker::PhantomData::<TxProcessorService>;
    }

    #[test]
    fn decode_exec_transaction() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 1,
            function_name: "execTransaction".to_string(),
            arguments: serde_json::json!({ "nonce": 5 }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::ExecTransaction { nonce }) => assert_eq!(nonce, Some(5)),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn decode_change_threshold() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 2,
            function_name: "changeThreshold".to_string(),
            arguments: serde_json::json!({ "_threshold": 3 }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::ChangeThreshold { threshold }) => assert_eq!(threshold, 3),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn decode_remove_owner_with_threshold_alias() {
        // Python handles "removeOwnerWithThreshold" in the same branch as "removeOwner".
        // Ensure the alias maps to SafeFunction::RemoveOwner (BUG-P3-006).
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 10,
            function_name: "removeOwnerWithThreshold".to_string(),
            arguments: serde_json::json!({
                "prevOwner": "0x0000000000000000000000000000000000000001",
                "owner":     "0x0000000000000000000000000000000000000002",
                "_threshold": 1
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::RemoveOwner { .. }) => {}
            other => panic!("expected RemoveOwner, got: {other:?}"),
        }
    }

    #[test]
    fn decode_remove_owner_standard_name_still_works() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 11,
            function_name: "removeOwner".to_string(),
            arguments: serde_json::json!({
                "prevOwner": "0x0000000000000000000000000000000000000001",
                "owner":     "0x0000000000000000000000000000000000000002",
                "_threshold": 1
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::RemoveOwner { .. }) => {}
            other => panic!("expected RemoveOwner, got: {other:?}"),
        }
    }

    #[test]
    fn decode_unknown_function_returns_none() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 3,
            function_name: "unknownFunction".to_string(),
            arguments: serde_json::json!({}),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        assert!(decode_to_safe_function(&decoded).is_none());
    }

    // ── Ported from Python test_tx_processor_with_factory (decode layer) ──

    #[test]
    fn decode_setup() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 20,
            function_name: "setup".to_string(),
            arguments: serde_json::json!({
                "_owners": [
                    "0x1111111111111111111111111111111111111111",
                    "0x2222222222222222222222222222222222222222"
                ],
                "_threshold": 2,
                "fallbackHandler": "0xcccccccccccccccccccccccccccccccccccccccc",
                "_to": "0xbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::Setup {
                owners,
                threshold,
                fallback_handler,
                master_copy,
            }) => {
                assert_eq!(owners.len(), 2);
                assert_eq!(threshold, 2);
                assert_ne!(fallback_handler, alloy_primitives::Address::ZERO);
                assert_ne!(master_copy, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected Setup, got: {other:?}"),
        }
    }

    #[test]
    fn decode_add_owner_with_threshold() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 21,
            function_name: "addOwnerWithThreshold".to_string(),
            arguments: serde_json::json!({
                "owner": "0x3333333333333333333333333333333333333333",
                "_threshold": 2
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::AddOwnerWithThreshold { owner, threshold }) => {
                assert_ne!(owner, alloy_primitives::Address::ZERO);
                assert_eq!(threshold, Some(2));
            }
            other => panic!("expected AddOwnerWithThreshold, got: {other:?}"),
        }
    }

    #[test]
    fn decode_swap_owner() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 22,
            function_name: "swapOwner".to_string(),
            arguments: serde_json::json!({
                "prevOwner": "0x0000000000000000000000000000000000000001",
                "oldOwner": "0x1111111111111111111111111111111111111111",
                "newOwner": "0x2222222222222222222222222222222222222222"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::SwapOwner {
                old_owner,
                new_owner,
                ..
            }) => {
                assert_ne!(old_owner, alloy_primitives::Address::ZERO);
                assert_ne!(new_owner, alloy_primitives::Address::ZERO);
                assert_ne!(old_owner, new_owner);
            }
            other => panic!("expected SwapOwner, got: {other:?}"),
        }
    }

    #[test]
    fn decode_change_master_copy() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 23,
            function_name: "changeMasterCopy".to_string(),
            arguments: serde_json::json!({
                "_masterCopy": "0xdddddddddddddddddddddddddddddddddddddddd"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::ChangeMasterCopy { master_copy }) => {
                assert_ne!(master_copy, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected ChangeMasterCopy, got: {other:?}"),
        }
    }

    #[test]
    fn decode_set_fallback_handler() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 24,
            function_name: "setFallbackHandler".to_string(),
            arguments: serde_json::json!({
                "handler": "0xeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::SetFallbackHandler { handler }) => {
                assert_ne!(handler, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected SetFallbackHandler, got: {other:?}"),
        }
    }

    #[test]
    fn decode_enable_module() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 25,
            function_name: "enableModule".to_string(),
            arguments: serde_json::json!({
                "module": "0x7777777777777777777777777777777777777777"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::EnableModule { module }) => {
                assert_ne!(module, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected EnableModule, got: {other:?}"),
        }
    }

    #[test]
    fn decode_disable_module() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 26,
            function_name: "disableModule".to_string(),
            arguments: serde_json::json!({
                "prevModule": "0x0000000000000000000000000000000000000001",
                "module": "0x7777777777777777777777777777777777777777"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::DisableModule { module, .. }) => {
                assert_ne!(module, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected DisableModule, got: {other:?}"),
        }
    }

    #[test]
    fn decode_set_guard() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        // Non-zero guard
        let decoded = InternalTxDecoded {
            internal_tx_id: 27,
            function_name: "setGuard".to_string(),
            arguments: serde_json::json!({
                "guard": "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::SetGuard { guard }) => {
                assert!(guard.is_some());
            }
            other => panic!("expected SetGuard with Some, got: {other:?}"),
        }

        // Zero address guard -> None
        let decoded_zero = InternalTxDecoded {
            internal_tx_id: 28,
            function_name: "setGuard".to_string(),
            arguments: serde_json::json!({
                "guard": "0x0000000000000000000000000000000000000000"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded_zero) {
            Some(SafeFunction::SetGuard { guard }) => {
                assert!(guard.is_none(), "zero address guard should map to None");
            }
            other => panic!("expected SetGuard with None, got: {other:?}"),
        }
    }

    #[test]
    fn decode_approve_hash() {
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 29,
            function_name: "approveHash".to_string(),
            arguments: serde_json::json!({
                "hashToApprove": "0x4c15b21b9c3b57aebba3c274bf0a437950bd0eea46bc7a7b2df892f91f720311",
                "owner": "0x1111111111111111111111111111111111111111"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::ApproveHash { hash, owner }) => {
                assert_ne!(hash, alloy_primitives::B256::ZERO);
                assert_ne!(owner, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected ApproveHash, got: {other:?}"),
        }
    }

    #[test]
    fn decode_exec_transaction_with_string_nonce() {
        // Python sometimes passes nonce as string in JSON arguments
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 30,
            function_name: "execTransaction".to_string(),
            arguments: serde_json::json!({ "nonce": "42" }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::ExecTransaction { nonce }) => assert_eq!(nonce, Some(42)),
            other => panic!("expected ExecTransaction with nonce=42, got: {other:?}"),
        }
    }

    #[test]
    fn decode_setup_with_missing_fallback_handler_defaults_to_zero() {
        // In Python, fallback_handler may be missing for early safes
        use common::models::internal_tx_decoded::InternalTxDecoded;
        let decoded = InternalTxDecoded {
            internal_tx_id: 31,
            function_name: "setup".to_string(),
            arguments: serde_json::json!({
                "_owners": ["0x1111111111111111111111111111111111111111"],
                "_threshold": 1,
                "_to": "0xbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        match decode_to_safe_function(&decoded) {
            Some(SafeFunction::Setup {
                fallback_handler, ..
            }) => {
                assert_eq!(fallback_handler, alloy_primitives::Address::ZERO);
            }
            other => panic!("expected Setup, got: {other:?}"),
        }
    }

    // ── json_to_u256 helper tests ──

    #[test]
    fn json_to_u256_integer() {
        let val = serde_json::json!(42);
        assert_eq!(json_to_u256(&val), alloy_primitives::U256::from(42));
    }

    #[test]
    fn json_to_u256_string_decimal() {
        let val = serde_json::json!("1000000000000000000");
        assert_eq!(
            json_to_u256(&val),
            alloy_primitives::U256::from(1_000_000_000_000_000_000u64)
        );
    }

    #[test]
    fn json_to_u256_string_hex() {
        let val = serde_json::json!("0xff");
        assert_eq!(json_to_u256(&val), alloy_primitives::U256::from(255));
    }

    #[test]
    fn json_to_u256_null_returns_zero() {
        assert_eq!(
            json_to_u256(&serde_json::Value::Null),
            alloy_primitives::U256::ZERO
        );
    }

    #[test]
    fn json_to_u256_large_string() {
        // Larger than u64::MAX
        let val = serde_json::json!("100000000000000000000");
        let expected = alloy_primitives::U256::from(100_000_000_000_000_000_000u128);
        assert_eq!(json_to_u256(&val), expected);
    }

    // ── hex_str_to_bytes tests ──

    #[test]
    fn hex_str_to_bytes_basic() {
        assert_eq!(hex_str_to_bytes("0xabcd"), vec![0xab, 0xcd]);
        assert!(hex_str_to_bytes("0x").is_empty());
        assert_eq!(hex_str_to_bytes("abcd"), vec![0xab, 0xcd]);
    }

    #[test]
    fn hex_str_to_bytes_empty() {
        let empty: Vec<u8> = vec![];
        assert_eq!(hex_str_to_bytes(""), empty);
        assert_eq!(hex_str_to_bytes("0x"), empty);
    }

    #[test]
    fn hex_str_to_bytes_mixed_case() {
        assert_eq!(hex_str_to_bytes("0xAbCd"), vec![0xab, 0xcd]);
    }

    // ── u256_to_bigdecimal tests ──

    #[test]
    fn u256_to_bigdecimal_zero() {
        assert_eq!(
            u256_to_bigdecimal(&alloy_primitives::U256::ZERO),
            BigDecimal::from(0)
        );
    }

    #[test]
    fn u256_to_bigdecimal_large() {
        let val = alloy_primitives::U256::from(1_000_000_000_000_000_000u64);
        let bd = u256_to_bigdecimal(&val);
        assert_eq!(bd.to_string(), "1000000000000000000");
    }

    // ── json_to_addr_bytes tests ──

    #[test]
    fn json_to_addr_bytes_valid() {
        let val = serde_json::json!("0x1111111111111111111111111111111111111111");
        let bytes = json_to_addr_bytes(&val);
        assert!(bytes.is_some());
        assert_eq!(bytes.unwrap().len(), 20);
    }

    #[test]
    fn json_to_addr_bytes_invalid() {
        // Too short
        assert!(json_to_addr_bytes(&serde_json::json!("0xabcd")).is_none());
        // Not a string
        assert!(json_to_addr_bytes(&serde_json::json!(42)).is_none());
    }

    // ── initial_safe_state test ──

    #[test]
    fn initial_state_is_empty() {
        let addr = vec![0x11u8; 20];
        let state = initial_safe_state(&addr);
        assert!(state.owners.is_empty());
        assert_eq!(state.threshold, 0);
        assert_eq!(state.nonce, 0);
        assert_eq!(state.master_copy, alloy_primitives::Address::ZERO);
        assert_eq!(state.fallback_handler, alloy_primitives::Address::ZERO);
        assert!(state.guard.is_none());
        assert!(state.enabled_modules.is_empty());
    }

    // ── safe_state_from_status / safe_last_status_from_state roundtrip ──

    #[test]
    fn state_to_status_roundtrip() {
        use alloy_primitives::Address;

        let owner1 = Address::repeat_byte(0x11);
        let owner2 = Address::repeat_byte(0x22);
        let mc = Address::repeat_byte(0xBB);
        let fh = Address::repeat_byte(0xCC);
        let module = Address::repeat_byte(0x77);
        let guard = Address::repeat_byte(0xAB);

        let state = SafeState {
            address: Address::repeat_byte(0xAA),
            owners: vec![owner1, owner2],
            threshold: 2,
            nonce: 5,
            master_copy: mc,
            fallback_handler: fh,
            guard: Some(guard),
            enabled_modules: vec![module],
        };

        // Convert to SafeLastStatus
        let status = safe_last_status_from_state(&state, 99);
        assert_eq!(status.address, state.address.as_slice().to_vec());
        assert_eq!(status.owners.len(), 2);
        assert_eq!(status.threshold, sqlx::types::BigDecimal::from(2u64));
        assert_eq!(status.nonce, sqlx::types::BigDecimal::from(5u64));
        assert_eq!(status.internal_tx_id, 99);
        assert!(status.guard.is_some());
        assert_eq!(status.enabled_modules.len(), 1);

        // Convert back to SafeState
        let recovered = safe_state_from_status(&status, &status.address);
        assert_eq!(recovered.owners, state.owners);
        assert_eq!(recovered.threshold, state.threshold);
        assert_eq!(recovered.nonce, state.nonce);
        assert_eq!(recovered.master_copy, state.master_copy);
        assert_eq!(recovered.fallback_handler, state.fallback_handler);
        assert_eq!(recovered.guard, state.guard);
        assert_eq!(recovered.enabled_modules, state.enabled_modules);
    }

    // ── Ported from Python test_tx_processor_is_failed ────────────────────

    /// Port of Python test_tx_processor_is_failed — Safe < 1.1.1.
    /// Event: ExecutionFailed(bytes32 txHash) where data == safe_tx_hash.
    #[test]
    fn is_failed_safe_pre_1_1_1() {
        let safe_tx_hash =
            "0x0034bff0dedc4c75f43df64a179ff26d56b99fa742fcfaeeee51e2da4e279b67";
        let logs = vec![serde_json::json!({
            "data": safe_tx_hash,
            "topics": [
                "0xabfd711ecdd15ae3a6b3ad16ff2e9d81aec026a39d16725ee164be4fbf857a7c"
            ]
        })];
        assert!(
            is_failed(&logs, safe_tx_hash),
            "must detect ExecutionFailed for Safe < 1.1.1"
        );
        // Different hash should not match
        assert!(
            !is_failed(&logs, "0x0000000000000000000000000000000000000000000000000000000000000001"),
            "must not match a different safe_tx_hash"
        );
    }

    /// Port of Python test_tx_processor_is_failed — Safe >= 1.1.1 (v1.3.0 layout).
    /// Event: ExecutionFailure(bytes32 txHash, uint256 payment) where txHash is in data.
    #[test]
    fn is_failed_safe_v130() {
        let safe_tx_hash =
            "0x4c15b21b9c3b57aebba3c274bf0a437950bd0eea46bc7a7b2df892f91f720311";
        let logs = vec![serde_json::json!({
            "data": "0x4c15b21b9c3b57aebba3c274bf0a437950bd0eea46bc7a7b2df892f91f7203110000000000000000000000000000000000000000000000000000000000000000",
            "topics": [
                "0x23428b18acfb3ea64b08dc0c1d296ea9c09702c09083ca5272e64d115b687d23"
            ]
        })];
        assert!(
            is_failed(&logs, safe_tx_hash),
            "must detect ExecutionFailure for Safe >= 1.1.1"
        );
        assert!(
            !is_failed(&logs, "0x0000000000000000000000000000000000000000000000000000000000000001"),
            "must not match a different safe_tx_hash"
        );
    }

    /// Port of Python test_tx_processor_is_failed — Safe >= 1.4.1.
    /// Event: ExecutionFailure(bytes32 indexed txHash, uint256 payment) where txHash is in topics[1].
    #[test]
    fn is_failed_safe_v141() {
        let safe_tx_hash =
            "0x4c15b21b9c3b57aebba3c274bf0a437950bd0eea46bc7a7b2df892f91f720311";
        let logs = vec![serde_json::json!({
            "data": "0000000000000000000000000000000000000000000000000000000000000000",
            "topics": [
                "0x23428b18acfb3ea64b08dc0c1d296ea9c09702c09083ca5272e64d115b687d23",
                safe_tx_hash
            ]
        })];
        assert!(
            is_failed(&logs, safe_tx_hash),
            "must detect ExecutionFailure for Safe >= 1.4.1 with indexed txHash"
        );
        assert!(
            !is_failed(&logs, "0x0000000000000000000000000000000000000000000000000000000000000001"),
            "must not match a different safe_tx_hash"
        );
    }

    /// is_failed returns false when logs are empty.
    #[test]
    fn is_failed_empty_logs() {
        assert!(!is_failed(&[], "0xabcd"));
    }

    /// is_failed returns false when topic0 does not match any failure event.
    #[test]
    fn is_failed_non_failure_event() {
        let logs = vec![serde_json::json!({
            "data": "0x0000000000000000000000000000000000000000000000000000000000000001",
            "topics": [
                "0x442e715f626346e8c54381002da614f62bee8d27386535b2521ec8540898556e"
            ]
        })];
        assert!(
            !is_failed(&logs, "0x0000000000000000000000000000000000000000000000000000000000000001"),
            "ExecutionSuccess topic should not be detected as failed"
        );
    }

    // ── Ported from Python test_tx_is_version_breaking_signatures ─────────

    #[test]
    fn version_breaking_signatures_forward() {
        assert!(is_version_breaking_signatures("0.0.1", "1.1.1"));
        assert!(is_version_breaking_signatures("0.0.1", "1.3.0"));
        assert!(is_version_breaking_signatures("0.0.1", "1.4.0"));
        assert!(is_version_breaking_signatures("1.0.0", "1.3.0"));
        assert!(is_version_breaking_signatures("1.1.1", "1.3.0"));
        assert!(is_version_breaking_signatures("1.2.0", "1.3.0"));
        assert!(is_version_breaking_signatures("1.2.1", "1.4.0"));
        assert!(!is_version_breaking_signatures("1.0.0", "1.2.2"));
        assert!(!is_version_breaking_signatures("1.1.0", "1.2.0"));
        assert!(!is_version_breaking_signatures("0.0.1", "0.9.0"));
    }

    #[test]
    fn version_breaking_signatures_reversed() {
        assert!(is_version_breaking_signatures("1.1.1", "0.0.1"));
        assert!(is_version_breaking_signatures("1.3.0", "0.0.1"));
        assert!(is_version_breaking_signatures("1.3.0", "1.0.0"));
        assert!(is_version_breaking_signatures("1.3.0", "1.1.1"));
        assert!(is_version_breaking_signatures("1.3.0", "1.2.0"));
        assert!(is_version_breaking_signatures("1.4.0", "1.2.1"));
        assert!(!is_version_breaking_signatures("1.2.2", "1.0.0"));
        assert!(!is_version_breaking_signatures("1.2.0", "1.1.0"));
        assert!(!is_version_breaking_signatures("0.9.0", "0.0.1"));
    }
}
