use alloy_primitives::B256;
use alloy_sol_types::{sol, SolEvent};

use crate::provider::EthLog;

// ─── Solidity event ABIs ────────────────────────────────────────────────────

// ProxyFactory events are declared in sub-modules so the Rust type can have a
// versioned name while keeping the correct Solidity event name (and therefore
// the correct topic0 / SIGNATURE_HASH).
//
// The real on-chain events are:
//   v1.1.1 GnosisSafeProxyFactory: event ProxyCreation(address proxy)
//   v1.3.0+ GnosisSafeProxyFactory: event ProxyCreation(address proxy, address singleton)
//   v1.4.1  GnosisSafeProxyFactory: event ProxyCreation(address indexed proxy, address singleton)

pub mod proxy_v111 {
    use alloy_sol_types::sol;
    sol! {
        /// v1.1.1: proxy is non-indexed.
        event ProxyCreation(address proxy);
    }
}
pub mod proxy_v130 {
    use alloy_sol_types::sol;
    sol! {
        /// v1.3.0: proxy and singleton are both non-indexed.
        event ProxyCreation(address proxy, address singleton);
    }
}

pub use proxy_v111::ProxyCreation as ProxyCreationV111;
pub use proxy_v130::ProxyCreation as ProxyCreationV130;

sol! {
    // ── Safe lifecycle events (v1.3.0 layout) ───────────────────────────
    event SafeSetup(
        address indexed initiator,
        address[] owners,
        uint256 threshold,
        address initializer,
        address fallbackHandler
    );
    event ApproveHash(bytes32 indexed approvedHash, address indexed owner);
    event SignMsg(bytes32 indexed msgHash);
    /// v1.3.0 — txHash non-indexed
    event ExecutionFailure(bytes32 txHash, uint256 payment);
    /// v1.3.0 — txHash non-indexed
    event ExecutionSuccess(bytes32 txHash, uint256 payment);

    /// Emitted by SafeL2 on every `execTransaction` call.
    event SafeMultiSigTransaction(
        address to,
        uint256 value,
        bytes data,
        uint8 operation,
        uint256 safeTxGas,
        uint256 baseGas,
        uint256 gasPrice,
        address gasToken,
        address refundReceiver,
        bytes signatures,
        bytes additionalInfo
    );

    // ── Module events (v1.3.0 layout) ───────────────────────────────────
    /// v1.3.0 — non-indexed
    event EnabledModule(address module);
    /// v1.3.0 — non-indexed
    event DisabledModule(address module);
    /// Emitted by execTransactionFromModule (L2 mode)
    event SafeModuleTransaction(
        address module,
        address to,
        uint256 value,
        bytes data,
        uint8 operation
    );
    /// Emitted when a module transaction succeeds (topic only; no decoded row)
    event ExecutionFromModuleSuccess(address indexed module);
    /// Emitted when a module transaction fails (topic only; no decoded row)
    event ExecutionFromModuleFailure(address indexed module);

    // ── Owner / threshold events (v1.3.0 layout) ─────────────────────────
    /// v1.3.0 — non-indexed
    event AddedOwner(address owner);
    /// v1.3.0 — non-indexed
    event RemovedOwner(address owner);
    event ChangedThreshold(uint256 threshold);

    // ── Misc Safe events (v1.3.0 layout) ─────────────────────────────────
    /// v1.3.0 — non-indexed
    event ChangedFallbackHandler(address handler);
    /// v1.3.0 — non-indexed
    event ChangedGuard(address guard);
    /// v1.5.0 — emitted when module guard is changed
    event ChangedModuleGuard(address moduleGuard);
    /// v1.1.1 — emitted on Safe master copy upgrade
    event ChangedMasterCopy(address masterCopy);
    event SafeReceived(address indexed sender, uint256 value);

    // ── ERC-20 Transfer ──────────────────────────────────────────────────
    event Transfer(address indexed from, address indexed to, uint256 value);
}

/// v1.4.1 event variants where some parameters became `indexed`.
///
/// These share the same topic0 as the v1.3.0 variants above because `indexed`
/// does not affect the event signature string used for keccak256.  The
/// difference is in log layout: indexed params appear in `topics[n]` instead
/// of `data`.
///
/// Declaring the same Solidity event name inside a sub-module produces a
/// distinct Rust type while keeping `SIGNATURE_HASH` identical to the v1.3.0
/// variant.
pub mod v141 {
    use alloy_sol_types::sol;

