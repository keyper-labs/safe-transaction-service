#[derive(Debug, thiserror::Error)]
pub enum SafeProtocolError {
    #[error("Invalid Safe version: {0}")]
    VersionParse(String),
    #[error("Owner cannot be removed: {0}")]
    OwnerCannotBeRemoved(String),
    #[error("Module cannot be disabled: {0}")]
    ModuleCannotBeDisabled(String),
    #[error("Invalid signature: {0}")]
    InvalidSignature(String),
    #[error("Signature recovery failed")]
    RecoveryFailed,
    #[error("Invalid byte length: expected {expected}, got {got}")]
    InvalidLength { expected: usize, got: usize },
}
