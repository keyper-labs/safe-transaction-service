//! ABI-based transaction data decoder.
//!
//! Mirrors Python's `contracts/tx_decoder.py`:
//! - Parses ABI JSON to extract function selectors (first 4 bytes of keccak256(signature))
//! - Decodes calldata parameters using `alloy-dyn-abi`
//! - Supports nested decoding for MultiSend and execTransaction
//! - Loads hardcoded ABIs at startup, DB ABIs at runtime

use std::collections::HashMap;

use alloy_dyn_abi::{DynSolValue, JsonAbiExt};
use alloy_json_abi::{Function, JsonAbi};
use alloy_primitives::keccak256;
use serde::{Deserialize, Serialize};

/// A decoded function parameter — matches Python's `ParameterDecoded`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParameterDecoded {
    pub name: String,
    #[serde(rename = "type")]
    pub param_type: String,
    pub value: serde_json::Value,
    /// Present when inner data can be decoded (e.g. MultiSend transactions,
    /// execTransaction's `data` parameter).
    #[serde(rename = "valueDecoded", skip_serializing_if = "Option::is_none")]
    pub value_decoded: Option<serde_json::Value>,
}

/// A decoded transaction — matches Python's `DataDecoded`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DataDecoded {
    pub method: String,
    pub parameters: Vec<ParameterDecoded>,
}

/// Errors during decoding.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("cannot decode: data too short or no matching selector")]
    CannotDecode,
    #[error("unexpected decoding problem: {0}")]
    Unexpected(String),
}

/// 4-byte function selector.
type Selector = [u8; 4];

/// An entry in the selector map: the parsed function + its JSON ABI representation.
#[derive(Debug, Clone)]
struct FnEntry {
    function: Function,
}

/// ABI-based transaction decoder.
///
/// Holds a map of 4-byte selectors → function ABI entries.
/// Supports nested decoding for MultiSend `multiSend(bytes)` and
/// Safe `execTransaction(address,uint256,bytes,...)`.
pub struct TxDecoder {
    /// Global selector map (hardcoded + DB ABIs).
    selectors: HashMap<Selector, FnEntry>,
    /// Per-address selector overrides from DB.
    address_selectors: HashMap<Vec<u8>, HashMap<Selector, FnEntry>>,
    /// MultiSend selector for nested decoding.
    multisend_selector: Option<Selector>,
    /// execTransaction selector (0x6a761202).
    exec_tx_selector: Selector,
}

impl TxDecoder {
    /// Creates a new decoder with no ABIs loaded.
    pub fn new() -> Self {
        Self {
            selectors: HashMap::new(),
            address_selectors: HashMap::new(),
            multisend_selector: None,
            exec_tx_selector: [0x6a, 0x76, 0x12, 0x02],
        }
    }

    /// Loads ABIs from JSON arrays. Later ABIs take precedence on selector collision.
    pub fn load_abis(&mut self, abi_jsons: &[&str]) {
        for json_str in abi_jsons {
            self.load_abi_json(json_str);
        }
    }

    /// Loads a single ABI JSON string, tolerating missing `outputs` fields.
    pub fn load_abi_json(&mut self, json_str: &str) {
        // Try strict parse first
        if let Ok(abi) = serde_json::from_str::<JsonAbi>(json_str) {
            self.add_json_abi(&abi);
            return;
        }
        // Fallback: parse as array of items and add missing `outputs`
        if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(json_str) {
            let patched: Vec<serde_json::Value> = items
                .into_iter()
                .map(|mut item| {
                    if let Some(obj) = item.as_object_mut() {
                        if obj.get("type").and_then(|v| v.as_str()) == Some("function") {
                            obj.entry("outputs").or_insert(serde_json::json!([]));
                        }
                    }
                    item
                })
                .collect();
            if let Ok(json) = serde_json::to_string(&patched) {
                if let Ok(abi) = serde_json::from_str::<JsonAbi>(&json) {
                    self.add_json_abi(&abi);
                }
            }
        }
    }

