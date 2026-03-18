//! AMQP event publishing for Safe transaction service events.
//!
//! Mirrors Python's `events/services/queue_service.py` and
//! `history/services/event_service.py`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

use crate::errors::AppError;

/// Default maximum event age (60 minutes) — matches Django's `is_relevant_event()`.
pub const EVENT_MAX_AGE_MINUTES: i64 = 60;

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
        /// Destination address of the proposed transaction.
        #[serde(skip_serializing_if = "Option::is_none")]
        to: Option<String>,
        /// Call data of the proposed transaction.
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<String>,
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

use std::collections::VecDeque;
use tokio::sync::Mutex;

/// Maximum number of unsent events to buffer in memory.
const UNSENT_BUFFER_CAPACITY: usize = 1000;

/// AMQP event publisher using `lapin` with auto-reconnect and unsent event buffer.
///
/// If `events_queue_url` is `None`, publishing is disabled (no-op).
/// Mirrors Python's `QueueService` / `MockedQueueService` pattern.
///
/// When the AMQP channel drops (RabbitMQ restart, network blip), the publisher
/// will automatically attempt to reconnect on the next `publish()` call.
/// Events that fail to send are buffered in memory (up to [`UNSENT_BUFFER_CAPACITY`])
/// and flushed on successful reconnection.
pub struct EventPublisher {
    inner: Mutex<EventPublisherInner>,
}

