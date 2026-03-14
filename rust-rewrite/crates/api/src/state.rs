use std::sync::Arc;

use metrics_exporter_prometheus::PrometheusHandle;
use sqlx::PgPool;

use common::events::EventPublisher;
use common::tx_decoder::TxDecoder;
use common::view_cache::ViewCache;
use common::AppConfig;
use indexer::provider::RpcClient;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<PgPool>,
    pub config: Arc<AppConfig>,
    pub decoder: Arc<TxDecoder>,
    pub event_publisher: Arc<EventPublisher>,
    pub view_cache: Option<Arc<ViewCache>>,
    pub metrics_handle: PrometheusHandle,
    /// RPC client for on-chain queries (ERC-1271 validation, etc.).
    /// `None` when `ETHEREUM_NODE_URL` is not set.
    pub rpc: Option<Arc<RpcClient>>,
}

impl AppState {
    pub fn new(
        db: PgPool,
        config: AppConfig,
        event_publisher: EventPublisher,
        view_cache: Option<ViewCache>,
        metrics_handle: PrometheusHandle,
    ) -> Self {
        let decoder = common::tx_decoder::create_default_decoder();
        let rpc = config.ethereum_node_url.as_deref().and_then(|url| {
            if url.is_empty() {
                None
            } else {
                let urls: Vec<String> = url.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                if urls.len() > 1 {
                    Some(Arc::new(RpcClient::new_multi(urls)))
                } else {
                    Some(Arc::new(RpcClient::new(url)))
                }
            }
        });
        Self {
            db: Arc::new(db),
            config: Arc::new(config),
            decoder: Arc::new(decoder),
            event_publisher: Arc::new(event_publisher),
            view_cache: view_cache.map(Arc::new),
            metrics_handle,
            rpc,
        }
    }
}
