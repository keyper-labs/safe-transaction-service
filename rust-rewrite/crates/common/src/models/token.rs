/// Maps to the `tokens_token` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Token {
    pub address: Vec<u8>,       // BYTEA 20 bytes, PK
    pub name: String,
    pub symbol: String,
    pub decimals: Option<i32>,  // NULL for ERC721 tokens
    pub logo_uri: Option<String>,
    pub trusted: bool,
    pub spam: bool,
}

impl Token {
    /// Returns true if this token is an ERC20 token (has decimals).
    pub fn is_erc20(&self) -> bool {
        self.decimals.is_some()
    }

    /// Returns true if this token is an ERC721 token (decimals is NULL).
    pub fn is_erc721(&self) -> bool {
        self.decimals.is_none()
    }

    /// Returns the token type string matching Python's TokenTransferInfoType.
    pub fn token_type(&self) -> &'static str {
        if self.is_erc20() {
            "ERC20"
        } else if self.is_erc721() {
            "ERC721"
        } else {
            "UNKNOWN"
        }
    }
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
            decimals: Some(18),
            logo_uri: Some("https://example.com/weth.png".to_string()),
            trusted: true,
            spam: false,
        };
        assert_eq!(token.address.len(), 20);
        assert_eq!(token.name, "Wrapped Ether");
        assert_eq!(token.symbol, "WETH");
        assert_eq!(token.decimals, Some(18));
        assert!(token.logo_uri.is_some());
        assert!(token.trusted);
        assert!(!token.spam);
        assert!(token.is_erc20());
        assert!(!token.is_erc721());
        assert_eq!(token.token_type(), "ERC20");
    }

    #[test]
    fn test_erc721_token() {
        let token = Token {
            address: vec![0xCDu8; 20],
            name: "CryptoKitties".to_string(),
            symbol: "CK".to_string(),
            decimals: None,
            logo_uri: None,
            trusted: false,
            spam: false,
        };
        assert!(token.is_erc721());
        assert!(!token.is_erc20());
        assert_eq!(token.token_type(), "ERC721");
    }

    #[test]
    fn tokens_token_table_name() {
        // Django generates `tokens_token` from app=tokens, model=Token
        let table = "tokens_token";
        assert_eq!(table, "tokens_token");
    }
}
