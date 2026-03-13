use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

use crate::config::AppConfig;
use crate::errors::AppError;

pub async fn create_pool(config: &AppConfig) -> Result<PgPool, AppError> {
    let timeout = config.db_statement_timeout_ms;
    PgPoolOptions::new()
        .min_connections(config.db_min_conns)
        .max_connections(config.db_max_conns)
        .after_connect(move |conn, _meta| {
            Box::pin(async move {
                sqlx::query(&format!("SET statement_timeout = {timeout}"))
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&config.database_url)
        .await
        .map_err(AppError::Database)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires PostgreSQL — run with docker-compose up -d"]
    async fn test_create_pool() {
        // Hardcoded to match docker-compose.test.yml (5435 = host port for Postgres)
        // Do NOT read DATABASE_URL from env — config tests mutate it in parallel.
        let config = AppConfig::test_default();
        let result = create_pool(&config).await;
        assert!(result.is_ok());
    }
}
