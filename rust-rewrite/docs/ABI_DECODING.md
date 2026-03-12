# ABI Decoding & EIP-712 Architecture

## Overview

The Rust rewrite has three encoding/decoding layers:

1. **Transaction calldata decoder** (`TxDecoder`) — decodes function calldata for `dataDecoded` API fields and the `/data-decoder/` endpoint
2. **Event log decoders** — decode Safe contract event log data during indexing to extract structured fields
3. **EIP-712 typed data** — computes signing hashes for signature verification in write endpoints (delegates, tx deletion, Safe operations)

All three transform raw bytes into structured data, but operate at different stages and use different alloy sub-crates.

## Crate Dependencies

```
alloy-sol-types   — compile-time Solidity type definitions (sol! macro)
                    Events: SIGNATURE_HASH, decode_raw_log()
                    Structs: SolStruct trait, eip712_signing_hash(), eip712_hash_struct()
alloy-primitives  — B256, Address, U256, keccak256, Bytes
alloy-dyn-abi     — runtime dynamic ABI decoding (JsonAbiExt, DynSolValue)
alloy-json-abi    — JSON ABI parsing (Function, JsonAbi structs)
k256              — ECDSA signature recovery (VerifyingKey::recover_from_prehash)
```

**Important**: We use individual alloy sub-crates (0.8.x from `alloy-core`), NOT the `alloy` umbrella crate. The umbrella pulls in `alloy-consensus` which causes serde `__private` conflicts at compile time. All 0.8.x crates have MSRV 1.85, compatible with our rustc 1.87.

### Crate selection rationale

| Need | Crate | Why not alternatives |
|------|-------|---------------------|
| EIP-712 struct hashing | `alloy-sol-types` (`sol!` + `SolStruct`) | Compile-time type safety; `alloy-dyn-abi::TypedData` works but is runtime-only and slower |
| Calldata decoding | `alloy-dyn-abi` + `alloy-json-abi` | Must handle arbitrary ABIs loaded from DB at runtime; `sol!` requires compile-time definitions |
| Event log decoding | `alloy-sol-types` (`sol!` + `decode_raw_log`) | All Safe events are known at compile time |
| Signature recovery | `k256` directly | `alloy-signer` is signing-focused, does NOT expose `ecrecover`; `alloy-signer-local` requires rustc 1.91+ |
| Hashing | `alloy-primitives::keccak256` | Standard, zero-copy |

---

## Layer 1: TxDecoder (Calldata Decoding)

**File**: `crates/common/src/tx_decoder.rs`
**Used by**: API endpoints (`/data-decoder/`, `dataDecoded` fields in responses)
**Crates**: `alloy-dyn-abi`, `alloy-json-abi`

### How it works

1. At startup, loads hardcoded JSON ABIs: Safe v1.3+, MultiSend, ERC20, ERC721
2. At runtime, loads additional ABIs from `history_contractabi` DB table
3. For each ABI function, computes the 4-byte selector: `keccak256(signature)[0..4]`
4. Stores a `HashMap<[u8;4], FnEntry>` mapping selectors → function definitions
5. To decode: match first 4 bytes of calldata → use `alloy-dyn-abi` `JsonAbiExt::abi_decode_input()` → map `DynSolValue` params to JSON

### Key features

- **Nested decoding**: MultiSend `multiSend(bytes)` → unpacks packed transactions → decodes each inner calldata
- **execTransaction inner decode**: `execTransaction(to, value, data, ...)` → decodes the `data` parameter
- **Per-address ABI overrides**: When a contract has a specific ABI in DB, it takes precedence
- **Selector collision handling**: ERC20 and ERC721 both define `approve(address,uint256)` with the same selector `0x095ea7b3`. Load order determines winner — ERC721 is loaded before ERC20 so ERC20's param names (`spender`, `value`) win (matches Django)

### Why `alloy-dyn-abi` (not `sol!`)

The TxDecoder must handle arbitrary contract ABIs loaded from the database at runtime. The `sol!` macro requires type definitions at compile time, making it unsuitable here. `alloy-dyn-abi` provides `JsonAbiExt::abi_decode_input()` which parses JSON ABI at runtime and decodes calldata dynamically.

### Alloy flow

```
calldata bytes → selector match → Function::abi_decode_input(&calldata[4..])
  → Vec<DynSolValue> → map to ParameterDecoded { name, type, value, valueDecoded }
```

---

## Layer 2: Event Log Decoders (Indexing)

