use chrono::{DateTime, Utc};

/// Maps to the `history_safemessage` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeMessage {
    pub message_hash: Vec<u8>,       // 32 bytes PK
    pub safe: Vec<u8>,               // 20 bytes
    pub message: serde_json::Value,  // JSONB
    pub proposed_by: Vec<u8>,        // 20 bytes
    pub safe_app_id: Option<i32>,
    pub origin: serde_json::Value,   // JSONB
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}

/// Maps to the `history_safemessageconfirmation` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SafeMessageConfirmation {
    pub id: i64,
    pub message_hash: Vec<u8>,       // 32 bytes FK
    pub owner: Vec<u8>,              // 20 bytes
    pub signature: Vec<u8>,
    pub signature_type: i16,
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn test_safe_message_construct() {
        let now = Utc::now();
        let msg = SafeMessage {
            message_hash: vec![0u8; 32],
            safe: vec![1u8; 20],
            message: json!({"test": true}),
            proposed_by: vec![2u8; 20],
            safe_app_id: Some(1),
            origin: json!({}),
            created: now,
            modified: now,
        };
        assert_eq!(msg.message_hash.len(), 32);
        assert_eq!(msg.safe.len(), 20);
        assert_eq!(msg.proposed_by.len(), 20);
    }

    #[test]
    fn test_safe_message_confirmation_construct() {
        let now = Utc::now();
        let conf = SafeMessageConfirmation {
            id: 1,
            message_hash: vec![0u8; 32],
            owner: vec![3u8; 20],
            signature: vec![0xde, 0xad, 0xbe, 0xef],
            signature_type: 2,
            created: now,
            modified: now,
        };
        assert_eq!(conf.message_hash.len(), 32);
        assert_eq!(conf.owner.len(), 20);
        assert_eq!(conf.signature_type, 2);
    }
}