    sol! {
        event ExecutionFailure(bytes32 indexed txHash, uint256 payment);
        event ExecutionSuccess(bytes32 indexed txHash, uint256 payment);
        event EnabledModule(address indexed module);
        event DisabledModule(address indexed module);
        event AddedOwner(address indexed owner);
        event RemovedOwner(address indexed owner);
        event ChangedFallbackHandler(address indexed handler);
        event ChangedGuard(address indexed guard);
        /// v1.4.1 ProxyFactory: proxy becomes indexed (same topic0 as proxy_v130::ProxyCreation)
        event ProxyCreation(address indexed proxy, address singleton);
    }
}

// ─── Topic-0 helpers ────────────────────────────────────────────────────────

/// Returns the `topic0` (keccak256 of the event signature) for every Safe
/// event we want to index.  These are used to build `eth_getLogs` filters.
///
/// v1.4.1 indexed variants share the same topic0 as v1.3.0 counterparts
/// (`indexed` does not affect the signature hash), so they are not listed
/// separately.
pub fn safe_event_topics() -> Vec<B256> {
    vec![
        SafeSetup::SIGNATURE_HASH,
        ApproveHash::SIGNATURE_HASH,
        SignMsg::SIGNATURE_HASH,
        ExecutionFailure::SIGNATURE_HASH,
        ExecutionSuccess::SIGNATURE_HASH,
        SafeMultiSigTransaction::SIGNATURE_HASH,
        SafeModuleTransaction::SIGNATURE_HASH,
        EnabledModule::SIGNATURE_HASH,
        DisabledModule::SIGNATURE_HASH,
        ExecutionFromModuleSuccess::SIGNATURE_HASH,
        ExecutionFromModuleFailure::SIGNATURE_HASH,
        AddedOwner::SIGNATURE_HASH,
        RemovedOwner::SIGNATURE_HASH,
        ChangedThreshold::SIGNATURE_HASH,
        ChangedFallbackHandler::SIGNATURE_HASH,
        ChangedGuard::SIGNATURE_HASH,
        ChangedModuleGuard::SIGNATURE_HASH,
        ChangedMasterCopy::SIGNATURE_HASH,
        SafeReceived::SIGNATURE_HASH,
    ]
}

/// Returns the `topic0` hashes for ProxyFactory creation events.
///
/// `ProxyCreationV111` = keccak256("ProxyCreation(address)")
/// `ProxyCreationV130` = keccak256("ProxyCreation(address,address)")
///
/// Note: v1.4.1 ProxyCreation shares its topic0 with v1.3.0 and is handled
/// via fallback decoding in `decode_log`, not a separate filter topic.
pub fn proxy_factory_topics() -> Vec<B256> {
    vec![
        ProxyCreationV111::SIGNATURE_HASH,
        ProxyCreationV130::SIGNATURE_HASH,
    ]
}

/// Returns all Safe event topics PLUS ProxyCreation topics.
///
/// This is used by the Safe events indexer when it also monitors factory
/// addresses for ProxyCreation events — matching Django's SafeEventsIndexer
/// which includes ProxyCreation in its `events_to_listen`.
pub fn safe_and_proxy_event_topics() -> Vec<B256> {
    let mut topics = safe_event_topics();
    for t in proxy_factory_topics() {
        if !topics.contains(&t) {
            topics.push(t);
        }
    }
    topics
}

/// Returns `true` if the given topic0 matches a ProxyCreation event.
pub fn is_proxy_creation_topic(topic0: &str) -> bool {
    let Some(bytes) = hex_to_b256(topic0) else {
        return false;
    };
    let b = B256::from(bytes);
    b == ProxyCreationV111::SIGNATURE_HASH || b == ProxyCreationV130::SIGNATURE_HASH
}