    /// Adds all functions from a parsed JSON ABI.
    pub fn add_json_abi(&mut self, abi: &JsonAbi) {
        for (_, functions) in abi.functions.iter() {
            for func in functions {
                let selector = compute_selector(func);
                // Track multiSend selector
                if func.name == "multiSend" && func.inputs.len() == 1 {
                    self.multisend_selector = Some(selector);
                }
                self.selectors.insert(selector, FnEntry {
                    function: func.clone(),
                });
            }
        }
    }

    /// Adds functions from a JSON ABI value (from database JSONB).
    /// Tolerant of missing `outputs` fields.
    pub fn add_json_abi_value(&mut self, abi_value: &serde_json::Value) {
        let json_str = abi_value.to_string();
        self.load_abi_json(&json_str);
    }

    /// Adds a per-address ABI override (from database).
    pub fn add_address_abi(&mut self, address: &[u8], abi: &JsonAbi) {
        let map = self.address_selectors
            .entry(address.to_vec())
            .or_default();
        for (_, functions) in abi.functions.iter() {
            for func in functions {
                let selector = compute_selector(func);
                map.insert(selector, FnEntry {
                    function: func.clone(),
                });
            }
        }
    }

    /// Adds a per-address ABI override from a JSON value (from database).
    pub fn add_address_abi_value(&mut self, address: &[u8], abi_value: &serde_json::Value) {
        let json_str = abi_value.to_string();
        // Try strict parse first
        if let Ok(abi) = serde_json::from_str::<JsonAbi>(&json_str) {
            self.add_address_abi(address, &abi);
            return;
        }
        // Fallback: patch missing outputs
        if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&json_str) {
            let patched: Vec<serde_json::Value> = items
                .into_iter()
                .map(|mut item| {
                    if let Some(obj) = item.as_object_mut() {
                        if obj.get("type").and_then(|v| v.as_str()) == Some("function") {
                            obj.entry("outputs").or_insert(serde_json::json!([]));
                        }
                    }
                    item
                })
                .collect();
            if let Ok(json) = serde_json::to_string(&patched) {
                if let Ok(abi) = serde_json::from_str::<JsonAbi>(&json) {
                    self.add_address_abi(address, &abi);
                }
            }
        }
    }

    /// Decode transaction calldata, returning `DataDecoded` or `None`.
    pub fn get_data_decoded(
        &self,
        data: &[u8],
        address: Option<&[u8]>,
    ) -> Option<DataDecoded> {
        match self.decode_transaction_with_types(data, address) {
            Ok(decoded) => Some(decoded),
            Err(_) => None,
        }
    }

    /// Decode calldata into method name + typed parameters.
    pub fn decode_transaction_with_types(
        &self,
        data: &[u8],
        address: Option<&[u8]>,
    ) -> Result<DataDecoded, DecodeError> {
        if data.len() < 4 {
            return Err(DecodeError::CannotDecode);
        }

        let selector: Selector = data[..4].try_into().unwrap();
        let params_data = &data[4..];

        let entry = self.resolve_function(&selector, address)
            .ok_or(DecodeError::CannotDecode)?;

        let func = &entry.function;
        let decoded_values = func
            .abi_decode_input(params_data, false)
            .map_err(|e| DecodeError::Unexpected(e.to_string()))?;

        let mut parameters: Vec<ParameterDecoded> = func
            .inputs
            .iter()
            .zip(decoded_values.iter())
            .map(|(input, value)| ParameterDecoded {
                name: input.name.clone(),
                param_type: input.ty.to_string(),
                value: dyn_sol_value_to_json(value),
                value_decoded: None,
            })
            .collect();

        // Nested decoding for MultiSend and execTransaction
        self.decode_nested(data, &selector, &mut parameters);

        Ok(DataDecoded {
            method: func.name.clone(),
            parameters,
        })
    }

    /// Resolve the best function entry for a selector, considering address-specific overrides.
    fn resolve_function(
        &self,
        selector: &Selector,
        address: Option<&[u8]>,
    ) -> Option<&FnEntry> {
        // First check if selector exists in global map
        if self.selectors.contains_key(selector) {
            // If address provided, prefer address-specific ABI
            if let Some(addr) = address {
                if let Some(addr_map) = self.address_selectors.get(addr) {
                    if let Some(entry) = addr_map.get(selector) {
                        return Some(entry);
                    }
                }
            }
            return self.selectors.get(selector);
        }

        // Also check address-specific even if not in global map
        if let Some(addr) = address {
            if let Some(addr_map) = self.address_selectors.get(addr) {
                if let Some(entry) = addr_map.get(selector) {
                    return Some(entry);
                }
            }
        }

        None
    }

    /// Decode nested data for MultiSend and execTransaction parameters.
    fn decode_nested(
        &self,
        data: &[u8],
        selector: &Selector,
        parameters: &mut [ParameterDecoded],
    ) {
        // MultiSend: decode the `transactions` bytes parameter
        if Some(*selector) == self.multisend_selector {
            if let Some(param) = parameters.first_mut() {
                if let Some(decoded) = self.decode_multisend_data(data) {
                    param.value_decoded = Some(serde_json::to_value(&decoded).unwrap_or_default());
                }
            }
        }
        // execTransaction: decode the inner `data` parameter (index 2)
        else if *selector == self.exec_tx_selector && parameters.len() > 2 {
            let inner_data_hex = parameters[2].value.as_str().unwrap_or("");
            if let Some(inner_bytes) = decode_hex(inner_data_hex) {
                if !inner_bytes.is_empty() {
                    // `to` address is parameters[0]
                    let to_addr = parameters[0].value.as_str()
                        .and_then(|s| decode_hex(s));
                    let decoded = self.get_data_decoded(
                        &inner_bytes,
                        to_addr.as_deref(),
                    );
                    if let Some(dd) = decoded {
                        parameters[2].value_decoded =
                            Some(serde_json::to_value(&dd).unwrap_or_default());
                    }
                }
            }
        }
    }

    /// Decode MultiSend packed transactions.
    ///
    /// MultiSend data format (after ABI decoding the `transactions` bytes):
    /// Packed sequence of: operation (1 byte) | to (20 bytes) | value (32 bytes) | dataLength (32 bytes) | data (dataLength bytes)
    fn decode_multisend_data(&self, raw_calldata: &[u8]) -> Option<Vec<MultisendDecoded>> {
        if raw_calldata.len() < 4 {
            return None;
        }

        // First ABI-decode to get the inner `transactions` bytes
        let selector: Selector = raw_calldata[..4].try_into().ok()?;
        let entry = self.selectors.get(&selector)?;
        let decoded = entry.function.abi_decode_input(&raw_calldata[4..], false).ok()?;
        let transactions_bytes = match decoded.first()? {
            DynSolValue::Bytes(b) => b.clone(),
            _ => return None,
        };

        let mut results = Vec::new();
        let mut offset = 0;
        let data = &transactions_bytes;

        while offset < data.len() {
            // operation: 1 byte
            if offset >= data.len() { break; }
            let operation = data[offset];
            offset += 1;

            // to: 20 bytes
            if offset + 20 > data.len() { break; }
            let to = &data[offset..offset + 20];
            offset += 20;

            // value: 32 bytes (big-endian U256)
            if offset + 32 > data.len() { break; }
            let value_bytes = &data[offset..offset + 32];
            let value = u256_from_be_bytes(value_bytes);
            offset += 32;

            // dataLength: 32 bytes
            if offset + 32 > data.len() { break; }
            let data_length_bytes = &data[offset..offset + 32];
            let data_length = u256_from_be_bytes(data_length_bytes)
                .parse::<usize>()
                .unwrap_or(0);
            offset += 32;

            // data: dataLength bytes
            if offset + data_length > data.len() { break; }
            let tx_data = if data_length > 0 {
                Some(data[offset..offset + data_length].to_vec())
            } else {
                None
            };
            offset += data_length;

            let data_hex = tx_data.as_ref().map(|d| format!("0x{}", hex::encode(d)));
            let data_decoded = tx_data.as_ref().and_then(|d| {
                if d.len() >= 4 {
                    self.get_data_decoded(d, Some(to))
                } else {
                    None
                }
            });

            results.push(MultisendDecoded {
                operation: operation as u8,
                to: checksum_addr(to),
                value,
                data: data_hex,
                data_decoded,
            });
        }

        Some(results)
    }
}

