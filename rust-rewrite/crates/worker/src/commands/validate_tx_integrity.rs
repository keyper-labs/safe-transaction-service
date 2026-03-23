//! Equivalent of Django's `manage.py validate_tx_integrity`.
//!
//! Validates pending (unexecuted) `MultisigTransaction` records:
//! 1. Recalculates `safe_tx_hash` using EIP-712 and compares with stored hash
//! 2. Validates each `MultisigConfirmation` signature matches its claimed owner

use std::str::FromStr;

use anyhow::Context;
use sqlx::PgPool;

use alloy_primitives::{Address, Bytes, B256, U256};
use safe_protocol::safe_tx::SafeTx;
use safe_protocol::signatures::SafeSignature;
use safe_protocol::version::SafeVersion;

/// A pending MultisigTransaction joined with its Safe's master copy version.
#[derive(Debug, sqlx::FromRow)]
struct PendingTx {
    safe_tx_hash: Vec<u8>,
    safe: Vec<u8>,
    to: Option<Vec<u8>>,
    value: bigdecimal::BigDecimal,
    data: Option<Vec<u8>>,
    operation: i16,
    safe_tx_gas: bigdecimal::BigDecimal,
    base_gas: bigdecimal::BigDecimal,
    gas_price: bigdecimal::BigDecimal,
    gas_token: Option<Vec<u8>>,
    refund_receiver: Option<Vec<u8>>,
    nonce: bigdecimal::BigDecimal,
    signatures: Option<Vec<u8>>,
    /// Master copy version from SafeLastStatus → SafeMasterCopy lookup
    version: Option<String>,
}

/// A confirmation for a pending transaction.
#[allow(dead_code)] // fields populated by sqlx::FromRow
#[derive(Debug, sqlx::FromRow)]
struct Confirmation {
    owner: Vec<u8>,
    signature: Option<Vec<u8>>,
    signature_type: i16,
}