/// Extract the new proxy (Safe) address from a ProxyCreation log.
///
/// Handles:
///   v1.1.1: proxy in data[0..32]
///   v1.3.0: proxy in data[0..32], singleton in data[32..64]
///   v1.4.1: proxy in topics[1], singleton in data[0..32]
///
/// Returns `(proxy_address_20bytes, singleton_20bytes_or_none)`.
pub fn extract_proxy_from_creation(log: &EthLog) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let topic0_hex = log.topics.first()?;
    let topic0_bytes = hex_to_b256(topic0_hex)?;
    let topic0 = B256::from(topic0_bytes);

    let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);

    if topic0 == ProxyCreationV111::SIGNATURE_HASH {
        // v1.1.1: proxy is the only data word (32 bytes = 64 hex chars)
        if data_hex.len() >= 64 {
            let proxy = hex_to_bytes(&format!("0x{}", &data_hex[24..64]))?;
            Some((proxy, None))
        } else {
            None
        }
    } else if topic0 == ProxyCreationV130::SIGNATURE_HASH {
        if data_hex.len() >= 128 {
            // v1.3.0: proxy in data[0], singleton in data[1]
            let proxy = hex_to_bytes(&format!("0x{}", &data_hex[24..64]))?;
            let singleton = hex_to_bytes(&format!("0x{}", &data_hex[88..128]))?;
            Some((proxy, Some(singleton)))
        } else if data_hex.len() >= 64 && log.topics.len() >= 2 {
            // v1.4.1: proxy indexed in topics[1], singleton in data
            let t1 = log.topics[1].strip_prefix("0x").unwrap_or(&log.topics[1]);
            if t1.len() == 64 {
                let proxy = hex_to_bytes(&format!("0x{}", &t1[24..64]))?;
                let singleton = hex_to_bytes(&format!("0x{}", &data_hex[24..64]))?;
                Some((proxy, Some(singleton)))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    }
}

// ─── Decoded event wrapper ───────────────────────────────────────────────────

/// A decoded Ethereum log plus its human-readable event name and JSON args.
#[derive(Debug, Clone)]
pub struct DecodedEvent {
    /// The Solidity event name (e.g. "SafeSetup", "ExecutionSuccess").
    pub name: &'static str,
    /// The original raw log.
    pub log: EthLog,
    /// Decoded arguments serialised to JSON for easy downstream handling.
    pub args: serde_json::Value,
}

// ─── Decode helpers ─────────────────────────────────────────────────────────

/// Parse a "0x…" hex string into exactly 32 bytes.
pub fn hex_to_b256(s: &str) -> Option<[u8; 32]> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(out)
}

