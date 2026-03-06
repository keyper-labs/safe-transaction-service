//! AMQP event publishing for Safe transaction service events.
//!
//! Mirrors Python's `events/services/queue_service.py` and
//! `history/services/event_service.py`.

use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

use crate::errors::AppError;

// ─── Event types ─────────────────────────────────────────────────────────────

/// Event types matching Python's `TransactionServiceEventType` enum.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type")]
pub enum SafeEvent {
    #[serde(rename = "SAFE_CREATED")]
    SafeCreated {
        address: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        #[serde(rename = "blockNumber")]
        block_number: i64,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "EXECUTED_MULTISIG_TRANSACTION")]
    ExecutedMultisigTransaction {
        address: String,
        #[serde(rename = "safeTxHash")]
        safe_tx_hash: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        failed: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "PENDING_MULTISIG_TRANSACTION")]
    PendingMultisigTransaction {
        address: String,
        #[serde(rename = "safeTxHash")]
        safe_tx_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "DELETED_MULTISIG_TRANSACTION")]
    DeletedMultisigTransaction {
        address: String,
        #[serde(rename = "safeTxHash")]
        safe_tx_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "NEW_CONFIRMATION")]
    NewConfirmation {
        address: String,
        owner: String,
        #[serde(rename = "safeTxHash")]
        safe_tx_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "INCOMING_ETHER")]
    IncomingEther {
        address: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        value: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "OUTGOING_ETHER")]
    OutgoingEther {
        address: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        value: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "INCOMING_TOKEN")]
    IncomingToken {
        address: String,
        #[serde(rename = "tokenAddress")]
        token_address: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        /// For ERC20: decimal string of value. For ERC721: empty.
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        /// For ERC721: decimal string of token_id. For ERC20: empty.
        #[serde(rename = "tokenId", skip_serializing_if = "Option::is_none")]
        token_id: Option<String>,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "OUTGOING_TOKEN")]
    OutgoingToken {
        address: String,
        #[serde(rename = "tokenAddress")]
        token_address: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(rename = "tokenId", skip_serializing_if = "Option::is_none")]
        token_id: Option<String>,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "MODULE_TRANSACTION")]
    ModuleTransaction {
        address: String,
        module: String,
        #[serde(rename = "txHash")]
        tx_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "MESSAGE_CREATED")]
    MessageCreated {
        address: String,
        #[serde(rename = "messageHash")]
        message_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "MESSAGE_CONFIRMATION")]
    MessageConfirmation {
        address: String,
        #[serde(rename = "messageHash")]
        message_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "CONFIRMATION_REQUEST")]
    ConfirmationRequest {
        address: String,
        #[serde(rename = "safeTxHash")]
        safe_tx_hash: String,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "NEW_DELEGATE")]
    NewDelegate {
        /// Safe address (optional — delegates can be global).
        #[serde(skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        delegate: String,
        delegator: String,
        label: String,
        #[serde(rename = "expiryDateSeconds", skip_serializing_if = "Option::is_none")]
        expiry_date_seconds: Option<i64>,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "UPDATED_DELEGATE")]
    UpdatedDelegate {
        #[serde(skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        delegate: String,
        delegator: String,
        label: String,
        #[serde(rename = "expiryDateSeconds", skip_serializing_if = "Option::is_none")]
        expiry_date_seconds: Option<i64>,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "DELETED_DELEGATE")]
    DeletedDelegate {
        #[serde(skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        delegate: String,
        delegator: String,
        label: String,
        #[serde(rename = "expiryDateSeconds", skip_serializing_if = "Option::is_none")]
        expiry_date_seconds: Option<i64>,
        #[serde(rename = "chainId")]
        chain_id: String,
    },

    #[serde(rename = "REORG_DETECTED")]
    ReorgDetected {
        #[serde(rename = "blockNumber")]
        block_number: i64,
        #[serde(rename = "chainId")]
        chain_id: String,
    },
}

// ─── EventPublisher ──────────────────────────────────────────────────────────

/// AMQP event publisher using `lapin`.
///
/// If `events_queue_url` is `None`, publishing is disabled (no-op).
/// Mirrors Python's `QueueService` / `MockedQueueService` pattern.
pub struct EventPublisher {
    connection: Option<lapin::Connection>,
    channel: Option<lapin::Channel>,
    exchange_name: String,
}

