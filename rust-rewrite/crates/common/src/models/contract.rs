/// Maps to the `contracts_contract` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Contract {
    pub address: Vec<u8>,                   // BYTEA 20 bytes, PK
    pub name: String,                       // VARCHAR(200)
    pub display_name: String,               // VARCHAR(200)
    pub logo: String,                       // VARCHAR(200) — file path or empty
    pub contract_abi_id: Option<i32>,       // FK → contracts_contractabi
    pub trusted_for_delegate_call: bool,
}

/// Maps to the `contracts_contractabi` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ContractAbi {
    pub id: i32,
    pub abi: serde_json::Value,             // JSONB
    pub description: String,                // VARCHAR(200)
    pub relevance: i16,                     // SMALLINT
    pub abi_hash: Option<Vec<u8>>,          // BYTEA 32 bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_construct() {
        let c = Contract {
            address: vec![0xAB; 20],
            name: "Gnosis Safe".to_string(),
            display_name: "Safe".to_string(),
            logo: "".to_string(),
            contract_abi_id: Some(1),
            trusted_for_delegate_call: false,
        };
        assert_eq!(c.address.len(), 20);
        assert_eq!(c.name, "Gnosis Safe");
    }

    #[test]
    fn contract_abi_construct() {
        let abi = ContractAbi {
            id: 1,
            abi: serde_json::json!([{"type": "function", "name": "transfer"}]),
            description: "ERC20".to_string(),
            relevance: 100,
            abi_hash: Some(vec![0x01; 32]),
        };
        assert_eq!(abi.id, 1);
        assert_eq!(abi.relevance, 100);
    }
}
