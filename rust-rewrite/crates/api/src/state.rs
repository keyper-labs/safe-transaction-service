use std::sync::Arc;

use metrics_exporter_prometheus::PrometheusHandle;
use sqlx::PgPool;

use common::events::EventPublisher;
use common::tx_decoder::TxDecoder;
use common::view_cache::ViewCache;
use common::AppConfig;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<PgPool>,
    pub config: Arc<AppConfig>,
    pub decoder: Arc<TxDecoder>,
    pub event_publisher: Arc<EventPublisher>,
    pub view_cache: Option<Arc<ViewCache>>,
    pub metrics_handle: PrometheusHandle,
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
        Self {
            db: Arc::new(db),
            config: Arc::new(config),
            decoder: Arc::new(decoder),
            event_publisher: Arc::new(event_publisher),
            view_cache: view_cache.map(Arc::new),
            metrics_handle,
        }
    }
}
