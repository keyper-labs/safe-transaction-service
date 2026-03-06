-- Phase 6.2: Contract ABI storage tables (matches Django contracts app schema)

CREATE TABLE IF NOT EXISTS contracts_contractabi (
    id          SERIAL      PRIMARY KEY,
    abi         JSONB       NOT NULL,
    description VARCHAR(200) NOT NULL DEFAULT '',
    relevance   SMALLINT    NOT NULL DEFAULT 100,
    abi_hash    BYTEA       UNIQUE   -- 32 bytes, keccak256 of compact JSON
);

CREATE TABLE IF NOT EXISTS contracts_contract (
    address                     BYTEA       PRIMARY KEY,  -- 20 bytes
    name                        VARCHAR(200) NOT NULL DEFAULT '',
    display_name                VARCHAR(200) NOT NULL DEFAULT '',
    logo                        VARCHAR(200) NOT NULL DEFAULT '',
    contract_abi_id             INTEGER     REFERENCES contracts_contractabi(id) ON DELETE SET NULL,
    trusted_for_delegate_call   BOOLEAN     NOT NULL DEFAULT FALSE
);

CREATE INDEX IF NOT EXISTS contracts_contract_abi_id_idx
    ON contracts_contract (contract_abi_id);
