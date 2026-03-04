# QA Phase 3: Blockchain Indexing Engine Audit

**Overall Confidence: Medium**

There are several correctness issues that must be fixed before production use. The core adaptive block range algorithm is correct, but missing events, incorrect indexed parameter handling, and the reindex-again logic deviation are significant.

---

## 1. Event ABI / topic0 Verification

### How topic0 works

`topic0 = keccak256(event_signature_string)` where the signature string uses canonical types but **does NOT include the `indexed` keyword**. For example:
- `ExecutionSuccess(bytes32 txHash, uint256 payment)` has **the same topic0** regardless of whether `txHash` is indexed or not.
- The `indexed` keyword only affects **where** the data appears in the log (topics vs data section), not the topic0 hash.

However, `alloy_sol_types::sol!` generates both the SIGNATURE_HASH and the **decoding logic** based on the declared `indexed` attributes. If a parameter is declared `indexed` in the sol! macro but is non-indexed in the actual log (or vice versa), the topic0 will match but **decode_raw_log will fail** because it expects the parameter in the wrong place.

### Event-by-event verification

| Event | Rust sol! definition | Python v1.3.0 | Python v1.4.1 | topic0 Match | Decode Compat | Status |
|-------|---------------------|---------------|---------------|-------------|---------------|--------|
| SafeSetup | `initiator` indexed, rest non-indexed | Same | Same | Yes | Yes | OK |
| ApproveHash | `approvedHash` indexed, `owner` indexed | Same | Same | Yes | Yes | OK |
| SignMsg | `msgHash` indexed | Same | Same | Yes | Yes | OK |
| ExecutionFailure | Non-indexed | `bytes32 txHash, uint256 payment` (non-indexed) | `bytes32 indexed txHash, uint256 payment` | See note | See note | **BUG** |
| ExecutionSuccess | Non-indexed | `bytes32 txHash, uint256 payment` (non-indexed) | `bytes32 indexed txHash, uint256 payment` | See note | See note | **BUG** |
| SafeMultiSigTransaction | All non-indexed | Same in v1.3.0 | Same in v1.4.1 | Yes | Yes | OK |
| EnabledModule | `module` non-indexed | Non-indexed (v1.3.0) | `indexed module` (v1.4.1) | See note | See note | **BUG** |
| DisabledModule | `module` non-indexed | Non-indexed (v1.3.0) | `indexed module` (v1.4.1) | See note | See note | **BUG** |
| AddedOwner | `owner` non-indexed | Non-indexed (v1.3.0) | `indexed owner` (v1.4.1) | See note | See note | **BUG** |
| RemovedOwner | `owner` non-indexed | Non-indexed (v1.3.0) | `indexed owner` (v1.4.1) | See note | See note | **BUG** |
| ChangedThreshold | `threshold` non-indexed | Same in both versions | Same | Yes | Yes | OK |
| ChangedFallbackHandler | `handler` non-indexed | Non-indexed (v1.3.0) | `indexed handler` (v1.4.1) | See note | See note | **BUG** |
| ChangedGuard | `guard` non-indexed | Non-indexed (v1.3.0) | `indexed guard` (v1.4.1) | See note | See note | **BUG** |
| SafeReceived | `sender` indexed, `value` non-indexed | Same | Same | Yes | Yes | OK |
| Transfer (ERC20) | `from` indexed, `to` indexed, `value` non-indexed | Same | Same | Yes | Yes | OK |
| ProxyCreationV111 | `address proxy` (non-indexed) | Same | N/A | Yes | Yes | OK |
| ProxyCreationV130 | `address proxy, address singleton` (non-indexed) | Same | N/A | Yes | Yes | OK |

### Critical Bug: Missing v1.4.1 indexed variants for decode

