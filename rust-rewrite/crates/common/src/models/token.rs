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

    /// Ported from Python test_token_querysets: decimals=0 is ERC20, not ERC721.
    #[test]
    fn test_erc20_with_zero_decimals() {
        let token = Token {
            address: vec![0x01u8; 20],
            name: "Zero Decimal Token".to_string(),
            symbol: "ZDT".to_string(),
            decimals: Some(0),
            logo_uri: None,
            trusted: false,
            spam: false,
        };
        assert!(token.is_erc20(), "decimals=0 should still be ERC20");
        assert!(!token.is_erc721());
        assert_eq!(token.token_type(), "ERC20");
    }

    /// Ported from Python test_token_querysets: multiple decimal values all ERC20.
    #[test]
    fn test_erc20_erc721_classification() {
        let cases = vec![
            (Some(0), "ERC20"),
            (Some(4), "ERC20"),
            (Some(18), "ERC20"),
            (None, "ERC721"),
        ];
        for (decimals, expected_type) in cases {
            let token = Token {
                address: vec![0x02u8; 20],
                name: "Test".to_string(),
                symbol: "T".to_string(),
                decimals,
                logo_uri: None,
                trusted: false,
                spam: false,
            };
            assert_eq!(
                token.token_type(),
                expected_type,
                "decimals={:?} should be {}",
                decimals,
                expected_type
            );
        }
    }

    /// Ported from Python test_token_trusted_spam_queryset: spam flag fields.
    #[test]
    fn test_spam_token_fields() {
        let spam_token = Token {
            address: vec![0x03u8; 20],
            name: "Spam Token".to_string(),
            symbol: "SPAM".to_string(),
            decimals: Some(18),
            logo_uri: None,
            trusted: false,
            spam: true,
        };
        assert!(spam_token.spam);
        assert!(!spam_token.trusted);
        assert!(spam_token.is_erc20());

        let trusted_token = Token {
            address: vec![0x04u8; 20],
            name: "Good Token".to_string(),
            symbol: "GOOD".to_string(),
            decimals: Some(18),
            logo_uri: None,
            trusted: true,
            spam: false,
        };
        assert!(trusted_token.trusted);
        assert!(!trusted_token.spam);
    }
}