impl Default for TxDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// A decoded MultiSend sub-transaction.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MultisendDecoded {
    pub operation: u8,
    pub to: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_decoded: Option<DataDecoded>,
}

/// Convert 20-byte address to EIP-55 checksummed hex string.
fn checksum_addr(bytes: &[u8]) -> String {
    if bytes.len() == 20 {
        let addr = alloy_primitives::Address::from_slice(bytes);
        addr.to_checksum(None)
    } else {
        format!("0x{}", hex::encode(bytes))
    }
}

/// Compute the 4-byte function selector from an alloy Function.
fn compute_selector(func: &Function) -> Selector {
    let sig = func.signature();
    let hash = keccak256(sig.as_bytes());
    let mut sel = [0u8; 4];
    sel.copy_from_slice(&hash[..4]);
    sel
}

/// Convert a `DynSolValue` to a JSON value, matching Python's serialization:
/// - bytes → "0x..." hex string
/// - integers → string (to avoid JS precision issues)
/// - addresses → "0x..." checksummed
/// - arrays/tuples → recursively converted
fn dyn_sol_value_to_json(value: &DynSolValue) -> serde_json::Value {
    match value {
        DynSolValue::Bool(b) => serde_json::Value::Bool(*b),
        DynSolValue::Int(v, _) => serde_json::Value::String(v.to_string()),
        DynSolValue::Uint(v, _) => serde_json::Value::String(v.to_string()),
        DynSolValue::FixedBytes(b, _) => {
            serde_json::Value::String(format!("0x{}", hex::encode(b.as_slice())))
        }
        DynSolValue::Address(a) => {
            serde_json::Value::String(a.to_checksum(None))
        }
        DynSolValue::Function(f) => {
            serde_json::Value::String(format!("0x{}", hex::encode(f.as_slice())))
        }
        DynSolValue::Bytes(b) => {
            serde_json::Value::String(format!("0x{}", hex::encode(b)))
        }
        DynSolValue::String(s) => serde_json::Value::String(s.clone()),
        DynSolValue::Array(items) | DynSolValue::FixedArray(items) => {
            serde_json::Value::Array(items.iter().map(dyn_sol_value_to_json).collect())
        }
        DynSolValue::Tuple(items) => {
            serde_json::Value::Array(items.iter().map(dyn_sol_value_to_json).collect())
        }
        #[allow(unreachable_patterns)]
        _ => serde_json::Value::Null,
    }
}

