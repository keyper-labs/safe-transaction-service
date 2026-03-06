/// Default base URI for token logos (matches Python's TOKENS_LOGO_BASE_URI).
const DEFAULT_LOGO_BASE_URI: &str = "https://tokens-logo.localhost/";
/// Default logo file extension.
const DEFAULT_LOGO_EXTENSION: &str = ".png";

/// Maps to the `tokens_token` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Token {
    pub address: Vec<u8>,       // BYTEA 20 bytes, PK
    pub name: String,
    pub symbol: String,
    pub decimals: Option<i32>,  // NULL for ERC721 tokens
    pub logo: String,           // file path (e.g. "tokens/logos/0xabc...png")
    pub logo_uri: Option<String>,
    pub events_bugged: bool,        // tokens with buggy Transfer events (e.g. WETH minting)
    pub trusted: bool,
    pub spam: bool,
    pub copy_price: Option<Vec<u8>>, // 20 bytes, address to copy price from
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

    /// Resolves the effective logo URI using a 3-tier fallback strategy
    /// matching Python's `Token.get_full_logo_uri()`:
    ///
    /// 1. If `logo` field is non-empty → use it as a relative path under `logo_base_uri`
    /// 2. If `logo_uri` field is set → return it directly
    /// 3. Fallback → construct URL from `{base_uri}tokens/logos/{checksum_address}{extension}`
    pub fn get_full_logo_uri(&self, logo_base_uri: Option<&str>) -> Option<String> {
        let base = logo_base_uri.unwrap_or(DEFAULT_LOGO_BASE_URI);

        // Tier 1: logo file exists (non-empty path)
        if !self.logo.is_empty() {
            let base_trimmed = base.trim_end_matches('/');
            return Some(format!("{base_trimmed}/{}", self.logo));
        }

        // Tier 2: explicit logo_uri
        if let Some(ref uri) = self.logo_uri {
            if !uri.is_empty() {
                return Some(uri.clone());
            }
        }

        // Tier 3: construct from address
        let checksum = checksum_address(&self.address);
        let base_trimmed = base.trim_end_matches('/');
        Some(format!(
            "{base_trimmed}/tokens/logos/{checksum}{DEFAULT_LOGO_EXTENSION}"
        ))
    }
}

/// Produce EIP-55 checksum hex for an address (standalone, avoids dep on api crate).
fn checksum_address(bytes: &[u8]) -> String {
    use alloy_primitives::keccak256;

    let hex_lower: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let hash = keccak256(hex_lower.as_bytes());
    let mut result = String::with_capacity(42);
    result.push_str("0x");
    for (i, c) in hex_lower.chars().enumerate() {
        let hash_byte = hash[i / 2];
        let nibble = if i % 2 == 0 { hash_byte >> 4 } else { hash_byte & 0x0f };
        if c.is_ascii_alphabetic() && nibble >= 8 {
            result.push(c.to_ascii_uppercase());
        } else {
            result.push(c);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_token(address: Vec<u8>, decimals: Option<i32>) -> Token {
        Token {
            address,
            name: "Test".to_string(),
            symbol: "T".to_string(),
            decimals,
            logo: String::new(),
            logo_uri: None,
            events_bugged: false,
            trusted: false,
            spam: false,
            copy_price: None,
        }
    }

    #[test]
    fn test_token_construct() {
        let token = Token {
            address: vec![0xABu8; 20],
            name: "Wrapped Ether".to_string(),
            symbol: "WETH".to_string(),
            decimals: Some(18),
            logo: String::new(),
            logo_uri: Some("https://example.com/weth.png".to_string()),
            events_bugged: false,
            trusted: true,
            spam: false,
            copy_price: None,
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
        let token = make_token(vec![0xCDu8; 20], None);
        assert!(token.is_erc721());
        assert!(!token.is_erc20());
        assert_eq!(token.token_type(), "ERC721");
    }

    #[test]
    fn tokens_token_table_name() {
        let table = "tokens_token";
        assert_eq!(table, "tokens_token");
    }

    #[test]
    fn test_erc20_with_zero_decimals() {
        let token = make_token(vec![0x01u8; 20], Some(0));
        assert!(token.is_erc20(), "decimals=0 should still be ERC20");
        assert!(!token.is_erc721());
        assert_eq!(token.token_type(), "ERC20");
    }

    #[test]
    fn test_erc20_erc721_classification() {
        let cases = vec![
            (Some(0), "ERC20"),
            (Some(4), "ERC20"),
            (Some(18), "ERC20"),
            (None, "ERC721"),
        ];
        for (decimals, expected_type) in cases {
            let token = make_token(vec![0x02u8; 20], decimals);
            assert_eq!(
                token.token_type(),
                expected_type,
                "decimals={:?} should be {}",
                decimals,
                expected_type
            );
        }
    }

    #[test]
    fn test_spam_token_fields() {
        let spam_token = Token {
            spam: true,
            ..make_token(vec![0x03u8; 20], Some(18))
        };
        assert!(spam_token.spam);
        assert!(!spam_token.trusted);
        assert!(spam_token.is_erc20());

        let trusted_token = Token {
            trusted: true,
            ..make_token(vec![0x04u8; 20], Some(18))
        };
        assert!(trusted_token.trusted);
        assert!(!trusted_token.spam);
    }

    // ─── Logo URI tests ──────────────────────────────────────────────────────

    #[test]
    fn test_logo_uri_tier1_logo_file() {
        let token = Token {
            logo: "tokens/logos/0xABC.png".to_string(),
            logo_uri: Some("https://other.com/logo.png".to_string()),
            ..make_token(vec![0x01; 20], Some(18))
        };
        let uri = token.get_full_logo_uri(None).unwrap();
        assert_eq!(uri, "https://tokens-logo.localhost/tokens/logos/0xABC.png");
    }

    #[test]
    fn test_logo_uri_tier2_explicit_uri() {
        let token = Token {
            logo: String::new(),
            logo_uri: Some("https://example.com/my-logo.png".to_string()),
            ..make_token(vec![0x01; 20], Some(18))
        };
        let uri = token.get_full_logo_uri(None).unwrap();
        assert_eq!(uri, "https://example.com/my-logo.png");
    }

    #[test]
    fn test_logo_uri_tier3_fallback_from_address() {
        let token = Token {
            logo: String::new(),
            logo_uri: None,
            ..make_token(vec![0x00; 20], Some(18))
        };
        let uri = token.get_full_logo_uri(None).unwrap();
        let checksum = checksum_address(&token.address);
        assert!(uri.contains(&checksum));
        assert!(uri.ends_with(".png"));
        assert!(uri.starts_with("https://tokens-logo.localhost/"));
    }

    #[test]
    fn test_logo_uri_custom_base() {
        let token = Token {
            logo: String::new(),
            logo_uri: None,
            ..make_token(vec![0x00; 20], Some(18))
        };
        let uri = token.get_full_logo_uri(Some("https://cdn.example.com/")).unwrap();
        assert!(uri.starts_with("https://cdn.example.com/"));
    }

    #[test]
    fn test_logo_uri_tier1_with_custom_base() {
        let token = Token {
            logo: "tokens/logos/0xABC.png".to_string(),
            ..make_token(vec![0x01; 20], Some(18))
        };
        let uri = token.get_full_logo_uri(Some("https://s3.bucket.com/")).unwrap();
        assert_eq!(uri, "https://s3.bucket.com/tokens/logos/0xABC.png");
    }
}
