use utoipa::OpenApi;

use crate::routes::{
    about, account_abstraction, contracts, health, multisig_txs, owners, safe_messages, safes,
    tokens, transactions,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Safe Transaction Service",
        version = "1.0.0",
        description = "API for indexing and tracking Safe multisig transactions on EVM-compatible chains."
    ),
    paths(
        // Health
        health::health_check,
        // About
        about::about,
        about::indexing_status,
        about::singletons,
        about::ethereum_rpc,
        about::ethereum_tracing_rpc,
        about::deployments,
        // Tokens
        tokens::token_lists,
        tokens::list_tokens,
        tokens::get_token,
        // Owners / Modules
        owners::safes_by_owner,
        owners::safes_by_module,
        // Delegates
        owners::list_delegates,
        owners::create_delegate,
        owners::delete_delegate,
        owners::delete_safe_delegate,
        // Safes
        safes::safe_info,
        safes::safe_creation,
        safes::safe_balances,
        // Contracts
        contracts::list_contracts,
        contracts::get_contract,
        contracts::data_decoder,
        // Multisig Transactions
        multisig_txs::list_multisig_txs,
        multisig_txs::get_multisig_tx,
        multisig_txs::propose_multisig_tx,
        multisig_txs::list_confirmations,
        multisig_txs::add_confirmation,
        multisig_txs::delete_multisig_tx,
        // Transfers & Transactions
        transactions::list_transfers,
        transactions::list_incoming_transfers,
        transactions::get_transfer,
        transactions::list_module_txs,
        transactions::get_module_tx,
        transactions::all_transactions,
        // Safe Messages
        safe_messages::list_messages,
        safe_messages::create_message,
        safe_messages::get_message,
        safe_messages::add_signature,
        // Account Abstraction (ERC-4337)
        account_abstraction::get_safe_operation,
        account_abstraction::list_safe_operations,
        account_abstraction::create_safe_operation,
        account_abstraction::list_safe_operation_confirmations,
        account_abstraction::add_safe_operation_confirmation,
        account_abstraction::get_user_operation,
        account_abstraction::list_user_operations,
    ),
    components(schemas(
        // About
        about::AboutResponse,
        about::AboutSettings,
        about::IndexingStatusResponse,
        about::SingletonResponse,
        about::EthereumRpcResponse,
        about::DeploymentResponse,
        about::DeploymentContractResponse,
        // Tokens
        tokens::TokenResponse,
        tokens::TokenListResponse,
        // Owners
        owners::SafesResponse,
        owners::DelegateResponse,
        owners::CreateDelegateBody,
        owners::DeleteDelegateBody,
        owners::DeleteSafeDelegateBody,
        // Safes
        safes::SafeInfoResponse,
        safes::SafeCreationResponse,
        safes::BalanceResponse,
        safes::BalanceTokenInfo,
        // Contracts
        contracts::ContractResponse,
        contracts::ContractAbiResponse,
        contracts::DataDecoderRequest,
        // Multisig
        multisig_txs::MultisigTxResponse,
        multisig_txs::ConfirmationResponse,
        multisig_txs::ProposeMultisigTxBody,
        multisig_txs::AddConfirmationBody,
        multisig_txs::DeleteTxBody,
        // Transfers
        transactions::TransferResponse,
        transactions::ModuleTransactionResponse,
        transactions::SingleTransferResponse,
        transactions::TokenInfoResponse,
        // Safe Messages
        safe_messages::SafeMessageResponse,
        safe_messages::SafeMessageConfirmationResponse,
        safe_messages::CreateSafeMessageBody,
        safe_messages::AddSignatureBody,
        // Account Abstraction
        account_abstraction::SafeOperationConfirmationResponse,
        account_abstraction::UserOperationResponse,
        account_abstraction::SafeOperationResponse,
        account_abstraction::SafeOperationWithUserOperationResponse,
        account_abstraction::UserOperationWithSafeOperationResponse,
        account_abstraction::CreateSafeOperationBody,
        account_abstraction::AddSafeOperationConfirmationBody,
    )),
    tags(
        (name = "health", description = "Health check endpoints"),
        (name = "about", description = "Service info and indexing status"),
        (name = "tokens", description = "ERC20/ERC721 token metadata"),
        (name = "owners", description = "Safe lookup by owner or module"),
        (name = "delegates", description = "Delegate management"),
        (name = "safes", description = "Safe info, creation, and balances"),
        (name = "contracts", description = "Contract metadata and data decoding"),
        (name = "multisig-transactions", description = "Multisig transaction management"),
        (name = "transfers", description = "Token and ETH transfers"),
        (name = "transactions", description = "Module and all-transactions views"),
        (name = "safe-messages", description = "Off-chain Safe message signing"),
        (name = "account-abstraction", description = "ERC-4337 account abstraction"),
    )
)]
pub struct ApiDoc;