/// Parse a hex string (with or without "0x" prefix) to bytes.
fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    hex::decode(s).ok()
}

/// Convert 32 big-endian bytes to a decimal string (U256).
fn u256_from_be_bytes(bytes: &[u8]) -> String {
    // Use alloy_primitives::U256 for proper big integer handling
    if bytes.len() == 32 {
        let val = alloy_primitives::U256::from_be_slice(bytes);
        val.to_string()
    } else {
        "0".to_string()
    }
}

// ─── Hardcoded Safe ABI fragments as JSON ────────────────────────────────────
// These cover the most critical decodable functions. The full set of third-party
// ABIs (Aave, Compound, etc.) is loaded from the database at runtime.

/// Minimal Safe v1.3.0+ ABI JSON for the decoder (functions only).
pub const SAFE_V1_3_ABI_JSON: &str = r#"[
  {"type":"function","name":"setup","inputs":[{"name":"_owners","type":"address[]"},{"name":"_threshold","type":"uint256"},{"name":"to","type":"address"},{"name":"data","type":"bytes"},{"name":"fallbackHandler","type":"address"},{"name":"paymentToken","type":"address"},{"name":"payment","type":"uint256"},{"name":"paymentReceiver","type":"address"}],"outputs":[]},
  {"type":"function","name":"execTransaction","inputs":[{"name":"to","type":"address"},{"name":"value","type":"uint256"},{"name":"data","type":"bytes"},{"name":"operation","type":"uint8"},{"name":"safeTxGas","type":"uint256"},{"name":"baseGas","type":"uint256"},{"name":"gasPrice","type":"uint256"},{"name":"gasToken","type":"address"},{"name":"refundReceiver","type":"address"},{"name":"signatures","type":"bytes"}],"outputs":[{"name":"success","type":"bool"}]},
  {"type":"function","name":"addOwnerWithThreshold","inputs":[{"name":"owner","type":"address"},{"name":"_threshold","type":"uint256"}],"outputs":[]},
  {"type":"function","name":"removeOwner","inputs":[{"name":"prevOwner","type":"address"},{"name":"owner","type":"address"},{"name":"_threshold","type":"uint256"}],"outputs":[]},
  {"type":"function","name":"swapOwner","inputs":[{"name":"prevOwner","type":"address"},{"name":"oldOwner","type":"address"},{"name":"newOwner","type":"address"}],"outputs":[]},
  {"type":"function","name":"changeThreshold","inputs":[{"name":"_threshold","type":"uint256"}],"outputs":[]},
  {"type":"function","name":"enableModule","inputs":[{"name":"module","type":"address"}],"outputs":[]},
  {"type":"function","name":"disableModule","inputs":[{"name":"prevModule","type":"address"},{"name":"module","type":"address"}],"outputs":[]},
  {"type":"function","name":"setFallbackHandler","inputs":[{"name":"handler","type":"address"}],"outputs":[]},
  {"type":"function","name":"setGuard","inputs":[{"name":"guard","type":"address"}],"outputs":[]},
  {"type":"function","name":"approveHash","inputs":[{"name":"hashToApprove","type":"bytes32"}],"outputs":[]}
]"#;