**File**: `crates/indexer/src/indexers/safe_events.rs` + `crates/indexer/src/indexers/events.rs`
**Used by**: SafeEventsIndexer during blockchain scanning
**Crates**: `alloy-sol-types`

### Event type definitions (events.rs)

Uses `alloy-sol-types` `sol!` macro to define all Safe contract events at compile time:

```rust
sol! {
    event SafeMultiSigTransaction(address to, uint256 value, bytes data, ...);
    event SafeModuleTransaction(address module, address to, uint256 value, bytes data, uint8 operation);
    event AddedOwner(address owner);
    event ExecutionSuccess(bytes32 txHash, uint256 payment);
    // ... 15+ events total
}
```

This generates:
- `SIGNATURE_HASH` (topic0) constants for each event
- `decode_raw_log()` method for type-safe decoding

### Decoding approaches (safe_events.rs)

The event decoders use **three different approaches** depending on the event type:

#### Approach A: alloy `decode_raw_log()` (type-safe, preferred)

Used for events with complex layouts: `SafeSetup`, `SafeMultiSigTransaction`

```rust
fn decode_safe_setup_args(log: &EthLog) -> Option<serde_json::Value> {
    let topics = log.topics.iter().filter_map(|t| hex_to_b256(t)).collect();
    let data = hex_to_bytes(&log.data)?;
    let decoded = SafeSetup::decode_raw_log(&topics, &data, true).ok()?;
    // Access typed fields: decoded.owners, decoded.threshold, etc.
}
```

**Pros**: Type-safe, handles dynamic types (bytes, arrays) automatically, validates data
**Cons**: Requires compile-time type definition via `sol!` macro

#### Approach B: Manual hex slicing (fragile, current state for some events)

Used for: `SafeModuleTransaction`, simple single-param events (`AddedOwner`, `ChangedThreshold`, etc.)

```rust
fn decode_safe_module_tx_args(log: &EthLog) -> Option<serde_json::Value> {
    let data_hex = log.data.strip_prefix("0x").unwrap_or(&log.data);
    if data_hex.len() < 320 { return fallback; }
    let module = &data_hex[24..64];    // word 0
    let to = &data_hex[88..128];       // word 1
    let value = &data_hex[128..192];   // word 2
    // ... manual offset arithmetic for dynamic `bytes data` field
}
```

**Pros**: Simple for fixed-layout events
**Cons**: Fragile, error-prone with dynamic types (`bytes`, `string`, arrays), no validation, hard to maintain

#### Approach C: Topic extraction (for indexed params only)

Used for: `AddedOwner`, `RemovedOwner`, `EnabledModule`, etc.

```rust
// Indexed param in topics[1], last 20 bytes are the address
let addr = &topic_hex[24..64];
```

### Current decoder assignment by event

| Event | Approach | Notes |
|-------|----------|-------|
| `SafeSetup` | A (alloy) | Complex: dynamic `address[]` owners |
| `SafeMultiSigTransaction` | A (alloy) | Complex: multiple dynamic types |
| `SafeModuleTransaction` | B (manual hex) | **Should migrate to A** |
| `AddedOwner` | C (topic) | Single indexed param |
| `RemovedOwner` | C (topic) | Single indexed param |
| `ChangedThreshold` | B (manual hex) | Single non-indexed uint256 |
| `EnabledModule` | B (manual hex) | Single non-indexed address |
| `DisabledModule` | B (manual hex) | Single non-indexed address |
| `ChangedFallbackHandler` | B (manual hex) | Single non-indexed address |
| `ChangedGuard` | B (manual hex) | Single non-indexed address |
| `ChangedMasterCopy` | B (manual hex) | Single non-indexed address |
| `SafeReceived` | C (topic) + B (data) | Indexed sender + non-indexed value |
| `ExecutionSuccess` | skipped | No InternalTxDecoded row |
| `ExecutionFailure` | skipped | No InternalTxDecoded row |
| `ExecutionFromModuleSuccess` | skipped | No InternalTxDecoded row |
| `ExecutionFromModuleFailure` | skipped | No InternalTxDecoded row |

---

## Layer 3: EIP-712 Typed Data (Signature Verification)

**File**: `crates/api/src/auth.rs`
**Used by**: v1 and v2 write endpoints (delegates, tx deletion, Safe operations)
**Crates**: `alloy-primitives` (keccak256), `k256` (signature recovery)

### Current state: manual byte packing

