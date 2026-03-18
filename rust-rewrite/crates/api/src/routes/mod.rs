pub mod about;
pub mod account_abstraction;
pub mod admin;
pub mod contracts;
pub mod health;
pub mod multisig_txs;
pub mod owners;
pub mod safe_messages;
pub mod safes;
pub mod tokens;
pub mod transactions;
pub mod v2;
pub mod v2_delegates;
pub mod v2_transactions;

use axum::middleware as axum_mw;
use axum::routing::{delete, get, post};
use axum::Router;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::openapi::ApiDoc;
use crate::state::AppState;

pub fn v2_router() -> Router<AppState> {
    Router::new()
        // V2 about endpoints (alias to v1 handlers — same response format)
        .route("/about", get(about::about))
        .route("/about/indexing", get(about::indexing_status))
        .route("/about/singletons", get(about::singletons))
        .route("/about/ethereum-rpc", get(about::ethereum_rpc))
        .route(
            "/about/ethereum-tracing-rpc",
            get(about::ethereum_tracing_rpc),
        )
        .route("/about/deployments", get(about::deployments))
        .route(
            "/owners/{address}/safes",
            get(v2::safes_by_owner_v2),
        )
        .route(
            "/modules/{address}/safes",
            get(v2::safes_by_module_v2),
        )
        .route(
            "/safes/{address}/balances",
            get(v2::safe_balances_v2),
        )
        // V2 delegates
        .route(
            "/delegates",
            get(v2_delegates::list_delegates).post(v2_delegates::create_delegate),
        )
        .route(
            "/delegates/{delegate_address}",
            delete(v2_delegates::delete_delegate),
        )
        // V2 multisig transactions
        .route(
            "/safes/{address}/multisig-transactions",
            get(v2_transactions::list_multisig_txs_v2),
        )
        .route(
            "/multisig-transactions/{safe_tx_hash}",
            get(v2_transactions::get_multisig_tx_v2)
                .delete(v2_transactions::delete_multisig_tx_v2),
        )
        // V2 all transactions
        .route(
            "/safes/{address}/all-transactions",
            get(v2_transactions::all_transactions_v2),
        )
}

pub fn v1_router() -> Router<AppState> {
    Router::new()
        .route("/about", get(about::about))
        .route("/about/indexing", get(about::indexing_status))
        .route("/about/singletons", get(about::singletons))
        .route("/about/ethereum-rpc", get(about::ethereum_rpc))
        .route("/about/ethereum-tracing-rpc", get(about::ethereum_tracing_rpc))
        .route("/about/deployments", get(about::deployments))
        .route(
            "/owners/{address}/safes",
            get(owners::safes_by_owner),
        )
        .route(
            "/modules/{address}/safes",
            get(owners::safes_by_module),
        )
        .route(
            "/delegates",
            get(owners::list_delegates).post(owners::create_delegate),
        )
        .route(
            "/delegates/{delegate_address}",
            delete(owners::delete_delegate),
        )
        // Single transfer lookup
        .route(
            "/transfer/{transfer_id}",
            get(transactions::get_transfer),
        )
        // Single module transaction lookup
        .route(
            "/module-transaction/{module_transaction_id}",
            get(transactions::get_module_tx),
        )
        // Safe info and creation
        // Per-safe delegate deletion
        .route(
            "/safes/{address}/delegates/{delegate_address}",
            delete(owners::delete_safe_delegate),
        )
        .route(
            "/safes/{address}/export",
            get(safes::safe_export),
        )
        .route(
            "/safes/{address}",
            get(safes::safe_info),
        )
        .route(
            "/safes/{address}/creation",
            get(safes::safe_creation),
        )
        // Multisig transactions
        .route(
            "/safes/{address}/multisig-transactions/estimations",
            post(multisig_txs::estimate_multisig_tx),
        )
        .route(
            "/safes/{address}/multisig-transactions",
            get(multisig_txs::list_multisig_txs).post(multisig_txs::propose_multisig_tx),
        )
        .route(
            "/multisig-transactions/{safe_tx_hash}",
            get(multisig_txs::get_multisig_tx).delete(multisig_txs::delete_multisig_tx),
        )
        .route(
            "/multisig-transactions/{safe_tx_hash}/confirmations",
            get(multisig_txs::list_confirmations).post(multisig_txs::add_confirmation),
        )
        // Transfers
        .route(
            "/safes/{address}/transfers",
            get(transactions::list_transfers),
        )
        .route(
            "/safes/{address}/incoming-transfers",
            get(transactions::list_incoming_transfers),
        )
        // All transactions (combined view)
        .route(
            "/safes/{address}/all-transactions",
            get(transactions::all_transactions),
        )
        // Module transactions
        .route(
            "/safes/{address}/module-transactions",
            get(transactions::list_module_txs),
        )
        // Safe messages
        .route(
            "/safes/{address}/messages",
            get(safe_messages::list_messages).post(safe_messages::create_message),
        )
        .route(
            "/messages/{message_hash}",
            get(safe_messages::get_message),
        )
        .route(
            "/messages/{message_hash}/signatures",
            post(safe_messages::add_signature),
        )
        // Tokens
        .route(
            "/tokens/lists",
            get(tokens::token_lists),
        )
        .route(
            "/tokens",
            get(tokens::list_tokens),
        )
        .route(
            "/tokens/{address}",
            get(tokens::get_token),
        )
        // Balances
        .route(
            "/safes/{address}/balances",
            get(safes::safe_balances),
        )
        // Contracts
        .route(
            "/contracts",
            get(contracts::list_contracts),
        )
        .route(
            "/contracts/{address}",
            get(contracts::get_contract),
        )
        // Data decoder
        .route(
            "/data-decoder",
            post(contracts::data_decoder),
        )
        // Account Abstraction (ERC-4337)
        .route(
            "/account-abstraction/safe-operations/{hash}",
            get(account_abstraction::get_safe_operation),
        )
        .route(
            "/account-abstraction/safes/{address}/safe-operations",
            get(account_abstraction::list_safe_operations).post(account_abstraction::create_safe_operation),
        )
        .route(
            "/account-abstraction/safe-operations/{hash}/confirmations",
            get(account_abstraction::list_safe_operation_confirmations).post(account_abstraction::add_safe_operation_confirmation),
        )
        .route(
            "/account-abstraction/user-operations/{hash}",
            get(account_abstraction::get_user_operation),
        )
        .route(
            "/account-abstraction/safes/{address}/user-operations",
            get(account_abstraction::list_user_operations),
        )
}

pub fn router() -> Router<AppState> {
    let metrics_route = Router::new().route(
        "/metrics",
        get(|state: axum::extract::State<AppState>| async move {
            state.metrics_handle.render()
        }),
    );

    Router::new()
        .merge({
            let swagger: Router<AppState> = SwaggerUi::new("/swagger-ui")
                .url("/api-docs/openapi.json", ApiDoc::openapi())
                .into();
            swagger
        })
        .route("/check", get(health::health_check))
        .nest("/api/v1/admin", admin::admin_router())
        .nest("/api/v1", v1_router())
        .nest("/api/v2", v2_router())
        .merge(metrics_route)
        .layer(axum_mw::from_fn(
            crate::middleware::metrics::track_metrics,
        ))
        .layer(axum_mw::from_fn(
            crate::middleware::caching::cache_middleware,
        ))
        .layer(crate::middleware::cors_layer())
        .layer(crate::middleware::request_logging_layer())
}
