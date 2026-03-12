use chrono::{DateTime, Utc};

use crate::errors::AppError;
use crate::models::safe_contract::SafeContract;

/// Repository for `history_safecontract` table operations.
pub struct SafeContractRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

/// Creation info for a Safe contract, joining SafeContract with its deployment EthereumTx.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeCreationInfo {
    pub created: DateTime<Utc>,
    pub creator: Option<Vec<u8>>,        // 20 bytes (_from of ethereum_tx), nullable
    pub transaction_hash: Vec<u8>,       // 32 bytes (ethereum_tx_id)
    pub factory_address: Option<Vec<u8>>, // 20 bytes
    pub master_copy: Option<Vec<u8>>,    // 20 bytes (singleton from ProxyCreation event)
    pub setup_data: Option<Vec<u8>>,     // raw initializer bytes from deployment tx
    pub salt_nonce: Option<sqlx::types::BigDecimal>, // saltNonce from createProxyWithNonce
}

impl<'a> SafeContractRepo<'a> {
    /// Finds a SafeContract by its address (primary key).
    pub async fn find_by_address(
        &self,
        address: &[u8],
    ) -> Result<Option<SafeContract>, AppError> {
        let contract = sqlx::query_as::<_, SafeContract>(
            r#"
            SELECT address, ethereum_tx_id, created, modified, banned
            FROM history_safecontract
            WHERE address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(contract)
    }

    /// Returns creation info for a Safe, joining with the deployment transaction.
    ///
    /// The creator is the `_from` field of the deploying EthereumTx.
    /// Factory address is not directly stored in SafeContract, so it is returned as None.
    pub async fn creation_info(
        &self,
        address: &[u8],
    ) -> Result<Option<SafeCreationInfo>, AppError> {
        let info = sqlx::query_as::<_, SafeCreationInfo>(
            r#"
            SELECT
                COALESCE(eb.timestamp, sc.created) AS created,
                et._from AS creator,
                sc.ethereum_tx_id AS transaction_hash,
                sc.factory_address,
                sc.master_copy,
                sc.setup_data,
                sc.salt_nonce
            FROM history_safecontract sc
            LEFT JOIN history_ethereumtx et ON et.tx_hash = sc.ethereum_tx_id
            LEFT JOIN history_ethereumblock eb ON eb.number = et.block_id
            WHERE sc.address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::SafeContractRepo<'_>>;
    }

    #[test]
    fn test_creation_info_struct() {
        let info = super::SafeCreationInfo {
            created: chrono::Utc::now(),
            creator: Some(vec![0u8; 20]),
            transaction_hash: vec![1u8; 32],
            factory_address: None,
            master_copy: None,
            setup_data: None,
            salt_nonce: None,
        };
        assert_eq!(info.transaction_hash.len(), 32);
        assert!(info.factory_address.is_none());
    }
}