impl EventPublisher {
    /// Create a new `EventPublisher`.
    ///
    /// - `url`: AMQP connection URL (e.g. `amqp://guest:guest@localhost:5672`).
    ///          Pass `None` to create a disabled (no-op) publisher.
    /// - `exchange_name`: Fanout exchange name (e.g. `"amq.fanout"`).
    pub async fn new(
        url: Option<&str>,
        exchange_name: String,
    ) -> Result<Self, AppError> {
        let Some(url) = url else {
            info!("EventPublisher: disabled (no EVENTS_QUEUE_URL configured)");
            return Ok(Self {
                connection: None,
                channel: None,
                exchange_name,
            });
        };

        match lapin::Connection::connect(url, lapin::ConnectionProperties::default()).await {
            Ok(conn) => {
                let channel = conn
                    .create_channel()
                    .await
                    .map_err(|e| AppError::Config(format!("AMQP channel creation failed: {e}")))?;

                // Declare the fanout exchange (idempotent).
                channel
                    .exchange_declare(
                        &exchange_name,
                        lapin::ExchangeKind::Fanout,
                        lapin::options::ExchangeDeclareOptions {
                            durable: true,
                            ..Default::default()
                        },
                        lapin::types::FieldTable::default(),
                    )
                    .await
                    .map_err(|e| {
                        AppError::Config(format!("AMQP exchange_declare failed: {e}"))
                    })?;

                info!(exchange = %exchange_name, "EventPublisher: connected to RabbitMQ");
                Ok(Self {
                    connection: Some(conn),
                    channel: Some(channel),
                    exchange_name,
                })
            }
            Err(e) => {
                error!(error = %e, "EventPublisher: failed to connect to RabbitMQ");
                Ok(Self {
                    connection: None,
                    channel: None,
                    exchange_name,
                })
            }
        }
    }

    /// Create a disabled (no-op) publisher.
    pub fn disabled() -> Self {
        Self {
            connection: None,
            channel: None,
            exchange_name: String::new(),
        }
    }

    /// Returns `true` if the publisher is connected and able to publish.
    pub fn is_enabled(&self) -> bool {
        self.channel.is_some()
    }

    /// Publish a `SafeEvent` to the fanout exchange.
    ///
    /// No-op if the publisher is disabled or the channel is not available.
    pub async fn publish(&self, event: &SafeEvent) -> Result<bool, AppError> {
        let Some(ref channel) = self.channel else {
            debug!("EventPublisher: publish skipped (disabled)");
            return Ok(false);
        };

        let payload = serde_json::to_vec(event)
            .map_err(|e| AppError::Config(format!("event serialization failed: {e}")))?;

        match channel
            .basic_publish(
                &self.exchange_name,
                "",
                lapin::options::BasicPublishOptions::default(),
                &payload,
                lapin::BasicProperties::default()
                    .with_content_type("application/json".into()),
            )
            .await
        {
            Ok(confirm) => {
                // Wait for publisher confirm if the channel is in confirm mode.
                if let Err(e) = confirm.await {
                    warn!(error = %e, "EventPublisher: publish confirm failed");
                    return Ok(false);
                }
                debug!("EventPublisher: event published successfully");
                Ok(true)
            }
            Err(e) => {
                warn!(error = %e, "EventPublisher: basic_publish failed");
                Ok(false)
            }
        }
    }
}

impl Drop for EventPublisher {
    fn drop(&mut self) {
        if let Some(ref conn) = self.connection {
            if conn.status().connected() {
                debug!("EventPublisher: dropping connection");
            }
        }
    }
}

// ─── Helper ──────────────────────────────────────────────────────────────────

