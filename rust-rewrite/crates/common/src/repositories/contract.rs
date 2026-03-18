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

    /// Upserts a contract — inserts or updates on conflict.
    pub async fn upsert(
        &self,
        address: &[u8],
        name: &str,
        display_name: &str,
        abi_id: Option<i32>,
        trusted: bool,
    ) -> Result<(), AppError> {
        sqlx::query(
            r#"
            INSERT INTO contracts_contract (address, name, display_name, logo, contract_abi_id, trusted_for_delegate_call)
            VALUES ($1, $2, $3, '', $4, $5)
            ON CONFLICT (address) DO UPDATE SET
                name = EXCLUDED.name,
                display_name = EXCLUDED.display_name,
                contract_abi_id = EXCLUDED.contract_abi_id,
                trusted_for_delegate_call = EXCLUDED.trusted_for_delegate_call
            "#,
        )
        .bind(address)
        .bind(name)
        .bind(display_name)
        .bind(abi_id)
        .bind(trusted)
        .execute(self.pool)
        .await?;

        Ok(())
    }

    /// Updates a contract's fields dynamically — only SET fields that are Some.
    pub async fn update(
        &self,
        address: &[u8],
        name: Option<&str>,
        display_name: Option<&str>,
        abi_id: Option<Option<i32>>,
        trusted: Option<bool>,
    ) -> Result<u64, AppError> {
        let mut sets = Vec::new();
        let mut idx = 2u32; // $1 = address

        if name.is_some() {
            sets.push(format!("name = ${idx}"));
            idx += 1;
        }
        if display_name.is_some() {
            sets.push(format!("display_name = ${idx}"));
            idx += 1;
        }
        if abi_id.is_some() {
            sets.push(format!("contract_abi_id = ${idx}"));
            idx += 1;
        }
        if trusted.is_some() {
            sets.push(format!("trusted_for_delegate_call = ${idx}"));
            // idx += 1; // last field
        }

        if sets.is_empty() {
            return Ok(0);
        }

        let sql = format!(
            "UPDATE contracts_contract SET {} WHERE address = $1",
            sets.join(", ")
        );

        let mut query = sqlx::query(&sql).bind(address);
        if let Some(v) = name {
            query = query.bind(v);
        }
        if let Some(v) = display_name {
            query = query.bind(v);
        }
        if let Some(v) = abi_id {
            query = query.bind(v);
        }
        if let Some(v) = trusted {
            query = query.bind(v);
        }

        let result = query.execute(self.pool).await?;
        Ok(result.rows_affected())
    }

    /// Deletes a contract by address. Returns number of rows affected.
    pub async fn delete(&self, address: &[u8]) -> Result<u64, AppError> {
        let result = sqlx::query("DELETE FROM contracts_contract WHERE address = $1")
            .bind(address)
            .execute(self.pool)
            .await?;

        Ok(result.rows_affected())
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

    /// Inserts a new contract ABI. Returns the auto-generated id.
    pub async fn insert(
        &self,
        description: &str,
        relevance: i16,
        abi_json: &serde_json::Value,
    ) -> Result<i32, AppError> {
        let id: i32 = sqlx::query_scalar(
            r#"
            INSERT INTO contracts_contractabi (description, relevance, abi)
            VALUES ($1, $2, $3)
            RETURNING id
            "#,
        )
        .bind(description)
        .bind(relevance)
        .bind(abi_json)
        .fetch_one(self.pool)
        .await?;

        Ok(id)
    }

    /// Updates an ABI's fields dynamically — only SET fields that are Some.
    pub async fn update(
        &self,
        id: i32,
        description: Option<&str>,
        relevance: Option<i16>,
        abi_json: Option<&serde_json::Value>,
    ) -> Result<u64, AppError> {
        let mut sets = Vec::new();
        let mut idx = 2u32; // $1 = id

        if description.is_some() {
            sets.push(format!("description = ${idx}"));
            idx += 1;
        }
        if relevance.is_some() {
            sets.push(format!("relevance = ${idx}"));
            idx += 1;
        }
        if abi_json.is_some() {
            sets.push(format!("abi = ${idx}"));
            // idx += 1; // last field
        }

        if sets.is_empty() {
            return Ok(0);
        }

        let sql = format!(
            "UPDATE contracts_contractabi SET {} WHERE id = $1",
            sets.join(", ")
        );

        let mut query = sqlx::query(&sql).bind(id);
        if let Some(v) = description {
            query = query.bind(v);
        }
        if let Some(v) = relevance {
            query = query.bind(v);
        }
        if let Some(v) = abi_json {
            query = query.bind(v);
        }

        let result = query.execute(self.pool).await?;
        Ok(result.rows_affected())
    }

    /// Deletes a contract ABI by id. Returns number of rows affected.
    pub async fn delete(&self, id: i32) -> Result<u64, AppError> {
        let result = sqlx::query("DELETE FROM contracts_contractabi WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;

        Ok(result.rows_affected())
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