/// Parse a "0x…" hex string into a byte vector.
pub fn hex_to_bytes(s: &str) -> Option<Vec<u8>> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Attempt to decode a raw `EthLog` into a `DecodedEvent`.
///
/// Returns `None` when the topic0 does not match any known event.
/// The `args` field contains the raw topics + data for downstream processing;
/// full ABI decoding is left to the specific indexer / tx_processor.
///
/// For events where v1.3.0 and v1.4.1 differ only in indexed-ness, the v1.3.0
/// layout is tried first; if `decode_raw_log` fails (because the param is in
/// topics instead of data), the v1.4.1 variant is tried as a fallback.
pub fn decode_log(log: &EthLog) -> Option<DecodedEvent> {
    // Bring v1.4.1 variants into scope under V141 aliases.
    use v141::AddedOwner as AddedOwnerV141;
    use v141::ChangedFallbackHandler as ChangedFallbackHandlerV141;
    use v141::ChangedGuard as ChangedGuardV141;
    use v141::DisabledModule as DisabledModuleV141;
    use v141::EnabledModule as EnabledModuleV141;
    use v141::ExecutionFailure as ExecutionFailureV141;
    use v141::ExecutionSuccess as ExecutionSuccessV141;
    use v141::ProxyCreation as ProxyCreationV141;
    use v141::RemovedOwner as RemovedOwnerV141;

    let topic0_hex = log.topics.first()?;
    let topic0_bytes = hex_to_b256(topic0_hex)?;
    let topic0 = B256::from(topic0_bytes);

    // Build the alloy_sol_types FixedBytes topic list expected by decode_raw_log.
    let all_topics: Vec<B256> = log
        .topics
        .iter()
        .filter_map(|t| hex_to_b256(t).map(B256::from))
        .collect();

    let data_bytes = hex_to_bytes(&log.data).unwrap_or_default();

    // We attempt to decode to verify the log is valid, but store raw topics/data
    // as JSON args (the sol!-generated structs do not implement Debug/Serialize).
    macro_rules! try_decode {
        ($event:ident, $name:expr) => {{
            if topic0 == $event::SIGNATURE_HASH {
                if $event::decode_raw_log(&all_topics, &data_bytes, true).is_ok() {
                    let args = serde_json::json!({
                        "event": $name,
                        "topics": log.topics,
                        "data": log.data,
                    });
                    return Some(DecodedEvent {
                        name: $name,
                        log: log.clone(),
                        args,
                    });
                }
            }
        }};
    }

    try_decode!(SafeSetup, "SafeSetup");
    try_decode!(ApproveHash, "ApproveHash");
    try_decode!(SignMsg, "SignMsg");
    // ExecutionFailure/Success: try v1.3.0 (txHash in data) then v1.4.1 (txHash in topics[1])
    try_decode!(ExecutionFailure, "ExecutionFailure");
    try_decode!(ExecutionFailureV141, "ExecutionFailure");
    try_decode!(ExecutionSuccess, "ExecutionSuccess");
    try_decode!(ExecutionSuccessV141, "ExecutionSuccess");
    try_decode!(SafeMultiSigTransaction, "SafeMultiSigTransaction");
    try_decode!(SafeModuleTransaction, "SafeModuleTransaction");
    // EnabledModule/DisabledModule: v1.3.0 then v1.4.1
    try_decode!(EnabledModule, "EnabledModule");
    try_decode!(EnabledModuleV141, "EnabledModule");
    try_decode!(DisabledModule, "DisabledModule");
    try_decode!(DisabledModuleV141, "DisabledModule");
    try_decode!(ExecutionFromModuleSuccess, "ExecutionFromModuleSuccess");
    try_decode!(ExecutionFromModuleFailure, "ExecutionFromModuleFailure");
    // AddedOwner/RemovedOwner: v1.3.0 then v1.4.1
    try_decode!(AddedOwner, "AddedOwner");
    try_decode!(AddedOwnerV141, "AddedOwner");
    try_decode!(RemovedOwner, "RemovedOwner");
    try_decode!(RemovedOwnerV141, "RemovedOwner");
    try_decode!(ChangedThreshold, "ChangedThreshold");
    // ChangedFallbackHandler/ChangedGuard: v1.3.0 then v1.4.1
    try_decode!(ChangedFallbackHandler, "ChangedFallbackHandler");
    try_decode!(ChangedFallbackHandlerV141, "ChangedFallbackHandler");
    try_decode!(ChangedGuard, "ChangedGuard");
    try_decode!(ChangedGuardV141, "ChangedGuard");
    try_decode!(ChangedModuleGuard, "ChangedModuleGuard");
    try_decode!(ChangedMasterCopy, "ChangedMasterCopy");
    try_decode!(SafeReceived, "SafeReceived");
    try_decode!(ProxyCreationV111, "ProxyCreationV111");
    // ProxyCreationV130 and v141::ProxyCreation share the same topic0:
    // try v1.3.0 (both proxy+singleton in data) then v1.4.1 (proxy indexed in topics[1])
    try_decode!(ProxyCreationV130, "ProxyCreationV130");
    try_decode!(ProxyCreationV141, "ProxyCreationV141");
    try_decode!(Transfer, "Transfer");

    None
}

