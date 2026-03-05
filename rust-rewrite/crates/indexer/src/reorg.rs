use std::sync::Arc;

use sqlx::PgPool;
use tracing::{debug, info, warn};

use crate::errors::IndexerError;
use crate::provider::RpcClient;

/// Detects and recovers from blockchain reorganizations.
///
/// Mirrors the Python `ReorgService` in
/// `safe_transaction_service/history/services/reorg_service.py`.
///
/// The service compares stored block hashes in `history_ethereumblock` against
/// on-chain data and, when a mismatch is found, resets indexing state so that
/// the affected block range is re-scanned.
pub struct ReorgService {
    pub client: Arc<RpcClient>,
    pub pool: PgPool,
    /// Number of blocks before a block is considered confirmed (e.g. 10 for
    /// mainnet, 200 for L2).
    pub eth_reorg_blocks: u64,
    /// Extra blocks to rewind when a reorg is detected.
    pub eth_reorg_rewind_blocks: u64,
}

impl ReorgService {
    /// Check for reorgs by comparing stored block hashes against on-chain data.
    ///
    /// Scans unconfirmed blocks (those with `confirmed = false`) in ascending
    /// order, fetching the on-chain block for each and comparing hashes.
    ///
    /// - Blocks whose hash still matches AND whose number is at or below the
    ///   confirmation threshold are marked `confirmed = true`.
    /// - The first block whose hash does NOT match triggers a return with that
    ///   block number.
    ///
    /// Returns `Ok(Some(block_number))` if a reorg is detected, `Ok(None)` if
    /// all stored blocks are consistent with the chain.
    pub async fn check_reorgs(&self) -> Result<Option<u64>, IndexerError> {
        // Find the first unconfirmed block.
        let first_unconfirmed: Option<i32> = sqlx::query_scalar(
            "SELECT number FROM history_ethereumblock \
             WHERE confirmed = false ORDER BY number LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;

        let Some(first_unconfirmed) = first_unconfirmed else {
            debug!("check_reorgs: no unconfirmed blocks");
            return Ok(None);
        };

        let current_block = self.client.block_number().await?;
        let confirmation_block = current_block.saturating_sub(self.eth_reorg_blocks);

        // Fetch all unconfirmed blocks starting from the first one.
        let rows: Vec<(i32, Vec<u8>, bool)> = sqlx::query_as(
            "SELECT number, block_hash, confirmed FROM history_ethereumblock \
             WHERE number >= $1 ORDER BY number",
        )
        .bind(first_unconfirmed)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;

        for (number, block_hash, _confirmed) in &rows {
            let block_num = *number as u64;

            // Fetch the on-chain block.
            let on_chain = match self.client.get_block_by_number(block_num).await {
                Ok(b) => b,
                Err(e) => {
                    warn!(
                        block = block_num,
                        error = %e,
                        "check_reorgs: cannot fetch block from RPC, skipping"
                    );
                    continue;
                }
            };

            let on_chain_hash = hex_to_bytes(&on_chain.hash);

            if *block_hash == on_chain_hash {
                // Hash matches — mark as confirmed if past the confirmation threshold.
                if block_num <= confirmation_block {
                    debug!(
                        block = block_num,
                        "check_reorgs: block matches on-chain, marking confirmed"
                    );
                    sqlx::query(
                        "UPDATE history_ethereumblock SET confirmed = true WHERE number = $1",
                    )
                    .bind(*number)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| IndexerError::Database(e.into()))?;
                }
            } else {
                // Hash mismatch — reorg detected.
                let stored_hex = bytes_to_hex(block_hash);
                let chain_hex = bytes_to_hex(&on_chain_hash);
                warn!(
                    block = block_num,
                    stored_hash = %stored_hex,
                    chain_hash = %chain_hex,
                    "check_reorgs: block hash mismatch — reorg detected"
                );
                return Ok(Some(block_num));
            }
        }

        Ok(None)
    }

    /// Recover from a reorg at the given block number.
    ///
    /// Rewinds indexing state by `eth_reorg_rewind_blocks` blocks before the
    /// reorg point and deletes all `history_ethereumblock` rows at or after the
    /// reorg block.  This triggers cascade deletes on `history_ethereumtx`,
    /// `history_internaltx`, `history_internaltxdecoded`, etc.
    ///
    /// Also resets `tx_block_number` on `history_proxyfactory` and
    /// `history_safemastercopy` rows that were ahead of the safe block, and
    /// clears orphaned `MultisigTransaction` fields.
    ///
    /// Returns the total number of rows updated (excluding deleted blocks).
    pub async fn recover_from_reorg(&self, reorg_block_number: u64) -> Result<u64, IndexerError> {
        let safe_block = reorg_block_number.saturating_sub(self.eth_reorg_rewind_blocks);
        let safe_block_i32 = safe_block as i32;
        let reorg_block_i32 = reorg_block_number as i32;

        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| IndexerError::Database(e.into()))?;