EIP-712 hashes are currently computed by hand-encoding each 32-byte ABI word:

```rust
// ~80 lines per EIP-712 type
let domain_type_hash = keccak256(b"EIP712Domain(string name,string version,uint256 chainId)");
let delegate_type_hash = keccak256(b"Delegate(address delegateAddress,uint256 totp)");
let name_hash = keccak256(b"Safe Transaction Service");
let version_hash = keccak256(b"1.0");

// Manual ABI encoding: pad each value to 32 bytes
let mut buf = Vec::with_capacity(4 * 32);
buf.extend_from_slice(domain_type_hash.as_slice());
buf.extend_from_slice(name_hash.as_slice());
buf.extend_from_slice(version_hash.as_slice());
let mut chain_word = [0u8; 32];
chain_word[24..].copy_from_slice(&cid.to_be_bytes());
buf.extend_from_slice(&chain_word);
let domain_separator = keccak256(&buf);
// ... struct hash similarly ...
// keccak256("\x19\x01" ++ domain_separator ++ struct_hash)
```

### EIP-712 types in use

| Type | Endpoint | Domain fields |
|------|----------|---------------|
| `Delegate(address delegateAddress, uint256 totp)` | v2 delegate create/delete | name, version, [chainId] (optional) |
| `DeleteRequest(bytes32 safeTxHash, uint256 totp)` | v2 multisig tx delete | name, version, chainId, verifyingContract |
| `SafeOperation(...)` | ERC-4337 safe operations | name, version, chainId, verifyingContract |

### Target state: `sol!` macro with `SolStruct`

The `alloy-sol-types` `sol!` macro can generate `SolStruct` implementations that handle all EIP-712 encoding automatically:

```rust
use alloy_sol_types::{sol, SolStruct, eip712_domain};

sol! {
    struct Delegate {
        address delegateAddress;
        uint256 totp;
    }

    struct DeleteRequest {
        bytes32 safeTxHash;
        uint256 totp;
    }
}

// ~15 lines instead of ~80
pub fn delegate_eip712_hash(
    delegate_address: &[u8; 20],
    chain_id: Option<u64>,
    previous_totp: bool,
) -> [u8; 32] {
    let delegate = Delegate {
        delegateAddress: Address::from_slice(delegate_address),
        totp: U256::from(calculate_totp(previous_totp)),
    };

    let domain = match chain_id {
        Some(cid) => eip712_domain! {
            name: "Safe Transaction Service",
            version: "1.0",
            chain_id: cid,
        },
        None => eip712_domain! {
            name: "Safe Transaction Service",
            version: "1.0",
        },
    };

    *delegate.eip712_signing_hash(&domain)
}
```

**What `SolStruct` generates automatically:**
- `eip712_encode_type()` → `"Delegate(address delegateAddress,uint256 totp)"`
- `eip712_hash_struct()` → `keccak256(typeHash ++ abi.encode(fields))`
- `eip712_signing_hash(&domain)` → `keccak256("\x19\x01" ++ domainSeparator ++ structHash)`

### Signature recovery: k256 (not alloy-signer)

