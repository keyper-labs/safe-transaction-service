use crate::errors::AppError;
use crate::models::contract::{Contract, ContractAbi};

/// Repository for `contracts_contract` table operations.
pub struct ContractRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> ContractRepo<'a> {
    /// Finds a contract by address (primary key), with its ABI joined.
    pub async fn find_by_address(
        &self,
        address: &[u8],
    ) -> Result<Option<Contract>, AppError> {
        let contract = sqlx::query_as::<_, Contract>(
            r#"
            SELECT address, name, display_name, logo,
                   contract_abi_id, trusted_for_delegate_call
            FROM contracts_contract
            WHERE address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(contract)
    }

    /// Returns a paginated list of contracts, optionally filtered and ordered.
    /// `ordering` supports: `address`, `name`, `-address`, `-name`. Default: `address`.
    pub async fn list(
        &self,
        limit: i64,
        offset: i64,
        trusted_for_delegate_call: Option<bool>,
        ordering: Option<&str>,
    ) -> Result<Vec<Contract>, AppError> {
        let order_clause = match ordering {
            Some(o) => {
                let desc = o.starts_with('-');
                let col = match o.trim_start_matches('-') {
                    "name" => "name",
                    _ => "address",
                };
                let dir = if desc { "DESC" } else { "ASC" };
                format!("ORDER BY {col} {dir}")
            }
            None => "ORDER BY address ASC".to_string(),
        };

        let contracts = if let Some(trusted) = trusted_for_delegate_call {
            let sql = format!(
                r#"
                SELECT address, name, display_name, logo,
                       contract_abi_id, trusted_for_delegate_call
                FROM contracts_contract
                WHERE trusted_for_delegate_call = $3
                {order_clause}
                LIMIT $1 OFFSET $2
                "#
            );
            sqlx::query_as::<_, Contract>(&sql)
                .bind(limit)
                .bind(offset)
                .bind(trusted)
                .fetch_all(self.pool)
                .await?
        } else {
            let sql = format!(
                r#"
                SELECT address, name, display_name, logo,
                       contract_abi_id, trusted_for_delegate_call
                FROM contracts_contract
                {order_clause}
                LIMIT $1 OFFSET $2
                "#
            );
            sqlx::query_as::<_, Contract>(&sql)
                .bind(limit)
                .bind(offset)
                .fetch_all(self.pool)
                .await?
        };

        Ok(contracts)
    }

    /// Returns total count of contracts, optionally filtered.
    pub async fn count(
        &self,
        trusted_for_delegate_call: Option<bool>,
    ) -> Result<i64, AppError> {
        let (count,): (i64,) = if let Some(trusted) = trusted_for_delegate_call {
            sqlx::query_as(
                "SELECT COUNT(*) FROM contracts_contract WHERE trusted_for_delegate_call = $1",
            )
            .bind(trusted)
            .fetch_one(self.pool)
            .await?
        } else {
            sqlx::query_as("SELECT COUNT(*) FROM contracts_contract")
                .fetch_one(self.pool)
                .await?
        };

        Ok(count)
    }
}

/// Repository for `contracts_contractabi` table operations.
pub struct ContractAbiRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> ContractAbiRepo<'a> {
    /// Finds a contract ABI by id.
    pub async fn find_by_id(
        &self,
        id: i32,
    ) -> Result<Option<ContractAbi>, AppError> {
        let abi = sqlx::query_as::<_, ContractAbi>(
            r#"
            SELECT id, abi, description, relevance, abi_hash
            FROM contracts_contractabi
            WHERE id = $1
            "#,
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?;

        Ok(abi)
    }

    /// Finds the ABI associated with a contract address.
    pub async fn find_by_contract_address(
        &self,
        address: &[u8],
    ) -> Result<Option<ContractAbi>, AppError> {
        let abi = sqlx::query_as::<_, ContractAbi>(
            r#"
            SELECT ca.id, ca.abi, ca.description, ca.relevance, ca.abi_hash
            FROM contracts_contractabi ca
            INNER JOIN contracts_contract c ON c.contract_abi_id = ca.id
            WHERE c.address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(abi)
    }

    /// Returns all ABIs ordered by relevance (lower = more relevant), then id.
    /// Used to build the decoder's selector map.
    pub async fn all_ordered_by_relevance(&self) -> Result<Vec<ContractAbi>, AppError> {
        let abis = sqlx::query_as::<_, ContractAbi>(
            r#"
            SELECT id, abi, description, relevance, abi_hash
            FROM contracts_contractabi
            ORDER BY relevance DESC, id
            "#,
        )
        .fetch_all(self.pool)
        .await?;

        Ok(abis)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn repos_are_importable() {
        let _ = std::marker::PhantomData::<super::ContractRepo<'_>>;
        let _ = std::marker::PhantomData::<super::ContractAbiRepo<'_>>;
    }
}