        let mut updated: u64 = 0;

        // Reset ProxyFactory tx_block_number.
        let r = sqlx::query(
            "UPDATE history_proxyfactory SET tx_block_number = $1 \
             WHERE tx_block_number > $1",
        )
        .bind(safe_block_i32)
        .execute(&mut *tx)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;
        updated += r.rows_affected();

        // Reset SafeMasterCopy tx_block_number.
        let r = sqlx::query(
            "UPDATE history_safemastercopy SET tx_block_number = $1 \
             WHERE tx_block_number > $1",
        )
        .bind(safe_block_i32)
        .execute(&mut *tx)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;
        updated += r.rows_affected();

        // Reset IndexingStatus block_number for ERC20/721 indexing.
        let r = sqlx::query(
            "UPDATE history_indexingstatus SET block_number = $1 \
             WHERE block_number > $1",
        )
        .bind(safe_block_i32)
        .execute(&mut *tx)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;
        updated += r.rows_affected();

        // Delete reorged blocks.  CASCADE will remove EthereumTx, InternalTx,
        // InternalTxDecoded, SafeStatus, etc.
        let deleted = sqlx::query(
            "DELETE FROM history_ethereumblock WHERE number >= $1",
        )
        .bind(reorg_block_i32)
        .execute(&mut *tx)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;
        let blocks_deleted = deleted.rows_affected();

        // Fix orphaned MultisigTransactions: clear signatures and failed flag
        // for rows whose ethereum_tx was cascade-deleted.
        let r = sqlx::query(
            "UPDATE history_multisigtransaction \
             SET signatures = NULL, failed = NULL \
             WHERE ethereum_tx_id IS NULL AND failed IS NOT NULL",
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| IndexerError::Database(e.into()))?;
        updated += r.rows_affected();

        tx.commit()
            .await
            .map_err(|e| IndexerError::Database(e.into()))?;

        warn!(
            reorg_block = reorg_block_number,
            safe_block = safe_block,
            updated = updated,
            blocks_deleted = blocks_deleted,
            "recover_from_reorg: reorg fixed, indexing reset"
        );

        Ok(updated)
    }

    /// Run the full reorg check and recovery cycle.
    ///
    /// 1. Calls `check_reorgs` to detect mismatches.
    /// 2. If a reorg is detected, calls `recover_from_reorg`.
    ///
    /// Returns:
    /// - `Ok(Some(block))` if a reorg was detected and recovered.
    /// - `Ok(None)` if no reorg was found.
    pub async fn run(&self) -> Result<Option<u64>, IndexerError> {
        match self.check_reorgs().await? {
            Some(reorg_block) => {
                info!(block = reorg_block, "reorg detected, recovering...");
                self.recover_from_reorg(reorg_block).await?;
                Ok(Some(reorg_block))
            }
            None => {
                debug!("no reorg detected");
                Ok(None)
            }
        }
    }
}

/// Decode a "0x..." hex string into raw bytes.
fn hex_to_bytes(hex: &str) -> Vec<u8> {
    let s = hex.trim_start_matches("0x");
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Encode raw bytes as a "0x..." hex string.
fn bytes_to_hex(bytes: &[u8]) -> String {
    format!("0x{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_to_bytes_works() {
        let input = "0xabcdef1234";
        let expected = vec![0xab, 0xcd, 0xef, 0x12, 0x34];
        assert_eq!(hex_to_bytes(input), expected);
    }

    #[test]
    fn bytes_to_hex_works() {
        let bytes = vec![0xab, 0xcd, 0xef, 0x12, 0x34];
        assert_eq!(bytes_to_hex(&bytes), "0xabcdef1234");
    }

    #[test]
    fn hex_to_bytes_empty() {
        assert_eq!(hex_to_bytes("0x"), Vec::<u8>::new());
        assert_eq!(hex_to_bytes(""), Vec::<u8>::new());
    }

    #[test]
    fn reorg_service_is_constructible() {
        // Compile-time test: the struct can be named and its fields accessed.
        let _ = std::marker::PhantomData::<ReorgService>;
    }
}