Signature verification requires **recovery** (signature → address), not signing. `alloy-signer` / `alloy-signer-local` are signing-focused and do NOT expose `ecrecover`. Additionally, `alloy-signer-local` requires rustc 1.91+ (we're on 1.87).

We use `k256` directly, which is what `alloy-signer-local` wraps internally:

```rust
use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};

pub fn recover_signer(message_hash: &[u8; 32], signature: &[u8]) -> Result<[u8; 20], ApiError> {
    let sig = Signature::from_bytes(&signature[..64].into())?;
    let rid = RecoveryId::try_from(normalize_v(signature[64]))?;
    let vk = VerifyingKey::recover_from_prehash(message_hash, &sig, rid)?;

    // Derive Ethereum address: keccak256(uncompressed_pubkey[1:])[12:]
    let uncompressed = vk.to_encoded_point(false);
    let hash = keccak256(&uncompressed.as_bytes()[1..]);
    let mut addr = [0u8; 20];
    addr.copy_from_slice(&hash[12..]);
    Ok(addr)
}
```

This is the optimal approach — minimal dependencies, maximum control, same crypto primitives.

### SafeTx hashing (safe-protocol)

**File**: `crates/safe-protocol/src/safe_tx.rs`

SafeTx EIP-712 hashing uses a hybrid approach: `alloy-primitives` types with `SolValue::abi_encode()` but hand-rolled domain separator. This is because Safe versions < 1.0.0 use a different type string (`dataGas` vs `baseGas`), which the `sol!` macro can't express in a single definition.

**Options:**
1. Two `sol!` definitions (one per variant) — cleaner but duplicates fields
2. Keep current hybrid approach — works, well-tested with 69+ test vectors

The current approach is acceptable since `safe_tx_hash` is verified against known Python test vectors.

---

## Migration Plan

### Phase 1: EIP-712 `sol!` migration (API auth) — HIGH VALUE

Replace the 3 manual EIP-712 functions in `auth.rs` with `sol!` structs.

| Function | Lines before | Lines after | Risk |
|----------|-------------|-------------|------|
| `delegate_eip712_hash()` | ~80 | ~15 | Low — pure computation, tests validate |
| `delete_request_eip712_hash()` | ~75 | ~15 | Low — same pattern |
| SafeOperation hashing | ~60 | ~15 | Low — same pattern |

**Benefits:** Type safety, no manual byte packing errors, self-documenting code.

**No new crate dependencies** — `alloy-sol-types` is already in use.

### Phase 2: Event decoder migration — MEDIUM VALUE

Migrate 8 Approach B decoders to use `decode_raw_log()` (Approach A).

**Already done:** `SafeSetup`, `SafeMultiSigTransaction`
**To migrate:** `SafeModuleTransaction` (complex, highest value), `ChangedThreshold`, `EnabledModule`, `DisabledModule`, `ChangedFallbackHandler`, `ChangedGuard`, `ChangedMasterCopy`, `SafeReceived`

The `sol!` definitions already exist in `events.rs` — only the decoder functions in `safe_events.rs` need updating.

```rust
// BEFORE (manual hex slicing — fragile):
fn decode_changed_threshold(log: &EthLog) -> Option<serde_json::Value> {
    let data_hex = log.data.strip_prefix("0x")?;
    let threshold = u64::from_str_radix(&data_hex[0..64].trim_start_matches('0'), 16).ok()?;
    Some(json!({"threshold": threshold}))
}

// AFTER (alloy — type-safe):
fn decode_changed_threshold(log: &EthLog) -> Option<serde_json::Value> {
    let data = hex_to_bytes(&log.data)?;
    let decoded = ChangedThreshold::decode_raw_log(&[], &data, true).ok()?;
    Some(json!({"threshold": decoded.threshold.to::<u64>()}))
}
```

**Known bug fixed by migration:** `SafeModuleTransaction` fallback path only extracted `module` field when data was < 320 hex chars, causing 99.9% of module txs to have incomplete data. The `decode_raw_log()` approach handles all data lengths correctly.

### Phase 3: SafeTx `sol!` migration — LOW VALUE (optional)

Would require two `sol!` struct definitions to handle `baseGas` vs `dataGas` naming. Current hybrid approach works and is well-tested. Defer unless the code needs modification for other reasons.

---

## Decision Log

| Decision | Choice | Rationale |
|----------|--------|-----------|
| EIP-712 hashing | `alloy-sol-types` `sol!` macro | Compile-time type safety, auto domain separator, no manual encoding |
| Calldata decoding | `alloy-dyn-abi` (runtime) | Must handle arbitrary ABIs from DB; `sol!` is compile-time only |
| Event decoding | `alloy-sol-types` `decode_raw_log()` | All events known at compile time; type-safe over manual hex |
| Signature recovery | `k256` (direct) | `alloy-signer` lacks `ecrecover`; `alloy-signer-local` needs rustc 1.91+ |
| Umbrella `alloy` crate | **Avoid** | `alloy-consensus` causes serde `__private` conflicts |
| `alloy-signer-local` | **Avoid** | Requires rustc 1.91+; k256 does everything we need |
| `alloy-dyn-abi::TypedData` | Not needed | We know all EIP-712 types at compile time; `sol!` is faster and safer |

---

## File Map

```
crates/common/src/tx_decoder.rs           — TxDecoder (calldata, alloy-dyn-abi)
crates/indexer/src/indexers/events.rs      — sol! event definitions (alloy-sol-types)
crates/indexer/src/indexers/safe_events.rs — event log decoders (mixed: alloy + manual)
crates/api/src/auth.rs                     — EIP-712 hashing + signature recovery (manual → sol!)
crates/safe-protocol/src/safe_tx.rs        — SafeTx EIP-712 hash (hybrid: abi_encode + manual)
```
