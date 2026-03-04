use serde::{Deserialize, Serialize};
use apalis::prelude::Data;

use super::indexing::WorkerState;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemoveNotTrustedTxsJob;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeleteExpiredDelegatesJob;

pub async fn remove_not_trusted_txs(
    _job: RemoveNotTrustedTxsJob,
    _state: Data<WorkerState>,
) -> Result<(), String> {
    tracing::info!("remove_not_trusted_txs: stub");
    Ok(())
}

pub async fn delete_expired_delegates(
    _job: DeleteExpiredDelegatesJob,
    _state: Data<WorkerState>,
) -> Result<(), String> {
    tracing::info!("delete_expired_delegates: stub");
    Ok(())
}
