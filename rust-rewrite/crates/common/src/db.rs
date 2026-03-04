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
    #[ignore] // Requires a running PostgreSQL instance
    async fn test_create_pool() {
        let config = AppConfig {
            database_url: "postgres://localhost/test".to_string(),
            ethereum_node_url: None,
            ethereum_tracing_node_url: None,
            eth_l2_network: true,
            eth_reorg_blocks: 10,
            celery_broker_url: None,
            events_queue_url: None,
            events_queue_exchange_name: "safe-transactions".to_string(),
            redis_url: "redis://localhost:6379".to_string(),
            db_min_conns: 1,
            db_max_conns: 5,
            db_statement_timeout_ms: 60000,
            debug: false,
        };
        let result = create_pool(&config).await;
        assert!(result.is_ok());
    }
}
