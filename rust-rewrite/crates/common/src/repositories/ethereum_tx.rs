use crate::errors::AppError;
use crate::models::ethereum_tx::EthereumTx;

/// Repository for `history_ethereumtx` table lookups.
pub struct EthereumTxRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> EthereumTxRepo<'a> {
    /// Batch-loads EthereumTx rows by a list of tx hashes.
    ///
    /// Returns rows in no particular order — caller should index by `tx_hash`.
    pub async fn find_by_tx_hashes(&self, tx_hashes: &[Vec<u8>]) -> Result<Vec<EthereumTx>, AppError> {
        if tx_hashes.is_empty() {
            return Ok(vec![]);
        }

        // Build IN clause with positional params
        let placeholders: Vec<String> = (1..=tx_hashes.len())
            .map(|i| format!("${i}"))
            .collect();
        let sql = format!(
            "SELECT * FROM history_ethereumtx WHERE tx_hash IN ({})",
            placeholders.join(", ")
        );

        let mut query = sqlx::query_as::<_, EthereumTx>(&sql);
        for hash in tx_hashes {
            query = query.bind(hash);
        }

        let rows = query.fetch_all(self.pool).await?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::EthereumTxRepo<'_>>;
    }
}
