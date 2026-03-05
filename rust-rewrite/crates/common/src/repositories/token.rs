use crate::errors::AppError;
use crate::models::token::Token;

/// Repository for `tokens_token` table operations.
pub struct TokenRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> TokenRepo<'a> {
    /// Finds a token by its address (primary key).
    pub async fn find_by_address(
        &self,
        address: &[u8],
    ) -> Result<Option<Token>, AppError> {
        let token = sqlx::query_as::<_, Token>(
            r#"
            SELECT address, name, symbol, decimals, logo_uri, trusted, spam
            FROM tokens_token
            WHERE address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(token)
    }

    /// Upserts a token — inserts or updates on conflict.
    pub async fn upsert(
        &self,
        address: &[u8],
        name: &str,
        symbol: &str,
        decimals: Option<i32>,
        logo_uri: Option<&str>,
    ) -> Result<Token, AppError> {
        let token = sqlx::query_as::<_, Token>(
            r#"
            INSERT INTO tokens_token (address, name, symbol, decimals, logo_uri)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (address) DO UPDATE SET
                name = EXCLUDED.name,
                symbol = EXCLUDED.symbol,
                decimals = EXCLUDED.decimals,
                logo_uri = EXCLUDED.logo_uri
            RETURNING address, name, symbol, decimals, logo_uri, trusted, spam
            "#,
        )
        .bind(address)
        .bind(name)
        .bind(symbol)
        .bind(decimals)
        .bind(logo_uri)
        .fetch_one(self.pool)
        .await?;

        Ok(token)
    }

    /// Returns a paginated list of tokens.
    pub async fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Token>, AppError> {
        let tokens = sqlx::query_as::<_, Token>(
            r#"
            SELECT address, name, symbol, decimals, logo_uri, trusted, spam
            FROM tokens_token
            ORDER BY address
            LIMIT $1 OFFSET $2
            "#,
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;

        Ok(tokens)
    }

    /// Returns total count of tokens.
    pub async fn count(&self) -> Result<i64, AppError> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM tokens_token",
        )
        .fetch_one(self.pool)
        .await?;

        Ok(count)
    }

    /// Finds multiple tokens by their addresses.
    pub async fn find_by_addresses(
        &self,
        addresses: &[Vec<u8>],
    ) -> Result<Vec<Token>, AppError> {
        if addresses.is_empty() {
            return Ok(vec![]);
        }

        let tokens = sqlx::query_as::<_, Token>(
            r#"
            SELECT address, name, symbol, decimals, logo_uri, trusted, spam
            FROM tokens_token
            WHERE address = ANY($1::bytea[])
            "#,
        )
        .bind(addresses)
        .fetch_all(self.pool)
        .await?;

        Ok(tokens)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::TokenRepo<'_>>;
    }
}