/// MultiSend ABI JSON.
pub const MULTISEND_ABI_JSON: &str = r#"[
  {"type":"function","name":"multiSend","inputs":[{"name":"transactions","type":"bytes"}],"outputs":[]}
]"#;

/// ERC20 ABI JSON (commonly decoded functions).
pub const ERC20_ABI_JSON: &str = r#"[
  {"type":"function","name":"transfer","inputs":[{"name":"to","type":"address"},{"name":"value","type":"uint256"}],"outputs":[{"name":"","type":"bool"}]},
  {"type":"function","name":"approve","inputs":[{"name":"spender","type":"address"},{"name":"value","type":"uint256"}],"outputs":[{"name":"","type":"bool"}]},
  {"type":"function","name":"transferFrom","inputs":[{"name":"from","type":"address"},{"name":"to","type":"address"},{"name":"value","type":"uint256"}],"outputs":[{"name":"","type":"bool"}]}
]"#;

/// ERC721 ABI JSON.
pub const ERC721_ABI_JSON: &str = r#"[
  {"type":"function","name":"safeTransferFrom","inputs":[{"name":"from","type":"address"},{"name":"to","type":"address"},{"name":"tokenId","type":"uint256"}],"outputs":[]},
  {"type":"function","name":"safeTransferFrom","inputs":[{"name":"from","type":"address"},{"name":"to","type":"address"},{"name":"tokenId","type":"uint256"},{"name":"data","type":"bytes"}],"outputs":[]},
  {"type":"function","name":"transferFrom","inputs":[{"name":"from","type":"address"},{"name":"to","type":"address"},{"name":"tokenId","type":"uint256"}],"outputs":[]},
  {"type":"function","name":"approve","inputs":[{"name":"to","type":"address"},{"name":"tokenId","type":"uint256"}],"outputs":[]},
  {"type":"function","name":"setApprovalForAll","inputs":[{"name":"operator","type":"address"},{"name":"approved","type":"bool"}],"outputs":[]}
]"#;

