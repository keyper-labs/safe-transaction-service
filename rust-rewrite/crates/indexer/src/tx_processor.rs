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
use safe_protocol::{SafeFunction, SafeProcessor, SafeState};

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

        let pending = itd_repo.pending_for_safe(safe_address).await?;

        if pending.is_empty() {
            debug!(
                safe = hex_addr(safe_address),
                "no pending decoded txs, skipping"
            );
            return Ok(0);
        }

        // Load or build initial state.
        let current_status = status_repo.find_by_address(safe_address).await?;
        let has_prior_status = current_status.is_some();

        let mut state = match current_status {
            Some(ref s) => safe_state_from_status(s, safe_address),
            None => initial_safe_state(safe_address),
        };

        let mut processed = 0usize;
        let safe_hex = hex_addr(safe_address);

        info!(
            safe = %safe_hex,
            pending = pending.len(),
            has_prior_status,
            "processing decoded txs"
        );

        for decoded in &pending {
            // If we have no SafeLastStatus and the current event is NOT "setup",
            // skip state update but still mark as processed (matches Python behavior).
            // Python: if not safe_last_status → processed_successfully = False, but
            // the decoded tx IS always marked processed.
            if !has_prior_status && processed == 0 && decoded.function_name != "setup" {
                warn!(
                    safe = %safe_hex,
                    function = %decoded.function_name,
                    itx_id = decoded.internal_tx_id,
                    "no SafeLastStatus and no setup processed yet, marking as processed without state update"
                );
                itd_repo.mark_processed(decoded.internal_tx_id).await?;
                continue;
            }

            let func = match decode_to_safe_function(decoded) {
                Some(f) => {
                    trace!(
                        safe = %safe_hex,
                        function = %decoded.function_name,
                        itx_id = decoded.internal_tx_id,
                        "decoded → {:?}",
                        std::mem::discriminant(&f)
                    );
                    f
                }
                None => {
                    warn!(
                        safe = %safe_hex,
                        function = %decoded.function_name,
                        itx_id = decoded.internal_tx_id,
                        args_keys = ?decoded.arguments.as_object().map(|o| o.keys().collect::<Vec<_>>()),
                        "unknown function name, skipping"
                    );
                    itd_repo.mark_processed(decoded.internal_tx_id).await?;
                    continue;
                }
            };

            let is_exec = decoded.function_name == "execTransaction";

            match SafeProcessor::apply(&state, func) {
                Ok(new_state) => {
                    debug!(
                        safe = %safe_hex,
                        function = %decoded.function_name,
                        itx_id = decoded.internal_tx_id,
                        nonce = new_state.nonce,
                        owners = new_state.owners.len(),
                        threshold = new_state.threshold,
                        master_copy = %hex_addr(new_state.master_copy.as_slice()),
                        "state transition OK"
                    );
                    state = new_state;
                    itd_repo.mark_processed(decoded.internal_tx_id).await?;
                    processed += 1;

                    // Insert SafeStatus snapshot for this state change (mirrors Django signal).
                    if let Err(e) = insert_safe_status(
                        &self.pool,
                        decoded.internal_tx_id,
                        &state,
                    )
                    .await
                    {
                        warn!(
                            safe = %safe_hex,
                            itx_id = decoded.internal_tx_id,
                            error = %e,
                            "failed to insert SafeStatus row"
                        );
                    }

                    // For execTransaction, also create SafeRelevantTransaction.
                    if is_exec {
                        if let Err(e) = insert_relevant_tx(
                            &self.pool,
                            decoded.internal_tx_id,
                            safe_address,
                        )
                        .await
                        {
                            warn!(
                                safe = %safe_hex,
                                itx_id = decoded.internal_tx_id,
                                error = %e,
                                "failed to insert SafeRelevantTransaction"
                            );
                        }
                    }
                }
                Err(e) => {
                    warn!(
                        safe = %safe_hex,
                        function = %decoded.function_name,
                        itx_id = decoded.internal_tx_id,
                        error = %e,
                        "SafeProcessor::apply error, marking as processed"
                    );
                    itd_repo.mark_processed(decoded.internal_tx_id).await?;
                }
            }
        }

        // Persist updated state only when something changed.
        if processed > 0 {
            let last_itx_id = pending
                .last()
                .map(|d| d.internal_tx_id)
                .unwrap_or_default();

            let is_new = current_status.is_none();
            let new_status = safe_last_status_from_state(&state, last_itx_id);
            info!(
                safe = %safe_hex,
                last_itx_id,
                is_new,
                "UPSERTING SafeLastStatus"
            );
            status_repo.upsert(&new_status).await?;

            info!(
                safe = %safe_hex,
                processed,
                nonce = state.nonce,
                owners = state.owners.len(),
                threshold = state.threshold,
                master_copy = %hex_addr(state.master_copy.as_slice()),
                "Safe state updated"
            );

            // Emit event if publisher is configured.
            if let Some(ref publisher) = self.event_publisher {
                let addr_hex = hex_addr(safe_address);
                let event = if is_new {
                    SafeEvent::SafeCreated {
                        address: addr_hex,
                        tx_hash: String::new(),
                        block_number: 0,
                        chain_id: self.chain_id.clone(),
                    }
                } else {
                    SafeEvent::ExecutedMultisigTransaction {
                        address: addr_hex,
                        safe_tx_hash: String::new(),
                        tx_hash: String::new(),
                        failed: "false".to_string(),
                        chain_id: self.chain_id.clone(),
                    }
                };
                if let Err(e) = publisher.publish(&event).await {
                    warn!(error = %e, "failed to publish event");
                }
            }
        }

        Ok(processed)
    }
}

