use serde_json::Value;

/// Maps to the `history_internaltxdecoded` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct InternalTxDecoded {
    pub internal_tx_id: i64,   // PK = FK -> internal_tx.id
    pub function_name: String,
    pub arguments: Value,      // JSONB
    pub processed: bool,
    pub safe_address: Vec<u8>, // BYTEA 20 bytes (denormalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_internal_tx_decoded_construct() {
        let decoded = InternalTxDecoded {
            internal_tx_id: 42,
            function_name: "setup".to_string(),
            arguments: json!({"_owners": [], "_threshold": 1}),
            processed: false,
            safe_address: vec![0u8; 20],
        };
        assert_eq!(decoded.internal_tx_id, 42);
        assert_eq!(decoded.function_name, "setup");
        assert!(!decoded.processed);
        assert_eq!(decoded.safe_address.len(), 20);
    }
}
