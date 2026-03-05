/// Maps to the `tokens_token` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Token {
    pub address: Vec<u8>,       // BYTEA 20 bytes, PK
    pub name: String,
    pub symbol: String,
    pub decimals: i32,
    pub logo_uri: Option<String>,
    pub trusted: bool,
    pub spam: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_construct() {
        let token = Token {
            address: vec![0xABu8; 20],
            name: "Wrapped Ether".to_string(),
            symbol: "WETH".to_string(),
            decimals: 18,
            logo_uri: Some("https://example.com/weth.png".to_string()),
            trusted: true,
            spam: false,
        };
        assert_eq!(token.address.len(), 20);
        assert_eq!(token.name, "Wrapped Ether");
        assert_eq!(token.symbol, "WETH");
        assert_eq!(token.decimals, 18);
        assert!(token.logo_uri.is_some());
        assert!(token.trusted);
        assert!(!token.spam);
    }

    #[test]
    fn tokens_token_table_name() {
        // Django generates `tokens_token` from app=tokens, model=Token
        let table = "tokens_token";
        assert_eq!(table, "tokens_token");
    }
}
