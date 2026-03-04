use alloy_primitives::B256;
use alloy_sol_types::{sol, SolEvent};

use crate::provider::EthLog;

// ─── Solidity event ABIs ────────────────────────────────────────────────────

sol! {
    // ── ProxyFactory events ──────────────────────────────────────────────
    /// Gnosis Safe v1.1.1 — proxy address only
    event ProxyCreationV111(address proxy);
    /// Gnosis Safe v1.3.0+ — proxy + singleton
    event ProxyCreationV130(address proxy, address singleton);

    // ── Safe lifecycle events ────────────────────────────────────────────
    event SafeSetup(
        address indexed initiator,
        address[] owners,
        uint256 threshold,
        address initializer,
        address fallbackHandler
    );
    event ApproveHash(bytes32 indexed approvedHash, address indexed owner);
    event SignMsg(bytes32 indexed msgHash);
    event ExecutionFailure(bytes32 txHash, uint256 payment);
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

    // ── Module events ────────────────────────────────────────────────────
    event EnabledModule(address module);
    event DisabledModule(address module);

    // ── Owner / threshold events ─────────────────────────────────────────
    event AddedOwner(address owner);
    event RemovedOwner(address owner);
    event ChangedThreshold(uint256 threshold);

    // ── Misc Safe events ─────────────────────────────────────────────────
    event ChangedFallbackHandler(address handler);
    event ChangedGuard(address guard);
    event SafeReceived(address indexed sender, uint256 value);

    // ── ERC-20 Transfer ──────────────────────────────────────────────────
    event Transfer(address indexed from, address indexed to, uint256 value);
}

// ─── Topic-0 helpers ────────────────────────────────────────────────────────

/// Returns the `topic0` (keccak256 of the event signature) for every Safe
/// event we want to index.  These are used to build `eth_getLogs` filters.
pub fn safe_event_topics() -> Vec<B256> {
    vec![
        SafeSetup::SIGNATURE_HASH,
        ApproveHash::SIGNATURE_HASH,
        SignMsg::SIGNATURE_HASH,
        ExecutionFailure::SIGNATURE_HASH,
        ExecutionSuccess::SIGNATURE_HASH,
        SafeMultiSigTransaction::SIGNATURE_HASH,
        EnabledModule::SIGNATURE_HASH,
        DisabledModule::SIGNATURE_HASH,
        AddedOwner::SIGNATURE_HASH,
        RemovedOwner::SIGNATURE_HASH,
        ChangedThreshold::SIGNATURE_HASH,
        ChangedFallbackHandler::SIGNATURE_HASH,
        ChangedGuard::SIGNATURE_HASH,
        SafeReceived::SIGNATURE_HASH,
    ]
}

/// Returns the `topic0` hashes for ProxyFactory creation events.
pub fn proxy_factory_topics() -> Vec<B256> {
    vec![
        ProxyCreationV111::SIGNATURE_HASH,
        ProxyCreationV130::SIGNATURE_HASH,
    ]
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
fn hex_to_b256(s: &str) -> Option<[u8; 32]> {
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
pub fn decode_log(log: &EthLog) -> Option<DecodedEvent> {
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
                // Validate that the log decodes successfully.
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
    try_decode!(ExecutionFailure, "ExecutionFailure");
    try_decode!(ExecutionSuccess, "ExecutionSuccess");
    try_decode!(SafeMultiSigTransaction, "SafeMultiSigTransaction");
    try_decode!(EnabledModule, "EnabledModule");
    try_decode!(DisabledModule, "DisabledModule");
    try_decode!(AddedOwner, "AddedOwner");
    try_decode!(RemovedOwner, "RemovedOwner");
    try_decode!(ChangedThreshold, "ChangedThreshold");
    try_decode!(ChangedFallbackHandler, "ChangedFallbackHandler");
    try_decode!(ChangedGuard, "ChangedGuard");
    try_decode!(SafeReceived, "SafeReceived");
    try_decode!(ProxyCreationV111, "ProxyCreationV111");
    try_decode!(ProxyCreationV130, "ProxyCreationV130");
    try_decode!(Transfer, "Transfer");

    None
}

/// Map a `topic0` hex string to the canonical function / event name used in
/// `history_internaltxdecoded.function_name`.
pub fn topic0_to_function_name(topic0: &str) -> Option<&'static str> {
    let bytes = hex_to_b256(topic0)?;
    let b = B256::from(bytes);

    if b == SafeSetup::SIGNATURE_HASH {
        Some("setup")
    } else if b == ExecutionSuccess::SIGNATURE_HASH || b == ExecutionFailure::SIGNATURE_HASH {
        Some("execTransaction")
    } else if b == SafeMultiSigTransaction::SIGNATURE_HASH {
        Some("execTransaction")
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
    } else if b == EnabledModule::SIGNATURE_HASH {
        Some("enableModule")
    } else if b == DisabledModule::SIGNATURE_HASH {
        Some("disableModule")
    } else if b == ApproveHash::SIGNATURE_HASH {
        Some("approveHash")
    } else {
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
        // No duplicates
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
    fn execution_success_topic0_matches() {
        let topics = safe_event_topics();
        assert!(topics.contains(&ExecutionSuccess::SIGNATURE_HASH));
    }

    #[test]
    fn topic0_to_function_name_known() {
        // Build a "0x<64 hex chars>" string from the signature hash.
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
}
