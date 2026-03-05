use crate::errors::SafeProtocolError;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum SafeVersion {
    V0_0_1, // < 1.0.0
    V1_0_0, // 1.0.0 - 1.2.x
    V1_3_0, // 1.3.0 - 1.3.x
    V1_4_1, // >= 1.4.1
}

impl SafeVersion {
    /// Parse a version string like "1.3.0", "1.3.0+L2", "0.0.1"
    pub fn from_str(s: &str) -> Result<Self, SafeProtocolError> {
        // Strip suffixes like +L2, -alpha
        let base = s.split('+').next().unwrap_or(s);
        let base = base.split('-').next().unwrap_or(base);
        let parts: Vec<u64> = base.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        match (
            parts.first().copied().unwrap_or(0),
            parts.get(1).copied().unwrap_or(0),
            parts.get(2).copied().unwrap_or(0),
        ) {
            (v, _, _) if v == 0 => Ok(SafeVersion::V0_0_1),
            (1, m, _) if m < 3 => Ok(SafeVersion::V1_0_0),
            (1, 3, _) => Ok(SafeVersion::V1_3_0),
            (1, m, _) if m >= 4 => Ok(SafeVersion::V1_4_1),
            (v, _, _) if v >= 2 => Ok(SafeVersion::V1_4_1),
            _ => Err(SafeProtocolError::VersionParse(s.to_string())),
        }
    }

    /// Chain ID is included in domain separator for Safe >= 1.3.0
    pub fn includes_chain_id(&self) -> bool {
        matches!(self, SafeVersion::V1_3_0 | SafeVersion::V1_4_1)
    }