**Problem**: The topic0 is the SAME between v1.3.0 and v1.4.1 for all the events above (since `indexed` doesn't affect the signature hash). However, `decode_raw_log` in alloy expects the data layout to match the declaration. The Rust code only declares the v1.3.0 (non-indexed) versions.

When a v1.4.1 Safe emits `ExecutionSuccess(bytes32 indexed txHash, uint256 payment)`:
- topic0 is the same as v1.3.0 (matches the filter)
- But `txHash` is in `topics[1]` instead of in `data`
- The Rust `decode_raw_log` call with the non-indexed definition will **fail** because it expects `txHash` in data

**Impact**: Logs from v1.4.1 Safes for these events will fail to decode and be silently skipped. This affects:
- `ExecutionSuccess` / `ExecutionFailure` (txHash indexed in v1.4.1)
- `AddedOwner` / `RemovedOwner` (owner indexed in v1.4.1)
- `EnabledModule` / `DisabledModule` (module indexed in v1.4.1)
- `ChangedFallbackHandler` (handler indexed in v1.4.1)
- `ChangedGuard` (guard indexed in v1.4.1)

**Fix required**: Define BOTH the v1.3.0 and v1.4.1 versions in the `sol!` macro, and attempt to decode with each variant (like Python does). The `decode_log` function should try the v1.3.0 version first, then fall back to the v1.4.1 version (or vice versa).

Python handles this by listing both contract versions in `contract_events` (lines 243-271 of `safe_events_indexer.py`) and trying each ABI to decode the log (lines 225-233 of `events_indexer.py`).

### Missing event: ProxyCreation v1.4.1

Python also lists:
```python
proxy_factory_v1_4_1_contract.events.ProxyCreation()
# event ProxyCreation(SafeProxy indexed proxy, address singleton)
```

The v1.4.1 ProxyCreation has `proxy` as **indexed** (unlike v1.3.0 where it's non-indexed). This means:
- Same topic0 (parameter name/type unchanged)
- But `proxy` address is in `topics[1]` instead of `data`

The Rust code in `proxy_factory.rs` only decodes proxy from `data` (line 99-103), so v1.4.1 ProxyCreation events would extract the wrong proxy address.

---

## 2. Missing Events (not defined in Rust at all)

The following events are present in Python's `contract_events` but **completely absent** from the Rust `events.rs`:

| Event | Python source | Impact |
|-------|--------------|--------|
| `SafeModuleTransaction(address module, address to, uint256 value, bytes data, uint8 operation)` | safe_events_indexer.py:239 | Module transactions will not be indexed. Maps to `execTransactionFromModule` function_name. |
| `ChangedMasterCopy(address masterCopy)` | safe_events_indexer.py:273 (from v1.1.1 contract) | Master copy changes will not be indexed. Maps to `changeMasterCopy` function_name. |
| `ExecutionFromModuleSuccess(address indexed module)` | safe_events_indexer.py:253 | Not indexed in Python's `_process_decoded_element` either (falls through to "else" which sets `internal_tx_decoded = None`), but the topic IS included in the filter to receive these logs. |
| `ExecutionFromModuleFailure(address indexed module)` | safe_events_indexer.py:254 | Same as above. |

**Impact**: `SafeModuleTransaction` and `ChangedMasterCopy` are significant omissions. Without them:
- Module transactions (execTransactionFromModule) from L2 Safes will never be indexed
- Master copy upgrades (changeMasterCopy) via the v1.1.1 event will not be detected

---

## 3. Adaptive Block Range Algorithm

### `adjust_limit()` - Verified CORRECT

| Condition | Python | Rust | Match |
|-----------|--------|------|-------|
| elapsed > 30s | `limit // 2, min 1` | `limit / 2, max(1)` | Yes |
| elapsed > 10s | `limit - 20, min 1` | `limit.saturating_sub(20).max(1)` | Yes |
| elapsed < 2s | `limit * 2` | `limit.saturating_mul(2)` | Yes |
| elapsed < 5s | `limit + 20` | `limit + 20` | Yes |
| 5s-10s | no change | no change | Yes |
| Cap by max | `if max and limit > max: limit = max` | `if max > 0: limit.min(max)` | Yes |

Python uses seconds (int), Rust uses milliseconds. Thresholds correctly mapped: 2s->2000ms, 5s->5000ms, 10s->10000ms, 30s->30000ms.

**Note**: Python only adjusts when `(1 + to_block - from_block) == block_process_limit` (i.e., processing a full window). The Rust code in `adjust_limit()` does not have this guard - it's expected to be called unconditionally. This is acceptable if the caller only calls `adjust_limit` when appropriate, but it should be noted as a behavioral difference.

### `next_range()` - DEVIATION from Python

Python's `get_block_numbers_for_search` and `get_to_block_number`:
```python
# get_to_block_number:
to = min(from_block + block_process_limit - 1, current_block - confirmations)

# get_block_numbers_for_search (reindex logic):
if from_block + block_process_limit > current_block - confirmations:
    blocks_to_reindex = min(
        block_process_limit - (to_block - from_block + 1),
        blocks_to_reindex_again
    )
    from_block = max(from_block - blocks_to_reindex, 0)
```

Python backs up `from_block` (reduces `from`), NOT `to_block`.

Rust's `next_range()`:
```rust
let to = if blocks_to_reindex_again > 0 && to >= safe_head {
    to.saturating_sub(blocks_to_reindex_again)
} else {
    to
};
```

Rust backs up `to_block` (reduces `to`).

**Impact**: This is a **behavioral difference**. Python rewinds the start of the window to re-scan previously indexed blocks. Rust rewinds the end of the window, which means it scans fewer blocks total but does NOT re-scan any previously seen blocks. The Python approach is specifically designed to catch events that may have been missed due to short reorgs.

**Verdict**: The Rust implementation does NOT match the Python reindex-again semantics. This should be fixed.

---

## 4. Function Name Mapping

### `topic0_to_function_name()` in events.rs

| Event | Expected function_name | Rust mapping | Status |
|-------|----------------------|--------------|--------|
| SafeSetup | `setup` | `setup` | OK |
| SafeMultiSigTransaction | `execTransaction` | `execTransaction` | OK |
| ExecutionSuccess | (ignored, no InternalTxDecoded) | `execTransaction` | **WRONG** |
| ExecutionFailure | (ignored, no InternalTxDecoded) | `execTransaction` | **WRONG** |
| AddedOwner | `addOwnerWithThreshold` | `addOwnerWithThreshold` | OK |
| RemovedOwner | `removeOwner` | `removeOwner` | OK |
| ChangedThreshold | `changeThreshold` | `changeThreshold` | OK |
| ChangedFallbackHandler | `setFallbackHandler` | `setFallbackHandler` | OK |
| ChangedGuard | `setGuard` | `setGuard` | OK |
| EnabledModule | `enableModule` | `enableModule` | OK |
| DisabledModule | `disableModule` | `disableModule` | OK |
| ApproveHash | `approveHash` | `approveHash` | OK |
| SafeModuleTransaction | `execTransactionFromModule` | **MISSING** (not in events.rs) | **MISSING** |
| ChangedMasterCopy | `changeMasterCopy` | **MISSING** (not in events.rs) | **MISSING** |
| SafeReceived | (ether transfer, InternalTx only, no InternalTxDecoded) | Returns `None` | OK |
| ProxyCreation | (handled separately) | Returns `None` | OK |
| SignMsg | (ignored) | Returns `None` | OK |

### Bugs in function_name mapping

1. **ExecutionSuccess/ExecutionFailure -> "execTransaction"**: In Python, these events do NOT produce an `InternalTxDecoded` row. They are explicitly handled in the else branch: `internal_tx_decoded = None`. The Rust code incorrectly maps them to `"execTransaction"` which would create duplicate/spurious `InternalTxDecoded` rows. Only `SafeMultiSigTransaction` should map to `"execTransaction"`.

2. **SafeModuleTransaction -> "execTransactionFromModule"**: Missing entirely from Rust.

3. **ChangedMasterCopy -> "changeMasterCopy"**: Missing entirely from Rust.

---

## 5. TxProcessor `decode_to_safe_function()` Completeness

| function_name | SafeFunction variant | Rust impl | Status |
|--------------|---------------------|-----------|--------|
| `setup` | `SafeFunction::Setup { owners, threshold, fallback_handler, master_copy }` | Yes | OK |
| `addOwnerWithThreshold` | `SafeFunction::AddOwnerWithThreshold { owner, threshold }` | Yes | OK |
| `removeOwner` | `SafeFunction::RemoveOwner { prev_owner, owner, threshold }` | Yes | OK |
| `swapOwner` | `SafeFunction::SwapOwner { prev_owner, old_owner, new_owner }` | Yes | OK |
| `changeThreshold` | `SafeFunction::ChangeThreshold { threshold }` | Yes | OK |
| `changeMasterCopy` | `SafeFunction::ChangeMasterCopy { master_copy }` | Yes | OK |
| `setFallbackHandler` | `SafeFunction::SetFallbackHandler { handler }` | Yes | OK |
| `setGuard` | `SafeFunction::SetGuard { guard }` | Yes | OK |
| `enableModule` | `SafeFunction::EnableModule { module }` | Yes | OK |
| `disableModule` | `SafeFunction::DisableModule { prev_module, module }` | Yes | OK |
| `execTransaction` | `SafeFunction::ExecTransaction { nonce }` | Yes | OK |
| `approveHash` | `SafeFunction::ApproveHash { hash, owner }` | Yes | OK |
| `execTransactionFromModule` | N/A (no SafeFunction needed - Python just creates ModuleTransaction) | Not needed in SafeFunction | OK |
| `removeOwnerWithThreshold` | Should map same as `removeOwner` (Python line 524-528 handles both) | **MISSING** | **BUG** |

### Bug: Missing `removeOwnerWithThreshold`

Python's tx_processor.py line 524:
```python
elif function_name in ("addOwnerWithThreshold", "removeOwner", "removeOwnerWithThreshold"):
```

The Rust `decode_to_safe_function` only matches `"removeOwner"` but not `"removeOwnerWithThreshold"`. While `removeOwnerWithThreshold` may not be emitted by the L2 event path (since the event is `RemovedOwner` which maps to `removeOwner`), if a tracing-mode decoded tx has `function_name="removeOwnerWithThreshold"`, the Rust processor would fail to handle it.

### Note on `setup` field names

The Rust `decode_to_safe_function` for `"setup"` uses `args["_to"]` for `master_copy`. However, in Python's `_process_safe_creation_events`, the master copy comes from `proxy_creation_event["args"].get("singleton")`, not from the setup args. The setup args have `initiator`, `owners`, `threshold`, `initializer`, `fallbackHandler` - there is no `_to` field. The `master_copy` for the setup comes from `internal_tx.to` in Python (line 478: `master_copy = internal_tx.to`). The Rust code tries to extract `_to` from JSON args which will likely be absent, falling back to `Address::ZERO`.

---

## 6. JSON-RPC Provider

### LogFilter serialization - OK

```rust
#[derive(Debug, Clone, serde::Serialize)]
pub struct LogFilter {
    #[serde(rename = "fromBlock")]
    pub from_block: String,
    #[serde(rename = "toBlock")]
    pub to_block: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub address: Vec<String>,
    pub topics: Vec<serde_json::Value>,
}
```

Topics format: `[[topic0_a, topic0_b, ...]]` - array of arrays, OR semantics within position 0. This matches Python's `"topics": [filter_topics]` format.

### Empty result handling - OK

```rust
let logs: Vec<EthLog> = serde_json::from_value(result)?;
```

An empty JSON array `[]` will correctly deserialize to an empty `Vec<EthLog>`.

### RPC error handling - OK

```rust
if let Some(err) = resp.get("error") {
    return Err(IndexerError::Rpc(err.to_string()));
}
```

Checks for JSON-RPC error field before accessing `result`.

### Minor concern: `result` null handling

If the JSON-RPC response has `"result": null` (which can happen with some nodes), `resp["result"].clone()` returns `Value::Null`, and `serde_json::from_value(Value::Null)` for `Vec<EthLog>` will fail with a JSON error. This is acceptable behavior (error propagation), though Python may handle this differently.

---

## 7. Tests Run and Results

```
cargo test -p indexer
running 29 tests (inline) + 7 tests (integration) = 36 total
test result: ok. 36 passed; 0 failed; 0 ignored
```

All existing tests pass. However, the test coverage is relatively thin:
- No tests for `decode_log()` with v1.4.1 indexed variants
- No tests for `topic0_to_function_name` for all events
- No tests for `SafeModuleTransaction` or `ChangedMasterCopy` (because they don't exist)
- No tests for the `process_log` SQL logic (requires database)
- No tests for `blocks_to_reindex_again` behavior in `next_range`

---

## 8. Bugs Found (Summary)

### Critical

| # | Bug | File | Impact |
|---|-----|------|--------|
| 1 | Missing v1.4.1 indexed event variants | `events.rs` | v1.4.1 Safe logs will fail to decode for ExecutionSuccess/Failure, AddedOwner, RemovedOwner, EnabledModule, DisabledModule, ChangedFallbackHandler, ChangedGuard |
| 2 | Missing `SafeModuleTransaction` event | `events.rs` | Module transactions from L2 Safes will not be indexed |
| 3 | Missing `ChangedMasterCopy` event | `events.rs` | Master copy upgrades will not be detected |
| 4 | ExecutionSuccess/Failure incorrectly mapped to "execTransaction" | `events.rs:202-204` | Will create spurious InternalTxDecoded rows |
| 5 | `blocks_to_reindex_again` backs up `to` instead of `from` | `block_range.rs:87-91` | Reindex-again safety net works differently from Python, may miss events near chain head |

### Medium

| # | Bug | File | Impact |
|---|-----|------|--------|
| 6 | Missing `removeOwnerWithThreshold` function_name | `tx_processor.rs` | Edge case if tracing-mode decoded txs use this name |
| 7 | `setup` tries `args["_to"]` for master_copy | `tx_processor.rs:254` | Will likely be absent, defaults to Address::ZERO instead of actual master copy |
| 8 | Missing v1.4.1 ProxyCreation indexed proxy handling | `proxy_factory.rs` | v1.4.1 ProxyCreation logs decode proxy from wrong location |
| 9 | Missing `ExecutionFromModuleSuccess`/`ExecutionFromModuleFailure` events | `events.rs` | Python includes these in the topic filter even though they don't create decoded rows |

### Low

| # | Bug | File | Impact |
|---|-----|------|--------|
| 10 | `adjust_limit` doesn't check if processing a full window | `block_range.rs` | Could adjust limit based on partial scans; Python guards against this |

---

## 9. Remaining Risks

- **No live RPC integration tests**: All tests are pure unit tests. The actual eth_getLogs request format, log parsing from real nodes, and database interaction remain untested. These need a live RPC or a local testnet (like Anvil/Ganache) to verify end-to-end.
- **No v1.4.1 Safe contract testing**: The indexed parameter differences between v1.3.0 and v1.4.1 are a significant source of bugs. Testing against a v1.4.1 Safe deployment would catch issues #1 and #8.
- **SQL schema assumptions**: The `process_log` method in `safe_events.rs` inserts into `history_ethereumtx`, `history_internaltx`, and `history_internaltxdecoded` with hardcoded column names. Any migration changes could break these.
- **Block timestamp handling**: The Rust code uses `NOW()` for `history_internaltx.timestamp` instead of the actual block timestamp (Python prefetches block timestamps). This means all indexed transactions will have the indexer-run timestamp instead of the block timestamp.

---

## 10. Recommendations

1. **Fix Critical Bugs 1-5** before any production deployment
2. Add v1.4.1 event variants with fallback decoding (try both indexed and non-indexed versions)
3. Add `SafeModuleTransaction` and `ChangedMasterCopy` events
4. Fix `ExecutionSuccess`/`ExecutionFailure` mapping to return `None` instead of `"execTransaction"`
5. Fix `blocks_to_reindex_again` to back up `from_block` instead of `to_block`
6. Add integration tests using Anvil/Ganache with deployed Safe contracts
7. Fix block timestamp to use actual block timestamp, not `NOW()`