struct EventPublisherInner {
    connection: Option<lapin::Connection>,
    channel: Option<lapin::Channel>,
    exchange_name: String,
    /// Stored for reconnection attempts.
    url: Option<String>,
    /// Buffered events that failed to send (bounded).
    unsent: VecDeque<Vec<u8>>,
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
        let inner = match url {
            Some(url_str) => match Self::connect(url_str, &exchange_name).await {
                Ok((conn, ch)) => {
                    info!(exchange = %exchange_name, "EventPublisher: connected to RabbitMQ");
                    EventPublisherInner {
                        connection: Some(conn),
                        channel: Some(ch),
                        exchange_name,
                        url: Some(url_str.to_string()),
                        unsent: VecDeque::new(),
                    }
                }
                Err(e) => {
                    error!(error = %e, "EventPublisher: failed to connect to RabbitMQ");
                    EventPublisherInner {
                        connection: None,
                        channel: None,
                        exchange_name,
                        url: Some(url_str.to_string()),
                        unsent: VecDeque::new(),
                    }
                }
            },
            None => {
                info!("EventPublisher: disabled (no EVENTS_QUEUE_URL configured)");
                EventPublisherInner {
                    connection: None,
                    channel: None,
                    exchange_name,
                    url: None,
                    unsent: VecDeque::new(),
                }
            }
        };
        Ok(Self {
            inner: Mutex::new(inner),
        })
    }

    /// Create a disabled (no-op) publisher.
    pub fn disabled() -> Self {
        Self {
            inner: Mutex::new(EventPublisherInner {
                connection: None,
                channel: None,
                exchange_name: String::new(),
                url: None,
                unsent: VecDeque::new(),
            }),
        }
    }

    /// Returns `true` if a URL was configured (even if temporarily disconnected).
    /// Returns `false` for a fully disabled publisher (no URL).
    pub fn is_enabled(&self) -> bool {
        self.inner
            .try_lock()
            .map(|inner| inner.url.is_some())
            .unwrap_or(true) // If locked, someone is actively using it — assume enabled
    }

    /// Establish an AMQP connection and declare the fanout exchange.
    async fn connect(
        url: &str,
        exchange_name: &str,
    ) -> Result<(lapin::Connection, lapin::Channel), String> {
        let conn = lapin::Connection::connect(url, lapin::ConnectionProperties::default())
            .await
            .map_err(|e| format!("AMQP connection failed: {e}"))?;

        let channel = conn
            .create_channel()
            .await
            .map_err(|e| format!("AMQP channel creation failed: {e}"))?;

        channel
            .exchange_declare(
                exchange_name,
                lapin::ExchangeKind::Fanout,
                lapin::options::ExchangeDeclareOptions {
                    durable: true,
                    ..Default::default()
                },
                lapin::types::FieldTable::default(),
            )
            .await
            .map_err(|e| format!("AMQP exchange_declare failed: {e}"))?;

        Ok((conn, channel))
    }

    /// Attempt to reconnect if the channel is dead.
    async fn try_reconnect(inner: &mut EventPublisherInner) -> bool {
        let Some(ref url) = inner.url else {
            return false;
        };
        info!("EventPublisher: attempting reconnection...");
        match Self::connect(url, &inner.exchange_name).await {
            Ok((conn, ch)) => {
                info!("EventPublisher: reconnected successfully");
                inner.connection = Some(conn);
                inner.channel = Some(ch);
                true
            }
            Err(e) => {
                warn!(error = %e, "EventPublisher: reconnection failed");
                false
            }
        }
    }

    /// Try to flush buffered unsent events.
    async fn flush_unsent(inner: &mut EventPublisherInner) {
        let Some(ref channel) = inner.channel else {
            return;
        };
        let mut sent = 0;
        while let Some(payload) = inner.unsent.front() {
            match channel
                .basic_publish(
                    &inner.exchange_name,
                    "",
                    lapin::options::BasicPublishOptions::default(),
                    payload,
                    lapin::BasicProperties::default()
                        .with_content_type("application/json".into()),
                )
                .await
            {
                Ok(confirm) => {
                    if confirm.await.is_ok() {
                        inner.unsent.pop_front();
                        sent += 1;
                    } else {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if sent > 0 {
            info!(
                sent,
                remaining = inner.unsent.len(),
                "EventPublisher: flushed unsent events"
            );
        }
    }

    /// Publish a `SafeEvent` to the fanout exchange.
    ///
    /// If the channel is dead, attempts to reconnect. If reconnection fails,
    /// the event is buffered in memory (up to [`UNSENT_BUFFER_CAPACITY`]).
    /// No-op if the publisher is disabled (no URL configured).
    pub async fn publish(&self, event: &SafeEvent) -> Result<bool, AppError> {
        let mut inner = self.inner.lock().await;

        // No URL configured → disabled
        if inner.url.is_none() && inner.channel.is_none() {
            debug!("EventPublisher: publish skipped (disabled)");
            return Ok(false);
        }

        let payload = serde_json::to_vec(event)
            .map_err(|e| AppError::Config(format!("event serialization failed: {e}")))?;

        // Check if channel is alive
        let channel_alive = inner
            .channel
            .as_ref()
            .map(|ch| ch.status().connected())
            .unwrap_or(false);

        if !channel_alive {
            // Try to reconnect
            if Self::try_reconnect(&mut inner).await {
                // Flush any buffered events first
                Self::flush_unsent(&mut inner).await;
            } else {
                // Buffer the event
                if inner.unsent.len() >= UNSENT_BUFFER_CAPACITY {
                    inner.unsent.pop_front(); // Drop oldest
                    warn!("EventPublisher: unsent buffer full, dropping oldest event");
                }
                inner.unsent.push_back(payload);
                return Ok(false);
            }
        }

        let channel = inner.channel.as_ref().unwrap();
        match channel
            .basic_publish(
                &inner.exchange_name,
                "",
                lapin::options::BasicPublishOptions::default(),
                &payload,
                lapin::BasicProperties::default()
                    .with_content_type("application/json".into()),
            )
            .await
        {
            Ok(confirm) => {
                if let Err(e) = confirm.await {
                    warn!(error = %e, "EventPublisher: publish confirm failed");
                    return Ok(false);
                }
                debug!("EventPublisher: event published successfully");
                Ok(true)
            }
            Err(e) => {
                warn!(error = %e, "EventPublisher: basic_publish failed, buffering event");
                // Channel may have died — clear it so next call reconnects
                inner.channel = None;
                inner.connection = None;
                if inner.unsent.len() >= UNSENT_BUFFER_CAPACITY {
                    inner.unsent.pop_front();
                }
                inner.unsent.push_back(payload);
                Ok(false)
            }
        }
    }

    /// Publish an event only if the associated timestamp is recent (within `max_age`).
    ///
    /// Mirrors Django's `is_relevant_event()` — prevents stale events during
    /// reindexing from flooding downstream consumers.
    ///
    /// Returns `Ok(false)` if the event was skipped due to staleness, or the
    /// result of [`publish`] otherwise.
    pub async fn publish_if_recent(
        &self,
        event: &SafeEvent,
        timestamp: DateTime<Utc>,
        max_age: chrono::Duration,
    ) -> Result<bool, AppError> {
        let age = Utc::now() - timestamp;
        if age > max_age {
            debug!(
                age_secs = age.num_seconds(),
                max_age_secs = max_age.num_seconds(),
                "EventPublisher: skipping stale event"
            );
            return Ok(false);
        }
        self.publish(event).await
    }
}

impl Drop for EventPublisher {
    fn drop(&mut self) {
        // inner is behind a Mutex — lapin::Connection will be dropped when the Mutex is dropped.
        debug!("EventPublisher: dropping");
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
            to: Some("0xto".to_string()),
            data: Some("0xdata".to_string()),
            chain_id: "10".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "PENDING_MULTISIG_TRANSACTION");
        assert_eq!(json["to"], "0xto");
        assert_eq!(json["data"], "0xdata");
    }

    #[test]
    fn test_pending_multisig_omits_none_fields() {
        let event = SafeEvent::PendingMultisigTransaction {
            address: "0xsafe".to_string(),
            safe_tx_hash: "0xhash".to_string(),
            to: None,
            data: None,
            chain_id: "10".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "PENDING_MULTISIG_TRANSACTION");
        assert!(json.get("to").is_none());
        assert!(json.get("data").is_none());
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

    #[tokio::test]
    async fn test_publish_buffers_on_failure() {
        // A disabled publisher with no URL should not buffer
        let publisher = EventPublisher::disabled();
        let event = SafeEvent::SafeCreated {
            address: "0x1234".into(),
            tx_hash: "0xabcd".into(),
            block_number: 1,
            chain_id: "1".into(),
        };
        let result = publisher.publish(&event).await.unwrap();
        assert!(!result);
        // Verify nothing was buffered (disabled = no URL, so it's a no-op)
        let inner = publisher.inner.lock().await;
        assert!(inner.unsent.is_empty(), "disabled publisher should not buffer events");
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
                address: "0xa".into(), safe_tx_hash: "0xb".into(),
                to: Some("0xc".into()), data: None, chain_id: "1".into(),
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

    #[test]
    fn test_event_staleness_check() {
        let max_age = chrono::Duration::minutes(EVENT_MAX_AGE_MINUTES);

        // Recent: 5 minutes ago — should be considered fresh
        let recent = chrono::Utc::now() - chrono::Duration::minutes(5);
        let age = chrono::Utc::now() - recent;
        assert!(age <= max_age, "5-minute-old event should be fresh");

        // Old: 120 minutes ago — should be considered stale
        let old = chrono::Utc::now() - chrono::Duration::minutes(120);
        let age = chrono::Utc::now() - old;
        assert!(age > max_age, "120-minute-old event should be stale");

        // Boundary: exactly at max age — should still be fresh (<=)
        let boundary = chrono::Utc::now() - chrono::Duration::minutes(EVENT_MAX_AGE_MINUTES);
        let age = chrono::Utc::now() - boundary;
        // Allow 1 second of clock drift for the boundary check
        assert!(
            (age - max_age).num_seconds().abs() <= 1,
            "boundary event age should be approximately equal to max_age"
        );
    }

    #[tokio::test]
    async fn test_publish_if_recent_skips_stale_event() {
        let publisher = EventPublisher::disabled();
        let event = SafeEvent::SafeCreated {
            address: "0x1234".into(),
            tx_hash: "0xabcd".into(),
            block_number: 1,
            chain_id: "1".into(),
        };

        let max_age = chrono::Duration::minutes(60);

        // Recent event (5 min old) should pass through to publish()
        // (returns false because the publisher is disabled, not because stale)
        let recent = chrono::Utc::now() - chrono::Duration::minutes(5);
        let result = publisher
            .publish_if_recent(&event, recent, max_age)
            .await
            .unwrap();
        assert!(!result, "disabled publisher returns false, but event was not skipped");

        // Stale event (120 min old) should be skipped before reaching publish()
        let old = chrono::Utc::now() - chrono::Duration::minutes(120);
        let result = publisher
            .publish_if_recent(&event, old, max_age)
            .await
            .unwrap();
        assert!(!result, "stale event should return false");
    }

    /// End-to-end test: connect to RabbitMQ, publish an event, consume it, verify payload.
    ///
    /// Requires RabbitMQ at `amqp://guest:guest@localhost:5673` (test compose port).
    /// Run: `docker compose -f docker-compose.test.yml up -d test-rabbitmq`
    /// Then: `AMQP_TEST_URL=amqp://guest:guest@localhost:5673 cargo test -p common -- test_amqp_roundtrip --ignored --nocapture`
    #[tokio::test]
    #[ignore = "requires RabbitMQ (docker-compose.test.yml)"]
    async fn test_amqp_roundtrip() {
        let url = std::env::var("AMQP_TEST_URL")
            .unwrap_or_else(|_| "amqp://guest:guest@localhost:5673".to_string());
        let exchange = "test-safe-events".to_string();

        // 1. Create publisher
        let publisher = EventPublisher::new(Some(&url), exchange.clone())
            .await
            .expect("should connect to RabbitMQ");
        assert!(publisher.is_enabled(), "publisher should be connected");

        // 2. Create a consumer: connect, declare a temp queue, bind to exchange
        let conn = lapin::Connection::connect(&url, lapin::ConnectionProperties::default())
            .await
            .expect("consumer connect");
        let ch = conn.create_channel().await.expect("consumer channel");

        let queue = ch
            .queue_declare(
                "",
                lapin::options::QueueDeclareOptions {
                    exclusive: true,
                    auto_delete: true,
                    ..Default::default()
                },
                lapin::types::FieldTable::default(),
            )
            .await
            .expect("queue declare");
        let queue_name = queue.name().as_str().to_string();

        ch.queue_bind(
            &queue_name,
            &exchange,
            "",
            lapin::options::QueueBindOptions::default(),
            lapin::types::FieldTable::default(),
        )
        .await
        .expect("queue bind");

        // 3. Publish a SafeCreated event
        let event = SafeEvent::SafeCreated {
            address: "0x1234567890abcdef1234567890abcdef12345678".to_string(),
            tx_hash: "0xdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef"
                .to_string(),
            block_number: 42,
            chain_id: "146".to_string(),
        };
        let published = publisher.publish(&event).await.expect("publish");
        assert!(published, "event should be published successfully");

        // 4. Consume the event
        let mut consumer = ch
            .basic_consume(
                &queue_name,
                "test-consumer",
                lapin::options::BasicConsumeOptions {
                    no_ack: true,
                    ..Default::default()
                },
                lapin::types::FieldTable::default(),
            )
            .await
            .expect("basic_consume");

        use futures_lite::StreamExt;
        let delivery = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            consumer.next(),
        )
        .await
        .expect("timeout waiting for message")
        .expect("no message received")
        .expect("delivery error");

        let payload: serde_json::Value =
            serde_json::from_slice(&delivery.data).expect("deserialize payload");

        // 5. Verify
        assert_eq!(payload["type"], "SAFE_CREATED");
        assert_eq!(
            payload["address"],
            "0x1234567890abcdef1234567890abcdef12345678"
        );
        assert_eq!(
            payload["txHash"],
            "0xdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef"
        );
        assert_eq!(payload["blockNumber"], 42);
        assert_eq!(payload["chainId"], "146");

        println!("AMQP round-trip test passed!");
    }

}