/// Map a `topic0` hex string to the canonical function / event name used in
/// `history_internaltxdecoded.function_name`.
///
/// Returns `None` for events that do not create an `InternalTxDecoded` row:
/// `ExecutionSuccess`, `ExecutionFailure`, `ExecutionFromModuleSuccess`,
/// `ExecutionFromModuleFailure`, `SignMsg`, `SafeReceived`, ProxyCreation.
pub fn topic0_to_function_name(topic0: &str) -> Option<&'static str> {
    let bytes = hex_to_b256(topic0)?;
    let b = B256::from(bytes);

    if b == SafeSetup::SIGNATURE_HASH {
        Some("setup")
    } else if b == SafeMultiSigTransaction::SIGNATURE_HASH {
        Some("execTransaction")
    } else if b == SafeModuleTransaction::SIGNATURE_HASH {
        Some("execTransactionFromModule")
    } else if b == AddedOwner::SIGNATURE_HASH {
        Some("addOwnerWithThreshold")
    } else if b == RemovedOwner::SIGNATURE_HASH {
        Some("removeOwner")
    } else if b == ChangedThreshold::SIGNATURE_HASH {
        Some("changeThreshold")
    } else if b == ChangedFallbackHandler::SIGNATURE_HASH {
        Some("setFallbackHandler")
    } else if b == ChangedGuard::SIGNATURE_HASH {
        Some("setGuard")
    } else if b == ChangedModuleGuard::SIGNATURE_HASH {
        Some("setModuleGuard")
    } else if b == EnabledModule::SIGNATURE_HASH {
        Some("enableModule")
    } else if b == DisabledModule::SIGNATURE_HASH {
        Some("disableModule")
    } else if b == ApproveHash::SIGNATURE_HASH {
        Some("approveHash")
    } else if b == ChangedMasterCopy::SIGNATURE_HASH {
        Some("changeMasterCopy")
    } else {
        // ExecutionSuccess, ExecutionFailure, ExecutionFromModuleSuccess,
        // ExecutionFromModuleFailure, SignMsg, SafeReceived, ProxyCreation:
        // these do not produce an InternalTxDecoded row.
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_sol_types::SolEvent;

    #[test]
    fn safe_event_topics_non_empty() {
        let topics = safe_event_topics();
        assert!(!topics.is_empty());
        // No duplicates (v1.4.1 variants share topic0 with v1.3.0 and are not added separately)
        let mut deduped = topics.clone();
        deduped.sort();
        deduped.dedup();
        assert_eq!(topics.len(), deduped.len(), "Duplicate topic found");
    }

    #[test]
    fn proxy_factory_topics_non_empty() {
        let topics = proxy_factory_topics();
        assert_eq!(topics.len(), 2);
        assert_ne!(topics[0], topics[1]);
    }

    #[test]
    fn proxy_creation_topics_match_real_solidity_signatures() {
        // Verify the topic0 hashes match the canonical Solidity event signatures,
        // not the previous incorrect Rust-identifier-based hashes.
        use alloy_primitives::keccak256;

        let expected_v111 = keccak256("ProxyCreation(address)");
        let expected_v130 = keccak256("ProxyCreation(address,address)");

        assert_eq!(
            ProxyCreationV111::SIGNATURE_HASH,
            B256::from(expected_v111.0),
            "ProxyCreationV111 topic0 must match keccak256(\"ProxyCreation(address)\")"
        );
        assert_eq!(
            ProxyCreationV130::SIGNATURE_HASH,
            B256::from(expected_v130.0),
            "ProxyCreationV130 topic0 must match keccak256(\"ProxyCreation(address,address)\")"
        );
        // v1.4.1 shares topic0 with v1.3.0
        assert_eq!(ProxyCreationV130::SIGNATURE_HASH, v141::ProxyCreation::SIGNATURE_HASH);
    }

    #[test]
    fn execution_success_topic0_matches() {
        let topics = safe_event_topics();
        assert!(topics.contains(&ExecutionSuccess::SIGNATURE_HASH));
    }

    #[test]
    fn v141_variants_share_topic0_with_v130() {
        // The sub-module approach keeps the same Solidity event name, so SIGNATURE_HASH
        // must be identical between v1.3.0 and v1.4.1 variants.
        assert_eq!(ExecutionSuccess::SIGNATURE_HASH, v141::ExecutionSuccess::SIGNATURE_HASH);
        assert_eq!(ExecutionFailure::SIGNATURE_HASH, v141::ExecutionFailure::SIGNATURE_HASH);
        assert_eq!(AddedOwner::SIGNATURE_HASH, v141::AddedOwner::SIGNATURE_HASH);
        assert_eq!(RemovedOwner::SIGNATURE_HASH, v141::RemovedOwner::SIGNATURE_HASH);
        assert_eq!(EnabledModule::SIGNATURE_HASH, v141::EnabledModule::SIGNATURE_HASH);
        assert_eq!(DisabledModule::SIGNATURE_HASH, v141::DisabledModule::SIGNATURE_HASH);
        assert_eq!(ChangedFallbackHandler::SIGNATURE_HASH, v141::ChangedFallbackHandler::SIGNATURE_HASH);
        assert_eq!(ChangedGuard::SIGNATURE_HASH, v141::ChangedGuard::SIGNATURE_HASH);
    }

    #[test]
    fn execution_success_failure_do_not_map_to_function_name() {
        // ExecutionSuccess/Failure must NOT produce an InternalTxDecoded row.
        // Only SafeMultiSigTransaction maps to "execTransaction".
        let to_t0 = |hash: B256| {
            format!("0x{}", hash.iter().map(|b| format!("{b:02x}")).collect::<String>())
        };
        assert_eq!(topic0_to_function_name(&to_t0(ExecutionSuccess::SIGNATURE_HASH)), None);
        assert_eq!(topic0_to_function_name(&to_t0(ExecutionFailure::SIGNATURE_HASH)), None);
    }

    #[test]
    fn safe_module_transaction_maps_to_exec_from_module() {
        let hash = SafeModuleTransaction::SIGNATURE_HASH;
        let t0 = format!("0x{}", hash.iter().map(|b| format!("{b:02x}")).collect::<String>());
        assert_eq!(topic0_to_function_name(&t0), Some("execTransactionFromModule"));
    }

    #[test]
    fn changed_master_copy_maps_to_function_name() {
        let hash = ChangedMasterCopy::SIGNATURE_HASH;
        let t0 = format!("0x{}", hash.iter().map(|b| format!("{b:02x}")).collect::<String>());
        assert_eq!(topic0_to_function_name(&t0), Some("changeMasterCopy"));
    }

    #[test]
    fn topic0_to_function_name_known() {
        let hash_bytes = SafeSetup::SIGNATURE_HASH;
        let t0 = format!(
            "0x{}",
            hash_bytes
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(topic0_to_function_name(&t0), Some("setup"));
    }

    #[test]
    fn topic0_to_function_name_unknown() {
        let unknown = "0x0000000000000000000000000000000000000000000000000000000000000000";
        assert_eq!(topic0_to_function_name(unknown), None);
    }

    #[test]
    fn hex_to_b256_invalid_length() {
        assert!(hex_to_b256("0xabcd").is_none());
    }

    #[test]
    fn safe_and_proxy_event_topics_includes_all() {
        let combined = safe_and_proxy_event_topics();
        let safe_only = safe_event_topics();
        let proxy_only = proxy_factory_topics();

        // Must include all Safe topics
        for t in &safe_only {
            assert!(combined.contains(t), "missing Safe topic");
        }
        // Must include all ProxyCreation topics
        for t in &proxy_only {
            assert!(combined.contains(t), "missing ProxyCreation topic");
        }
        // 19 Safe + 2 ProxyCreation = 21 unique topics
        assert_eq!(combined.len(), 21);
    }

    #[test]
    fn is_proxy_creation_topic_works() {
        let v111 = format!(
            "0x{}",
            ProxyCreationV111::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let v130 = format!(
            "0x{}",
            ProxyCreationV130::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert!(is_proxy_creation_topic(&v111));
        assert!(is_proxy_creation_topic(&v130));
        assert!(!is_proxy_creation_topic(
            "0x0000000000000000000000000000000000000000000000000000000000000000"
        ));
    }

    #[test]
    fn extract_proxy_from_creation_v111() {
        use crate::provider::EthLog;
        let topic0 = format!(
            "0x{}",
            ProxyCreationV111::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let proxy = "aabbccddaabbccddaabbccddaabbccddaabbccdd";
        let data = format!("0x000000000000000000000000{proxy}");
        let log = EthLog {
            address: "0xfactory".to_string(),
            topics: vec![topic0],
            data,
            block_number: "0x1".to_string(),
            transaction_hash: format!("0x{}", "0".repeat(64)),
            block_hash: format!("0x{}", "0".repeat(64)),
            log_index: "0x0".to_string(),
            transaction_index: "0x0".to_string(),
        };
        let (proxy_bytes, singleton) = extract_proxy_from_creation(&log).unwrap();
        assert_eq!(proxy_bytes.len(), 20);
        assert_eq!(hex::encode(&proxy_bytes), proxy);
        assert!(singleton.is_none());
    }

    #[test]
    fn extract_proxy_from_creation_v130() {
        use crate::provider::EthLog;
        let topic0 = format!(
            "0x{}",
            ProxyCreationV130::SIGNATURE_HASH
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let proxy = "1111111111111111111111111111111111111111";
        let singleton = "2222222222222222222222222222222222222222";
        let data = format!(
            "0x000000000000000000000000{proxy}000000000000000000000000{singleton}"
        );
        let log = EthLog {
            address: "0xfactory".to_string(),
            topics: vec![topic0],
            data,
            block_number: "0x1".to_string(),
            transaction_hash: format!("0x{}", "0".repeat(64)),
            block_hash: format!("0x{}", "0".repeat(64)),
            log_index: "0x0".to_string(),
            transaction_index: "0x0".to_string(),
        };
        let (proxy_bytes, singleton_bytes) = extract_proxy_from_creation(&log).unwrap();
        assert_eq!(hex::encode(&proxy_bytes), proxy);
        assert_eq!(hex::encode(singleton_bytes.unwrap()), singleton);
    }
}
