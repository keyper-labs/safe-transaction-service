/// Maps to the `history_proxyfactory` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ProxyFactory {
    pub address: Vec<u8>,           // BYTEA 20 bytes, PK
    pub initial_block_number: i32,
    pub tx_block_number: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_proxy_factory_construct() {
        let factory = ProxyFactory {
            address: vec![0u8; 20],
            initial_block_number: 500_000,
            tx_block_number: None,
        };
        assert_eq!(factory.address.len(), 20);
        assert_eq!(factory.initial_block_number, 500_000);
        assert!(factory.tx_block_number.is_none());
    }
}
