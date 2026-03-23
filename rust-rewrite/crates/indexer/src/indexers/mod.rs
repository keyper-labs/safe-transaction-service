pub mod erc20;
pub mod events;
pub mod internal_tx;
pub mod proxy_factory;
pub mod safe_events;

use crate::errors::IndexerError;

/// Core trait that every blockchain indexer implements.
///
/// Rust 1.75+ supports `async fn` in traits without the `async-trait` crate,
/// and the workspace `rust-version = "1.87"` means we can use it directly.
#[allow(async_fn_in_trait)] // trait is internal, Send bound not needed
pub trait EthereumIndexer {
    type Element: Send;

    /// Human-readable name used in logs and metrics.
    fn name(&self) -> &str;

    /// Scan `from_block..=to_block` for relevant elements at the given
    /// contract `addresses` and return them.
    async fn find_relevant_elements(
        &self,
        addresses: &[alloy_primitives::Address],
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<Self::Element>, IndexerError>;

    /// Persist / act on the elements returned by `find_relevant_elements`.
    /// Returns the number of elements successfully processed.
    async fn process_elements(
        &self,
        elements: Vec<Self::Element>,
    ) -> Result<usize, IndexerError>;
}