/// Creates a `TxDecoder` pre-loaded with hardcoded Safe + ERC20/721 + MultiSend ABIs.
pub fn create_default_decoder() -> TxDecoder {
    let mut decoder = TxDecoder::new();
    // ERC721 loaded before ERC20 so that ERC20's `approve(address,uint256)`
    // wins the selector collision — matching Django's behaviour where the
    // default parameter names are (spender, value) not (to, tokenId).
    decoder.load_abis(&[
        SAFE_V1_3_ABI_JSON,
        MULTISEND_ABI_JSON,
        ERC721_ABI_JSON,
        ERC20_ABI_JSON,
    ]);
    decoder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_selector_add_owner() {
        // addOwnerWithThreshold(address,uint256) → 0x0d582f13
        let abi: JsonAbi = serde_json::from_str(SAFE_V1_3_ABI_JSON).unwrap();
        let func = abi.functions.get("addOwnerWithThreshold").unwrap().first().unwrap();
        let sel = compute_selector(func);
        assert_eq!(sel, [0x0d, 0x58, 0x2f, 0x13]);
    }

    #[test]
    fn test_compute_selector_exec_transaction() {
        // execTransaction has selector 0x6a761202
        let abi: JsonAbi = serde_json::from_str(SAFE_V1_3_ABI_JSON).unwrap();
        let func = abi.functions.get("execTransaction").unwrap().first().unwrap();
        let sel = compute_selector(func);
        assert_eq!(sel, [0x6a, 0x76, 0x12, 0x02]);
    }

    #[test]
    fn test_compute_selector_multisend() {
        let abi: JsonAbi = serde_json::from_str(MULTISEND_ABI_JSON).unwrap();
        let func = abi.functions.get("multiSend").unwrap().first().unwrap();
        let sel = compute_selector(func);
        assert_eq!(sel, [0x8d, 0x80, 0xff, 0x0a]);
    }

    #[test]
    fn test_compute_selector_erc20_transfer() {
        // transfer(address,uint256) → 0xa9059cbb
        let abi: JsonAbi = serde_json::from_str(ERC20_ABI_JSON).unwrap();
        let func = abi.functions.get("transfer").unwrap().first().unwrap();
        let sel = compute_selector(func);
        assert_eq!(sel, [0xa9, 0x05, 0x9c, 0xbb]);
    }

    #[test]
    fn test_default_decoder_loads_all_selectors() {
        let decoder = create_default_decoder();
        // Should have selectors from Safe, MultiSend, ERC20, ERC721
        assert!(decoder.selectors.len() >= 15);
        assert!(decoder.multisend_selector.is_some());
    }

    #[test]
    fn test_decode_add_owner_with_threshold() {
        let decoder = create_default_decoder();

        // addOwnerWithThreshold(0x1234...5678, 2)
        // selector: 0x0d582f13
        // param1: address (padded to 32 bytes)
        // param2: uint256 = 2
        let mut calldata = vec![0x0d, 0x58, 0x2f, 0x13];
        // address param: 0x000...1234
        let mut addr = vec![0u8; 12];
        addr.extend_from_slice(&[0x00; 7]);
        addr.extend_from_slice(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78, 0x9a]);
        calldata.extend_from_slice(&addr);
        // uint256 = 2
        let mut val = vec![0u8; 31];
        val.push(2);
        calldata.extend_from_slice(&val);

        let result = decoder.decode_transaction_with_types(&calldata, None);
        assert!(result.is_ok());
        let decoded = result.unwrap();
        assert_eq!(decoded.method, "addOwnerWithThreshold");
        assert_eq!(decoded.parameters.len(), 2);
        assert_eq!(decoded.parameters[0].name, "owner");
        assert_eq!(decoded.parameters[0].param_type, "address");
        assert_eq!(decoded.parameters[1].name, "_threshold");
        assert_eq!(decoded.parameters[1].param_type, "uint256");
        assert_eq!(decoded.parameters[1].value, serde_json::Value::String("2".to_string()));
    }

    #[test]
    fn test_decode_erc20_transfer() {
        let decoder = create_default_decoder();

        // transfer(address to, uint256 value)
        // selector: 0xa9059cbb
        let mut calldata = vec![0xa9, 0x05, 0x9c, 0xbb];
        // to: 0x000...abc
        let mut addr = vec![0u8; 12];
        addr.extend_from_slice(&[0x00; 7]);
        addr.extend_from_slice(&[0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0x01, 0x23]);
        calldata.extend_from_slice(&addr);
        // value: 1000000 (0xF4240)
        let mut val = vec![0u8; 26];
        val.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x0F, 0x42, 0x40]);
        calldata.extend_from_slice(&val[..32]);

        let result = decoder.decode_transaction_with_types(&calldata, None);
        assert!(result.is_ok());
        let decoded = result.unwrap();
        assert_eq!(decoded.method, "transfer");
        assert_eq!(decoded.parameters.len(), 2);
        assert_eq!(decoded.parameters[0].name, "to");
        assert_eq!(decoded.parameters[1].name, "value");
    }

    #[test]
    fn test_decode_approve_uses_erc20_param_names() {
        // approve(address,uint256) → selector 0x095ea7b3
        // ERC20 names: (spender, value) — should win over ERC721 (to, tokenId)
        let decoder = create_default_decoder();

        let mut calldata = vec![0x09, 0x5e, 0xa7, 0xb3];
        // spender address (padded to 32 bytes)
        let mut addr = vec![0u8; 12];
        addr.extend_from_slice(&[0xAA; 20]);
        calldata.extend_from_slice(&addr);
        // value: 500
        let mut val = vec![0u8; 30];
        val.extend_from_slice(&[0x01, 0xF4]);
        calldata.extend_from_slice(&val);

        let result = decoder.decode_transaction_with_types(&calldata, None);
        assert!(result.is_ok());
        let decoded = result.unwrap();
        assert_eq!(decoded.method, "approve");
        assert_eq!(decoded.parameters.len(), 2);
        assert_eq!(decoded.parameters[0].name, "spender", "must use ERC20 param name, not ERC721 'to'");
        assert_eq!(decoded.parameters[0].param_type, "address");
        assert_eq!(decoded.parameters[1].name, "value", "must use ERC20 param name, not ERC721 'tokenId'");
        assert_eq!(decoded.parameters[1].param_type, "uint256");
    }

    #[test]
    fn test_decode_too_short_data() {
        let decoder = create_default_decoder();
        let result = decoder.decode_transaction_with_types(&[0x01, 0x02], None);
        assert!(result.is_err());
    }

    #[test]
    fn test_decode_unknown_selector() {
        let decoder = create_default_decoder();
        let calldata = vec![0xFF, 0xFE, 0xFD, 0xFC, 0x00, 0x00];
        let result = decoder.decode_transaction_with_types(&calldata, None);
        assert!(result.is_err());
    }

    #[test]
    fn test_get_data_decoded_returns_none_for_unknown() {
        let decoder = create_default_decoder();
        assert!(decoder.get_data_decoded(&[0xFF, 0xFF, 0xFF, 0xFF], None).is_none());
    }

    #[test]
    fn test_get_data_decoded_returns_some_for_known() {
        let decoder = create_default_decoder();
        // changeThreshold(uint256) → 0x694e80c3
        let mut calldata = vec![0x69, 0x4e, 0x80, 0xc3];
        let mut val = vec![0u8; 31];
        val.push(3);
        calldata.extend_from_slice(&val);

        let result = decoder.get_data_decoded(&calldata, None);
        assert!(result.is_some());
        let dd = result.unwrap();
        assert_eq!(dd.method, "changeThreshold");
        assert_eq!(dd.parameters[0].value, serde_json::Value::String("3".to_string()));
    }

    #[test]
    fn test_address_specific_override() {
        let mut decoder = create_default_decoder();

        // Add an address-specific ABI that has the same selector as a global one.
        // changeThreshold(uint256) → 0x694e80c3 is already in the global map.
        // We add an address-specific ABI with the same function but it should be preferred.
        let addr = vec![0xAB; 20];
        let custom_abi_json = r#"[
            {"type":"function","name":"changeThreshold","inputs":[{"name":"_threshold","type":"uint256"}],"outputs":[]}
        ]"#;
        let custom_abi: JsonAbi = serde_json::from_str(custom_abi_json).unwrap();
        decoder.add_address_abi(&addr, &custom_abi);

        // changeThreshold(uint256) selector
        let mut calldata = vec![0x69, 0x4e, 0x80, 0xc3];
        let mut val = vec![0u8; 31];
        val.push(5);
        calldata.extend_from_slice(&val);

        // Without address — uses global
        let result = decoder.decode_transaction_with_types(&calldata, None).unwrap();
        assert_eq!(result.method, "changeThreshold");

        // With address — uses address-specific (same method name here, but proves the lookup path)
        let result = decoder.decode_transaction_with_types(&calldata, Some(&addr)).unwrap();
        assert_eq!(result.method, "changeThreshold");
        assert_eq!(result.parameters[0].value, serde_json::Value::String("5".to_string()));

        // With unknown address — falls back to global
        let other_addr = vec![0xCD; 20];
        let result = decoder.decode_transaction_with_types(&calldata, Some(&other_addr)).unwrap();
        assert_eq!(result.method, "changeThreshold");
    }

    #[test]
    fn test_data_decoded_serializes_correctly() {
        let dd = DataDecoded {
            method: "transfer".to_string(),
            parameters: vec![
                ParameterDecoded {
                    name: "to".to_string(),
                    param_type: "address".to_string(),
                    value: serde_json::Value::String("0x1234".to_string()),
                    value_decoded: None,
                },
            ],
        };
        let json = serde_json::to_string(&dd).unwrap();
        assert!(json.contains("\"method\":\"transfer\""));
        assert!(json.contains("\"type\":\"address\""));
        // value_decoded should not appear when None
        assert!(!json.contains("valueDecoded"));
    }

    #[test]
    fn test_dyn_sol_value_to_json_types() {
        // Bool
        assert_eq!(dyn_sol_value_to_json(&DynSolValue::Bool(true)), serde_json::json!(true));

        // Uint → string
        let uint_val = DynSolValue::Uint(alloy_primitives::U256::from(42), 256);
        assert_eq!(dyn_sol_value_to_json(&uint_val), serde_json::json!("42"));

        // String
        let str_val = DynSolValue::String("hello".to_string());
        assert_eq!(dyn_sol_value_to_json(&str_val), serde_json::json!("hello"));

        // Bytes → "0x..."
        let bytes_val = DynSolValue::Bytes(vec![0xDE, 0xAD]);
        assert_eq!(dyn_sol_value_to_json(&bytes_val), serde_json::json!("0xdead"));

        // Array
        let arr_val = DynSolValue::Array(vec![
            DynSolValue::Uint(alloy_primitives::U256::from(1), 256),
            DynSolValue::Uint(alloy_primitives::U256::from(2), 256),
        ]);
        assert_eq!(dyn_sol_value_to_json(&arr_val), serde_json::json!(["1", "2"]));
    }
}