/// Format a byte slice as a `0x`-prefixed hex string.
pub fn to_hex(bytes: &[u8]) -> String {
    format!(
        "0x{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_disabled_publisher() {
        // EventPublisher::disabled() creates a no-op publisher.
        let publisher = EventPublisher::disabled();
        assert!(!publisher.is_enabled());
    }

    #[test]
    fn test_safe_created_serializes_correctly() {
        let event = SafeEvent::SafeCreated {
            address: "0x1234567890abcdef1234567890abcdef12345678".to_string(),
            tx_hash: "0xabcdef".to_string(),
            block_number: 42,
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "SAFE_CREATED");
        assert_eq!(
            json["address"],
            "0x1234567890abcdef1234567890abcdef12345678"
        );
        assert_eq!(json["txHash"], "0xabcdef");
        assert_eq!(json["blockNumber"], 42);
        assert_eq!(json["chainId"], "1");
    }

    #[test]
    fn test_executed_multisig_serializes_correctly() {
        let event = SafeEvent::ExecutedMultisigTransaction {
            address: "0xsafe".to_string(),
            safe_tx_hash: "0xsafetxhash".to_string(),
            tx_hash: "0xtxhash".to_string(),
            failed: "false".to_string(),
            chain_id: "5".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "EXECUTED_MULTISIG_TRANSACTION");
        assert_eq!(json["address"], "0xsafe");
        assert_eq!(json["safeTxHash"], "0xsafetxhash");
        assert_eq!(json["txHash"], "0xtxhash");
        assert_eq!(json["failed"], "false");
        assert_eq!(json["chainId"], "5");
    }

    #[test]
    fn test_incoming_ether_serializes_correctly() {
        let event = SafeEvent::IncomingEther {
            address: "0xrecipient".to_string(),
            tx_hash: "0xtxhash".to_string(),
            value: "1000000000000000000".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "INCOMING_ETHER");
        assert_eq!(json["value"], "1000000000000000000");
    }

    #[test]
    fn test_incoming_token_erc20_serializes_correctly() {
        let event = SafeEvent::IncomingToken {
            address: "0xrecipient".to_string(),
            token_address: "0xtoken".to_string(),
            tx_hash: "0xtxhash".to_string(),
            value: Some("500".to_string()),
            token_id: None,
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "INCOMING_TOKEN");
        assert_eq!(json["value"], "500");
        assert!(json.get("tokenId").is_none());
    }

    #[test]
    fn test_incoming_token_erc721_serializes_correctly() {
        let event = SafeEvent::IncomingToken {
            address: "0xrecipient".to_string(),
            token_address: "0xnft".to_string(),
            tx_hash: "0xtxhash".to_string(),
            value: None,
            token_id: Some("42".to_string()),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "INCOMING_TOKEN");
        assert!(json.get("value").is_none());
        assert_eq!(json["tokenId"], "42");
    }

    #[test]
    fn test_reorg_detected_serializes_correctly() {
        let event = SafeEvent::ReorgDetected {
            block_number: 12345,
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "REORG_DETECTED");
        assert_eq!(json["blockNumber"], 12345);
        assert_eq!(json["chainId"], "1");
    }

    #[test]
    fn test_pending_multisig_serializes_correctly() {
        let event = SafeEvent::PendingMultisigTransaction {
            address: "0xsafe".to_string(),
            safe_tx_hash: "0xhash".to_string(),
            chain_id: "10".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "PENDING_MULTISIG_TRANSACTION");
    }

    #[test]
    fn test_module_transaction_serializes_correctly() {
        let event = SafeEvent::ModuleTransaction {
            address: "0xsafe".to_string(),
            module: "0xmodule".to_string(),
            tx_hash: "0xtxhash".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "MODULE_TRANSACTION");
        assert_eq!(json["module"], "0xmodule");
    }

    #[test]
    fn test_to_hex() {
        assert_eq!(to_hex(&[0x01, 0x23, 0xab]), "0x0123ab");
        assert_eq!(to_hex(&[]), "0x");
    }

    #[tokio::test]
    async fn test_disabled_publisher_publish_is_noop() {
        let publisher = EventPublisher::disabled();
        let event = SafeEvent::SafeCreated {
            address: "0xtest".to_string(),
            tx_hash: "0xhash".to_string(),
            block_number: 1,
            chain_id: "1".to_string(),
        };
        let result = publisher.publish(&event).await.unwrap();
        assert!(!result, "disabled publisher should return false");
    }

    // ── Ported from Python test_queue_service.py: event type serialization ──

    /// Verify DELETED_MULTISIG_TRANSACTION serializes correctly.
    /// Ported from Python QueueService event shape.
    #[test]
    fn test_deleted_multisig_serializes_correctly() {
        let event = SafeEvent::DeletedMultisigTransaction {
            address: "0xsafe".to_string(),
            safe_tx_hash: "0xhash".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "DELETED_MULTISIG_TRANSACTION");
        assert_eq!(json["address"], "0xsafe");
        assert_eq!(json["safeTxHash"], "0xhash");
        assert_eq!(json["chainId"], "1");
    }

    /// Verify NEW_CONFIRMATION serializes correctly.
    #[test]
    fn test_new_confirmation_serializes_correctly() {
        let event = SafeEvent::NewConfirmation {
            address: "0xsafe".to_string(),
            owner: "0xowner".to_string(),
            safe_tx_hash: "0xhash".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "NEW_CONFIRMATION");
        assert_eq!(json["owner"], "0xowner");
        assert_eq!(json["safeTxHash"], "0xhash");
    }

    /// Verify OUTGOING_ETHER serializes correctly.
    #[test]
    fn test_outgoing_ether_serializes_correctly() {
        let event = SafeEvent::OutgoingEther {
            address: "0xsender".to_string(),
            tx_hash: "0xtxhash".to_string(),
            value: "500000000000000000".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "OUTGOING_ETHER");
        assert_eq!(json["value"], "500000000000000000");
        assert_eq!(json["txHash"], "0xtxhash");
    }

    /// Verify OUTGOING_TOKEN (ERC20) serializes with value, without tokenId.
    #[test]
    fn test_outgoing_token_erc20_serializes_correctly() {
        let event = SafeEvent::OutgoingToken {
            address: "0xsender".to_string(),
            token_address: "0xtoken".to_string(),
            tx_hash: "0xtxhash".to_string(),
            value: Some("1000".to_string()),
            token_id: None,
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "OUTGOING_TOKEN");
        assert_eq!(json["tokenAddress"], "0xtoken");
        assert_eq!(json["value"], "1000");
        assert!(json.get("tokenId").is_none(), "tokenId should be absent for ERC20");
    }

    /// Verify OUTGOING_TOKEN (ERC721) serializes with tokenId, without value.
    #[test]
    fn test_outgoing_token_erc721_serializes_correctly() {
        let event = SafeEvent::OutgoingToken {
            address: "0xsender".to_string(),
            token_address: "0xnft".to_string(),
            tx_hash: "0xtxhash".to_string(),
            value: None,
            token_id: Some("99".to_string()),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "OUTGOING_TOKEN");
        assert!(json.get("value").is_none(), "value should be absent for ERC721");
        assert_eq!(json["tokenId"], "99");
    }

    /// Verify MESSAGE_CREATED serializes correctly.
    #[test]
    fn test_message_created_serializes_correctly() {
        let event = SafeEvent::MessageCreated {
            address: "0xsafe".to_string(),
            message_hash: "0xmsghash".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "MESSAGE_CREATED");
        assert_eq!(json["messageHash"], "0xmsghash");
    }

    /// Verify MESSAGE_CONFIRMATION serializes correctly.
    #[test]
    fn test_message_confirmation_serializes_correctly() {
        let event = SafeEvent::MessageConfirmation {
            address: "0xsafe".to_string(),
            message_hash: "0xmsghash".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "MESSAGE_CONFIRMATION");
        assert_eq!(json["messageHash"], "0xmsghash");
    }

    /// Verify all event types can round-trip through serde.
    #[test]
    fn test_all_event_types_round_trip() {
        let events: Vec<SafeEvent> = vec![
            SafeEvent::SafeCreated {
                address: "0xa".into(), tx_hash: "0xb".into(),
                block_number: 1, chain_id: "1".into(),
            },
            SafeEvent::ExecutedMultisigTransaction {
                address: "0xa".into(), safe_tx_hash: "0xb".into(),
                tx_hash: "0xc".into(), failed: "false".into(), chain_id: "1".into(),
            },
            SafeEvent::PendingMultisigTransaction {
                address: "0xa".into(), safe_tx_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::DeletedMultisigTransaction {
                address: "0xa".into(), safe_tx_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::NewConfirmation {
                address: "0xa".into(), owner: "0xo".into(),
                safe_tx_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::IncomingEther {
                address: "0xa".into(), tx_hash: "0xb".into(),
                value: "1".into(), chain_id: "1".into(),
            },
            SafeEvent::OutgoingEther {
                address: "0xa".into(), tx_hash: "0xb".into(),
                value: "1".into(), chain_id: "1".into(),
            },
            SafeEvent::IncomingToken {
                address: "0xa".into(), token_address: "0xt".into(),
                tx_hash: "0xb".into(), value: Some("1".into()),
                token_id: None, chain_id: "1".into(),
            },
            SafeEvent::OutgoingToken {
                address: "0xa".into(), token_address: "0xt".into(),
                tx_hash: "0xb".into(), value: None,
                token_id: Some("1".into()), chain_id: "1".into(),
            },
            SafeEvent::ModuleTransaction {
                address: "0xa".into(), module: "0xm".into(),
                tx_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::MessageCreated {
                address: "0xa".into(), message_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::MessageConfirmation {
                address: "0xa".into(), message_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::ConfirmationRequest {
                address: "0xa".into(), safe_tx_hash: "0xb".into(), chain_id: "1".into(),
            },
            SafeEvent::NewDelegate {
                address: Some("0xa".into()), delegate: "0xd".into(),
                delegator: "0xo".into(), label: "lbl".into(),
                expiry_date_seconds: Some(1700000000), chain_id: "1".into(),
            },
            SafeEvent::UpdatedDelegate {
                address: None, delegate: "0xd".into(),
                delegator: "0xo".into(), label: "lbl2".into(),
                expiry_date_seconds: None, chain_id: "1".into(),
            },
            SafeEvent::DeletedDelegate {
                address: Some("0xa".into()), delegate: "0xd".into(),
                delegator: "0xo".into(), label: "lbl".into(),
                expiry_date_seconds: Some(1700000000), chain_id: "1".into(),
            },
            SafeEvent::ReorgDetected {
                block_number: 100, chain_id: "1".into(),
            },
        ];

        for event in &events {
            let json_str = serde_json::to_string(event).unwrap();
            let round_tripped: SafeEvent = serde_json::from_str(&json_str).unwrap();
            assert_eq!(event, &round_tripped, "round-trip failed for: {json_str}");
        }
    }

    #[test]
    fn test_confirmation_request_serializes_correctly() {
        let event = SafeEvent::ConfirmationRequest {
            address: "0xsafe".to_string(),
            safe_tx_hash: "0xhash".to_string(),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "CONFIRMATION_REQUEST");
        assert_eq!(json["address"], "0xsafe");
        assert_eq!(json["safeTxHash"], "0xhash");
        assert_eq!(json["chainId"], "1");
    }

    #[test]
    fn test_new_delegate_serializes_correctly() {
        let event = SafeEvent::NewDelegate {
            address: Some("0xsafe".to_string()),
            delegate: "0xdelegate".to_string(),
            delegator: "0xdelegator".to_string(),
            label: "My Label".to_string(),
            expiry_date_seconds: Some(1700000000),
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "NEW_DELEGATE");
        assert_eq!(json["address"], "0xsafe");
        assert_eq!(json["delegate"], "0xdelegate");
        assert_eq!(json["delegator"], "0xdelegator");
        assert_eq!(json["label"], "My Label");
        assert_eq!(json["expiryDateSeconds"], 1700000000);
        assert_eq!(json["chainId"], "1");
    }

    #[test]
    fn test_new_delegate_without_safe_omits_address() {
        let event = SafeEvent::NewDelegate {
            address: None,
            delegate: "0xdelegate".to_string(),
            delegator: "0xdelegator".to_string(),
            label: "Global".to_string(),
            expiry_date_seconds: None,
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "NEW_DELEGATE");
        assert!(json.get("address").is_none(), "address should be absent when None");
        assert!(json.get("expiryDateSeconds").is_none(), "expiryDateSeconds should be absent when None");
    }

    #[test]
    fn test_updated_delegate_serializes_correctly() {
        let event = SafeEvent::UpdatedDelegate {
            address: Some("0xsafe".to_string()),
            delegate: "0xdelegate".to_string(),
            delegator: "0xdelegator".to_string(),
            label: "Updated".to_string(),
            expiry_date_seconds: Some(1800000000),
            chain_id: "5".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "UPDATED_DELEGATE");
        assert_eq!(json["label"], "Updated");
        assert_eq!(json["expiryDateSeconds"], 1800000000);
    }

    #[test]
    fn test_deleted_delegate_serializes_correctly() {
        let event = SafeEvent::DeletedDelegate {
            address: None,
            delegate: "0xdelegate".to_string(),
            delegator: "0xdelegator".to_string(),
            label: "Bye".to_string(),
            expiry_date_seconds: None,
            chain_id: "1".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "DELETED_DELEGATE");
        assert!(json.get("address").is_none());
        assert_eq!(json["delegate"], "0xdelegate");
    }

    #[ignore = "requires RabbitMQ"]
    #[tokio::test]
    async fn test_publish_to_rabbitmq() {
        let publisher = EventPublisher::new(
            Some("amqp://guest:guest@localhost:5672"),
            "test-exchange".to_string(),
        )
        .await
        .unwrap();

        assert!(publisher.is_enabled());

        let event = SafeEvent::SafeCreated {
            address: "0x1234567890abcdef1234567890abcdef12345678".to_string(),
            tx_hash: "0xabcdef".to_string(),
            block_number: 100,
            chain_id: "1".to_string(),
        };

        let published = publisher.publish(&event).await.unwrap();
        assert!(published, "event should be published successfully");
    }
}