// ─── Transaction failure detection ───────────────────────────────────────────

/// Execution failure event topic0 values.
///
/// Safe < 1.1.1: `ExecutionFailed(bytes32 txHash)` — topic0 only
/// Safe >= 1.1.1: `ExecutionFailure(bytes32 txHash, uint256 payment)` — txHash in data (v1.3.0)
///   or indexed (v1.4.1)
const EXECUTION_FAILED_TOPIC: &str =
    "0xabfd711ecdd15ae3a6b3ad16ff2e9d81aec026a39d16725ee164be4fbf857a7c";
const EXECUTION_FAILURE_TOPIC: &str =
    "0x23428b18acfb3ea64b08dc0c1d296ea9c09702c09083ca5272e64d115b687d23";

/// Check if a transaction is a failed Safe execution by examining log topics/data.
///
/// Mirrors Python's `SafeTxProcessor.is_failed()`:
/// - For Safe < 1.1.1: look for `ExecutionFailed(bytes32)` where data == safe_tx_hash
/// - For Safe >= 1.1.1 (v1.3.0 layout): look for `ExecutionFailure(bytes32, uint256)` where
///   `data[0..66]` == safe_tx_hash
/// - For Safe >= 1.4.1: look for `ExecutionFailure` where `topics[1]` == safe_tx_hash
pub fn is_failed(logs: &[serde_json::Value], safe_tx_hash: &str) -> bool {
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
pub fn is_version_breaking_signatures(old_version: &str, new_version: &str) -> bool {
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

// ─── Conversion helpers ──────────────────────────────────────────────────────

fn hex_addr(b: &[u8]) -> String {
    format!("0x{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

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
        // L2 module tx events — no state change, just mark as processed.
        // Returning ApproveHash with zero values as a no-op (no state change).
        "execTransactionFromModule" | "execTransactionFromModuleReturnData" => {
            Some(SafeFunction::ApproveHash {
                hash: alloy_primitives::B256::ZERO,
                owner: Address::ZERO,
            })
        }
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

    // ── hex_addr helper test ──

    #[test]
    fn hex_addr_formats_correctly() {
        let addr = vec![0xABu8, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89,
                        0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89,
                        0xAB, 0xCD, 0xEF, 0x42];
        let formatted = hex_addr(&addr);
        assert!(formatted.starts_with("0x"));
        assert_eq!(formatted.len(), 42); // "0x" + 40 hex chars
        assert_eq!(formatted, "0xabcdef0123456789abcdef0123456789abcdef42");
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
