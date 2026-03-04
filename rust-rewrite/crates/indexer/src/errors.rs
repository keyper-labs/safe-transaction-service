use thiserror::Error;

#[derive(Error, Debug)]
pub enum IndexerError {
    #[error("RPC error: {0}")]
    Rpc(String),
    #[error("RPC transport error: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Log decoding error: {0}")]
    Decode(String),
    #[error("Database error: {0}")]
    Database(#[from] common::errors::AppError),
    #[error("Block limit reset: slow or empty scan")]
    SlowScan,
    #[error("Reorg detected at block {0}")]
    Reorg(u64),
}