    /// Safe >= 1.0.0 renamed dataGas to baseGas
    pub fn uses_base_gas(&self) -> bool {
        !matches!(self, SafeVersion::V0_0_1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_strings() {
        assert_eq!(
            SafeVersion::from_str("0.0.1").unwrap(),
            SafeVersion::V0_0_1
        );
        assert_eq!(
            SafeVersion::from_str("1.0.0").unwrap(),
            SafeVersion::V1_0_0
        );
        assert_eq!(
            SafeVersion::from_str("1.1.1").unwrap(),
            SafeVersion::V1_0_0
        );
        assert_eq!(
            SafeVersion::from_str("1.3.0").unwrap(),
            SafeVersion::V1_3_0
        );
        assert_eq!(
            SafeVersion::from_str("1.3.0+L2").unwrap(),
            SafeVersion::V1_3_0
        );
        assert_eq!(
            SafeVersion::from_str("1.4.1").unwrap(),
            SafeVersion::V1_4_1
        );
    }

    #[test]
    fn chain_id_flags() {
        assert!(!SafeVersion::V0_0_1.includes_chain_id());
        assert!(!SafeVersion::V1_0_0.includes_chain_id());
        assert!(SafeVersion::V1_3_0.includes_chain_id());
        assert!(SafeVersion::V1_4_1.includes_chain_id());
    }

    #[test]
    fn base_gas_flags() {
        assert!(!SafeVersion::V0_0_1.uses_base_gas());
        assert!(SafeVersion::V1_0_0.uses_base_gas());
        assert!(SafeVersion::V1_3_0.uses_base_gas());
        assert!(SafeVersion::V1_4_1.uses_base_gas());
    }

    #[test]
    fn version_ordering() {
        assert!(SafeVersion::V0_0_1 < SafeVersion::V1_0_0);
        assert!(SafeVersion::V1_0_0 < SafeVersion::V1_3_0);
        assert!(SafeVersion::V1_3_0 < SafeVersion::V1_4_1);
    }

    #[test]
    fn future_versions_map_to_latest() {
        assert_eq!(
            SafeVersion::from_str("2.0.0").unwrap(),
            SafeVersion::V1_4_1
        );
        assert_eq!(
            SafeVersion::from_str("1.5.0").unwrap(),
            SafeVersion::V1_4_1
        );
    }

    #[test]
    fn parse_version_with_l2_suffix() {
        assert_eq!(
            SafeVersion::from_str("1.3.0+L2").unwrap(),
            SafeVersion::V1_3_0
        );
        assert_eq!(
            SafeVersion::from_str("1.4.1+L2").unwrap(),
            SafeVersion::V1_4_1
        );
    }

    #[test]
    fn parse_version_with_alpha_suffix() {
        // Python uses `Version(Version(s).base_version)` to strip suffixes
        assert_eq!(
            SafeVersion::from_str("1.3.0-alpha").unwrap(),
            SafeVersion::V1_3_0
        );
    }

    #[test]
    fn v1_2_x_maps_to_v1_0_0() {
        assert_eq!(
            SafeVersion::from_str("1.2.0").unwrap(),
            SafeVersion::V1_0_0
        );
        assert_eq!(
            SafeVersion::from_str("1.2.9").unwrap(),
            SafeVersion::V1_0_0
        );
    }

    #[test]
    fn v1_3_x_maps_to_v1_3_0() {
        assert_eq!(
            SafeVersion::from_str("1.3.0").unwrap(),
            SafeVersion::V1_3_0
        );
        assert_eq!(
            SafeVersion::from_str("1.3.1").unwrap(),
            SafeVersion::V1_3_0
        );
        assert_eq!(
            SafeVersion::from_str("1.3.99").unwrap(),
            SafeVersion::V1_3_0
        );
    }

    #[test]
    fn v0_x_maps_to_v0_0_1() {
        assert_eq!(
            SafeVersion::from_str("0.1.0").unwrap(),
            SafeVersion::V0_0_1
        );
        assert_eq!(
            SafeVersion::from_str("0.99.99").unwrap(),
            SafeVersion::V0_0_1
        );
    }

    // ── Ported from Python test_tx_is_version_breaking_signatures ────────

    /// Check if migrating between two Safe versions crosses a signature-breaking
    /// boundary (1.0.0 or 1.3.0). Mirrors Python's
    /// `SafeTxProcessor.is_version_breaking_signatures`.
    fn is_version_breaking_signatures(old: &str, new: &str) -> bool {
        let old_v = SafeVersion::from_str(old).unwrap();
        let new_v = SafeVersion::from_str(new).unwrap();
        let (lo, hi) = if new_v < old_v {
            (new_v, old_v)
        } else {
            (old_v, new_v)
        };
        // Breaking boundaries: V0_0_1 -> V1_0_0 (baseGas rename) and
        // V1_0_0 -> V1_3_0 (chainId added).
        // A migration breaks signatures if it crosses either boundary.
        if lo < SafeVersion::V1_0_0 && hi >= SafeVersion::V1_0_0 {
            return true;
        }
        if lo < SafeVersion::V1_3_0 && hi >= SafeVersion::V1_3_0 {
            return true;
        }
        false
    }

    #[test]
    fn version_breaking_signatures_forward() {
        // Python: assertTrue cases
        assert!(is_version_breaking_signatures("0.0.1", "1.1.1"));
        assert!(is_version_breaking_signatures("0.0.1", "1.3.0"));
        assert!(is_version_breaking_signatures("0.0.1", "1.4.0"));
        assert!(is_version_breaking_signatures("1.0.0", "1.3.0"));
        assert!(is_version_breaking_signatures("1.1.1", "1.3.0"));
        assert!(is_version_breaking_signatures("1.2.0", "1.3.0"));
        assert!(is_version_breaking_signatures("1.2.1", "1.4.0"));
        // Python: assertFalse cases
        assert!(!is_version_breaking_signatures("1.0.0", "1.2.2"));
        assert!(!is_version_breaking_signatures("1.1.0", "1.2.0"));
        assert!(!is_version_breaking_signatures("0.0.1", "0.9.0"));
    }

    #[test]
    fn version_breaking_signatures_reversed() {
        // Python verifies the function is symmetric (swaps automatically)
        assert!(is_version_breaking_signatures("1.1.1", "0.0.1"));
        assert!(is_version_breaking_signatures("1.3.0", "0.0.1"));
        assert!(is_version_breaking_signatures("1.3.0", "1.0.0"));
        assert!(is_version_breaking_signatures("1.3.0", "1.1.1"));
        assert!(is_version_breaking_signatures("1.3.0", "1.2.0"));
        assert!(is_version_breaking_signatures("1.4.0", "1.2.1"));
        assert!(!is_version_breaking_signatures("1.2.2", "1.0.0"));
        assert!(!is_version_breaking_signatures("1.2.0", "1.1.0"));
        assert!(!is_version_breaking_signatures("0.9.0", "0.0.1"));
    }
}
