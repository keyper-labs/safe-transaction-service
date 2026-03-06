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
        // Hardcoded to match docker-compose.yml (5433 = host port for Postgres)
        // Do NOT read DATABASE_URL from env — config tests mutate it in parallel.
        let config = AppConfig {
            database_url: "postgres://postgres:postgres@localhost:5433/safe_tx_test".to_string(),
            ethereum_node_url: None,
            ethereum_tracing_node_url: None,
            eth_l2_network: true,
            eth_reorg_blocks: 10,
            celery_broker_url: None,
            events_queue_url: None,
            events_queue_exchange_name: "safe-transactions".to_string(),
            redis_url: "redis://localhost:6380".to_string(),
            db_min_conns: 1,
            db_max_conns: 5,
            db_statement_timeout_ms: 60000,
            debug: false,
            tokens_logo_base_uri: "https://tokens-logo.localhost/".to_string(),
            chain_id: "1".to_string(),
            enable_analytics: false,
        };
        let result = create_pool(&config).await;
        assert!(result.is_ok());
    }
}