pub async fn run(pool: &PgPool, chain_id: u64) -> anyhow::Result<()> {
    // Query pending (unexecuted) multisig transactions with their Safe's version
    let pending: Vec<PendingTx> = sqlx::query_as(
        "SELECT \
            mt.safe_tx_hash, mt.safe, mt.\"to\", mt.value, mt.data, \
            mt.operation, mt.safe_tx_gas, mt.base_gas, mt.gas_price, \
            mt.gas_token, mt.refund_receiver, mt.nonce, mt.signatures, \
            smc.version \
         FROM history_multisigtransaction mt \
         JOIN history_safelaststatus sls ON sls.address = mt.safe \
         LEFT JOIN history_safemastercopy smc ON smc.address = sls.master_copy \
         WHERE mt.ethereum_tx_id IS NULL \
           AND mt.nonce >= sls.nonce::numeric \
         ORDER BY mt.safe, mt.nonce",
    )
    .fetch_all(pool)
    .await
    .context("failed to query pending transactions")?;

    if pending.is_empty() {
        tracing::info!("no pending multisig transactions to validate");
        return Ok(());
    }

    tracing::info!(count = pending.len(), "validating pending multisig transactions");

    let mut hash_mismatches = 0u64;
    let mut sig_invalid = 0u64;
    let mut sig_checked = 0u64;

    for tx in &pending {
        let stored_hash = hex::encode(&tx.safe_tx_hash);

        // Determine Safe version (default to 1.3.0 if unknown)
        let version = tx
            .version
            .as_deref()
            .and_then(|v| SafeVersion::from_str(v).ok())
            .unwrap_or(SafeVersion::V1_3_0);

        // Build SafeTx and compute expected hash
        let safe_tx = SafeTx {
            safe: addr_from_bytes(&tx.safe),
            to: tx.to.as_deref().map(addr_from_bytes).unwrap_or(Address::ZERO),
            value: bd_to_u256(&tx.value),
            data: tx.data.as_deref().map(Bytes::copy_from_slice).unwrap_or_default(),
            operation: tx.operation as u8,
            safe_tx_gas: bd_to_u256(&tx.safe_tx_gas),
            base_gas: bd_to_u256(&tx.base_gas),
            gas_price: bd_to_u256(&tx.gas_price),
            gas_token: tx.gas_token.as_deref().map(addr_from_bytes).unwrap_or(Address::ZERO),
            refund_receiver: tx.refund_receiver.as_deref().map(addr_from_bytes).unwrap_or(Address::ZERO),
            nonce: bd_to_u256(&tx.nonce),
        };

        let computed_hash = safe_tx.safe_tx_hash(chain_id, &version);

        // Compare
        if computed_hash.as_slice() != tx.safe_tx_hash.as_slice() {
            hash_mismatches += 1;
            tracing::warn!(
                safe_tx_hash = %stored_hash,
                computed = %hex::encode(computed_hash.as_slice()),
                safe = %hex::encode(&tx.safe),
                nonce = %tx.nonce,
                "HASH MISMATCH: stored safe_tx_hash does not match computed value"
            );
        }

        // Check that unexecuted txs should NOT have the `signatures` field populated
        // (confirmations are stored separately in history_multisigconfirmation)
        if tx.signatures.is_some() {
            tracing::warn!(
                safe_tx_hash = %stored_hash,
                "unexecuted transaction has signatures field populated"
            );
        }

        // Validate each confirmation's signature
        let confirmations: Vec<Confirmation> = sqlx::query_as(
            "SELECT owner, signature, signature_type \
             FROM history_multisigconfirmation \
             WHERE multisig_transaction_hash = $1",
        )
        .bind(&tx.safe_tx_hash)
        .fetch_all(pool)
        .await?;

        let hash_b256 = B256::from_slice(&tx.safe_tx_hash);

        for conf in &confirmations {
            sig_checked += 1;

            let Some(ref sig_bytes) = conf.signature else {
                // No signature data (e.g. approved hash type) — skip validation
                continue;
            };

            // Try to parse and recover the signer
            match SafeSignature::parse_signatures(sig_bytes, hash_b256) {
                Ok(parsed) => {
                    if let Some(first) = parsed.first() {
                        if first.owner.as_slice() != conf.owner.as_slice() {
                            sig_invalid += 1;
                            tracing::warn!(
                                safe_tx_hash = %stored_hash,
                                claimed_owner = %hex::encode(&conf.owner),
                                recovered_owner = %hex::encode(first.owner.as_slice()),
                                "INVALID SIGNATURE: recovered owner does not match claimed owner"
                            );
                        }
                    }
                }
                Err(e) => {
                    // Signature parse failure — not necessarily invalid, could be
                    // a contract signature that requires on-chain validation
                    tracing::debug!(
                        safe_tx_hash = %stored_hash,
                        owner = %hex::encode(&conf.owner),
                        error = %e,
                        "could not parse/recover signature (may be contract signature)"
                    );
                }
            }
        }
    }

    // Summary
    tracing::info!(
        total_txs = pending.len(),
        hash_mismatches,
        signatures_checked = sig_checked,
        signatures_invalid = sig_invalid,
        "validate-tx-integrity: complete"
    );

    if hash_mismatches > 0 || sig_invalid > 0 {
        tracing::warn!(
            hash_mismatches,
            sig_invalid,
            "INTEGRITY ISSUES FOUND"
        );
    }

    Ok(())
}

/// Convert a 20-byte slice to an alloy Address.
fn addr_from_bytes(bytes: &[u8]) -> Address {
    if bytes.len() == 20 {
        Address::from_slice(bytes)
    } else {
        Address::ZERO
    }
}

/// Convert a BigDecimal to alloy U256.
/// Safe transaction gas fields and values fit in U256.
fn bd_to_u256(bd: &bigdecimal::BigDecimal) -> U256 {
    let s = bd.to_string();
    // Handle negative or zero
    if s.starts_with('-') || s == "0" {
        return U256::ZERO;
    }
    // Remove any decimal point (BigDecimal may include .0)
    let int_str = s.split('.').next().unwrap_or("0");
    U256::from_str_radix(int_str, 10).unwrap_or(U256::ZERO)
}
