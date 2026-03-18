//! Equivalent of Django's `manage.py bind_confirmations`.
//!
//! Links orphaned `MultisigConfirmation` records (where `multisig_transaction_id`
//! is NULL) to their parent `MultisigTransaction` by matching
//! `multisig_transaction_hash = safe_tx_hash`.

use anyhow::Context;
use sqlx::PgPool;

pub async fn run(pool: &PgPool) -> anyhow::Result<()> {
    let result = sqlx::query(
        "UPDATE history_multisigconfirmation mc \
         SET multisig_transaction_id = mt.safe_tx_hash \
         FROM history_multisigtransaction mt \
         WHERE mc.multisig_transaction_hash = mt.safe_tx_hash \
           AND mc.multisig_transaction_id IS NULL",
    )
    .execute(pool)
    .await
    .context("failed to bind confirmations")?;

    let bound = result.rows_affected();
    if bound > 0 {
        tracing::info!(bound, "bound orphaned confirmations to their transactions");
    } else {
        tracing::info!("no orphaned confirmations found");
    }

    Ok(())
}
