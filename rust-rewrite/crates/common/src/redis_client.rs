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
    #[ignore = "requires Redis — run with docker-compose up -d"]
    async fn test_create_redis() {
        let redis_url = std::env::var("REDIS_URL")
            .unwrap_or_else(|_| "redis://localhost:6380".to_string());
        let config = AppConfig {
            redis_url,
            ..AppConfig::test_default()
        };
        let result = create_redis(&config).await;
        assert!(result.is_ok());
    }
}
