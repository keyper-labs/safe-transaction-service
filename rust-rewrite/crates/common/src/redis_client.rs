use redis::aio::ConnectionManager;
use redis::Client;

use crate::config::AppConfig;
use crate::errors::AppError;

pub async fn create_redis(config: &AppConfig) -> Result<ConnectionManager, AppError> {
    let client = Client::open(config.redis_url.as_str()).map_err(AppError::Redis)?;
    ConnectionManager::new(client)
        .await
        .map_err(AppError::Redis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore] // Requires a running Redis instance
    async fn test_create_redis() {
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
        let result = create_redis(&config).await;
        assert!(result.is_ok());
    }
}
