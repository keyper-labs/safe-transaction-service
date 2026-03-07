//! Pure logic unit tests for the `indexer` crate.
//!
//! No network calls, no database — these run entirely in-process.

use indexer::{
    block_range::BlockRangeConfig,
    indexers::events::{
        ExecutionSuccess, ProxyCreationV130, SafeSetup, Transfer,
        hex_to_bytes,
    },
};
use alloy_primitives::{address, b256, U256};
use alloy_sol_types::SolEvent;

// ── BlockRangeConfig tests ───────────────────────────────────────────────────

#[test]
fn adaptive_limit_increases_on_fast_scan() {
    let mut cfg = BlockRangeConfig {
        block_process_limit: 100,
        ..Default::default()
    };
    // elapsed < 5 000 ms → limit doubles
    cfg.adjust_limit(1_000);
    assert_eq!(cfg.block_process_limit, 200);
}

#[test]
fn adaptive_limit_decreases_on_slow_scan() {
    let mut cfg = BlockRangeConfig {
        block_process_limit: 100,
        ..Default::default()
    };
    // elapsed > 120 000 ms → limit halves
    cfg.adjust_limit(130_000);
    assert_eq!(cfg.block_process_limit, 50);
}

// ── alloy_sol_types decode tests ─────────────────────────────────────────────

/// Verify that `ProxyCreationV130` can round-trip encode and decode.
#[test]
fn decode_proxy_creation_event() {
    let proxy = address!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let singleton = address!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");

    // Encode the event log: ProxyCreationV130 has no indexed params,
    // so both address values are in `data`, ABI-encoded (32 bytes each).
    let mut data = [0u8; 64];
    data[12..32].copy_from_slice(proxy.as_slice());
    data[44..64].copy_from_slice(singleton.as_slice());

    let topics: &[alloy_primitives::B256] = &[ProxyCreationV130::SIGNATURE_HASH];
    let decoded = ProxyCreationV130::decode_raw_log(topics, &data, true)
        .expect("ProxyCreationV130 decode failed");

    assert_eq!(decoded.proxy, proxy);
    assert_eq!(decoded.singleton, singleton);
}

/// Verify `SafeSetup` can be decoded from a hand-crafted log.
#[test]
fn decode_safe_setup_event() {
    let initiator = address!("1111111111111111111111111111111111111111");
    let owner1 = address!("2222222222222222222222222222222222222222");
    let owner2 = address!("3333333333333333333333333333333333333333");
    let initializer = address!("4444444444444444444444444444444444444444");
    let fallback_handler = address!("5555555555555555555555555555555555555555");
    let threshold: u64 = 2;

    // SafeSetup: `initiator` is indexed → goes in topics[1].
    // Non-indexed: owners[], threshold, initializer, fallbackHandler → in `data`.
    //
    // ABI encoding of (address[], uint256, address, address):
    //   offset to owners array  = 0x80  (4 * 32)
    //   threshold               = 2
    //   initializer (padded)
    //   fallbackHandler (padded)
    //   owners length           = 2
    //   owner1 (padded)
    //   owner2 (padded)
    let mut data = vec![0u8; 9 * 32];

    // word 0: offset to owners array = 0x80
    data[31] = 0x80;
    // word 1: threshold = 2
    data[32 + 31] = threshold as u8;
    // word 2: initializer (padded to 32)
    data[64 + 12..64 + 32].copy_from_slice(initializer.as_slice());
    // word 3: fallbackHandler (padded to 32)
    data[96 + 12..96 + 32].copy_from_slice(fallback_handler.as_slice());
    // word 4 (at offset 0x80 = 128): length of owners array = 2
    data[128 + 31] = 2;
    // word 5: owner1
    data[160 + 12..160 + 32].copy_from_slice(owner1.as_slice());
    // word 6: owner2
    data[192 + 12..192 + 32].copy_from_slice(owner2.as_slice());

    // Pad out to 9 words (288 bytes) — last 2 words unused
    // (already zero-initialised)

    // Build topics: [SIGNATURE_HASH, initiator (padded)]
    let mut initiator_topic = [0u8; 32];
    initiator_topic[12..32].copy_from_slice(initiator.as_slice());
    let topics: &[alloy_primitives::B256] = &[
        SafeSetup::SIGNATURE_HASH,
        alloy_primitives::B256::from(initiator_topic),
    ];

    let decoded = SafeSetup::decode_raw_log(topics, &data[..224], true)
        .expect("SafeSetup decode failed");

    assert_eq!(decoded.initiator, initiator);
    assert_eq!(decoded.threshold, U256::from(2u64));
    assert_eq!(decoded.owners.len(), 2);
    assert_eq!(decoded.owners[0], owner1);
    assert_eq!(decoded.owners[1], owner2);
    assert_eq!(decoded.fallbackHandler, fallback_handler);
}

/// Verify `ExecutionSuccess` with a known txHash.
#[test]
fn decode_execution_success_event() {
    let tx_hash = b256!("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789");
    let payment: u64 = 42_000;

    // ExecutionSuccess(bytes32 txHash, uint256 payment) — no indexed params.
    let mut data = [0u8; 64];
    data[..32].copy_from_slice(tx_hash.as_slice());
    // payment in word 1 (big-endian)
    let payment_bytes = payment.to_be_bytes();
    data[32 + 24..64].copy_from_slice(&payment_bytes);

    let topics: &[alloy_primitives::B256] = &[ExecutionSuccess::SIGNATURE_HASH];
    let decoded = ExecutionSuccess::decode_raw_log(topics, &data, true)
        .expect("ExecutionSuccess decode failed");

    assert_eq!(decoded.txHash, tx_hash);
    assert_eq!(decoded.payment, U256::from(payment));
}

/// Verify `Transfer` (ERC-20) with known from/to/value.
#[test]
fn decode_erc20_transfer_log() {
    let from = address!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let to = address!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    let value: u64 = 1_000_000;

    // Transfer(address indexed from, address indexed to, uint256 value)
    // from and to are indexed → in topics[1] and topics[2].
    // value is non-indexed → in data.
    let mut from_topic = [0u8; 32];
    from_topic[12..32].copy_from_slice(from.as_slice());
    let mut to_topic = [0u8; 32];
    to_topic[12..32].copy_from_slice(to.as_slice());

    let mut data = [0u8; 32];
    let value_bytes = value.to_be_bytes();
    data[24..32].copy_from_slice(&value_bytes);

    let topics: &[alloy_primitives::B256] = &[
        Transfer::SIGNATURE_HASH,
        alloy_primitives::B256::from(from_topic),
        alloy_primitives::B256::from(to_topic),
    ];

    let decoded = Transfer::decode_raw_log(topics, &data, true)
        .expect("Transfer decode failed");

    assert_eq!(decoded.from, from);
    assert_eq!(decoded.to, to);
    assert_eq!(decoded.value, U256::from(value));
}

// ── hex helpers ───────────────────────────────────────────────────────────────

#[test]
fn hex_to_bytes_roundtrip() {
    let original = b"\xde\xad\xbe\xef";
    let hex = format!("0x{}", original.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let decoded = hex_to_bytes(&hex).expect("decode failed");
    assert_eq!(decoded, original);
}
