-- =============================================================================
-- History schema for the Safe Transaction Service Rust rewrite
--
-- This migration creates the exact PostgreSQL schema that the Django ORM produces
-- after applying all 98 migrations in the Python service located at:
--   safe_transaction_service/history/
--
-- Python model source of truth:
--   safe_transaction_service/history/models.py
--
-- Key type mappings:
--   EthereumAddressBinaryField  -> BYTEA (20 raw bytes)
--   Keccak256Field / Sha3HashField -> BYTEA (32 raw bytes)
--   HexV2Field                  -> BYTEA
--   Uint256Field                -> NUMERIC(80, 0)
--   ArrayField(EthereumAddressBinaryField()) -> BYTEA[]
--   ArrayField(JSONField())     -> JSONB[]
--   models.BinaryField          -> BYTEA
--   models.DateTimeField        -> TIMESTAMPTZ
--   TimeStampedModel            -> adds created TIMESTAMPTZ NOT NULL, modified TIMESTAMPTZ NOT NULL
--
-- Table naming: history_{model_class_name_lowercase}
-- Note: Django typos preserved:
--   history_safelaststatus   (not safelaststatus)
--   history_saferelevanttransaction (not saferelevant*a*transaction)
-- =============================================================================

-- =============================================================================
-- 1. history_ethereumblock
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_ethereumblock (
    number          INTEGER      PRIMARY KEY,
    gas_limit       NUMERIC(80, 0) NOT NULL,
    gas_used        NUMERIC(80, 0) NOT NULL,
    timestamp       TIMESTAMPTZ  NOT NULL,
    block_hash      BYTEA        NOT NULL,
    parent_hash     BYTEA        NOT NULL,
    confirmed       BOOLEAN      NOT NULL DEFAULT FALSE
);

-- Unique constraints on hash fields
ALTER TABLE history_ethereumblock
    ADD CONSTRAINT history_ethereumblock_block_hash_key UNIQUE (block_hash);

ALTER TABLE history_ethereumblock
    ADD CONSTRAINT history_ethereumblock_parent_hash_key UNIQUE (parent_hash);

-- Index for timestamp (used by ordering queries)
CREATE INDEX IF NOT EXISTS history_ethereumblock_timestamp_idx
    ON history_ethereumblock (timestamp);

-- Partial index for unconfirmed blocks (reorg detection)
-- Named exactly as Django generates it (migration 0092 recreates this)
CREATE INDEX IF NOT EXISTS history_block_confirmed_idx
    ON history_ethereumblock (number)
    WHERE confirmed = FALSE;


-- =============================================================================
-- 2. history_ethereumtx  (extends TimeStampedModel)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_ethereumtx (
    tx_hash                  BYTEA        PRIMARY KEY,  -- 32 bytes, Keccak256Field
    block_id                 INTEGER      NULL REFERENCES history_ethereumblock(number) ON DELETE CASCADE,
    gas_used                 NUMERIC(80, 0) NULL,
    status                   INTEGER      NULL,
    logs                     JSONB[]      NULL,         -- ArrayField(JSONField())
    transaction_index        INTEGER      NULL,
    _from                    BYTEA        NULL,         -- 20 bytes, EthereumAddressBinaryField
    gas                      NUMERIC(80, 0) NOT NULL,
    gas_price                NUMERIC(80, 0) NOT NULL,
    max_fee_per_gas          NUMERIC(80, 0) NULL,
    max_priority_fee_per_gas NUMERIC(80, 0) NULL,
    data                     BYTEA        NULL,
    nonce                    NUMERIC(80, 0) NOT NULL,
    "to"                     BYTEA        NULL,         -- 20 bytes, EthereumAddressBinaryField
    value                    NUMERIC(80, 0) NOT NULL,
    type                     SMALLINT     NOT NULL DEFAULT 0,
    -- TimeStampedModel fields
    created                  TIMESTAMPTZ  NOT NULL,
    modified                 TIMESTAMPTZ  NOT NULL
);

-- Indexes on history_ethereumtx
CREATE INDEX IF NOT EXISTS history_ethereumtx_block_id_idx
    ON history_ethereumtx (block_id);

CREATE INDEX IF NOT EXISTS history_ethereumtx_status_idx
    ON history_ethereumtx (status);

CREATE INDEX IF NOT EXISTS history_ethereumtx__from_idx
    ON history_ethereumtx (_from);

CREATE INDEX IF NOT EXISTS history_ethereumtx_to_idx
    ON history_ethereumtx ("to");


-- =============================================================================
-- 3. history_proxyfactory  (MonitoredAddress)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_proxyfactory (
    address              BYTEA   PRIMARY KEY,  -- 20 bytes
    initial_block_number INTEGER NOT NULL DEFAULT 0,
    tx_block_number      INTEGER NULL
);

CREATE INDEX IF NOT EXISTS history_proxyfactory_tx_block_number_idx
    ON history_proxyfactory (tx_block_number);


-- =============================================================================
-- 4. history_safemastercopy  (MonitoredAddress extended)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_safemastercopy (
    address              BYTEA        PRIMARY KEY,  -- 20 bytes
    initial_block_number INTEGER      NOT NULL DEFAULT 0,
    tx_block_number      INTEGER      NULL,
    version              VARCHAR(20)  NOT NULL,
    deployer             VARCHAR(50)  NOT NULL DEFAULT 'Safe',
    l2                   BOOLEAN      NOT NULL DEFAULT FALSE
);

CREATE INDEX IF NOT EXISTS history_safemastercopy_tx_block_number_idx
    ON history_safemastercopy (tx_block_number);


-- =============================================================================
-- 5. history_safecontract
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_safecontract (
    address         BYTEA       PRIMARY KEY,  -- 20 bytes
    ethereum_tx_id  BYTEA       NOT NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    created         TIMESTAMPTZ NOT NULL,
    modified        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    banned          BOOLEAN     NOT NULL DEFAULT FALSE
);

CREATE INDEX IF NOT EXISTS history_safecontract_created_idx
    ON history_safecontract (created);

CREATE INDEX IF NOT EXISTS history_safecontract_ethereum_tx_id_idx
    ON history_safecontract (ethereum_tx_id);

-- Partial index for banned safes
CREATE INDEX IF NOT EXISTS history_safe_banned_idx
    ON history_safecontract (banned)
    WHERE banned = TRUE;


-- =============================================================================
-- 6. history_internaltx
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_internaltx (
    id               BIGSERIAL    PRIMARY KEY,
    ethereum_tx_id   BYTEA        NOT NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    timestamp        TIMESTAMPTZ  NOT NULL,
    block_number     INTEGER      NOT NULL,
    _from            BYTEA        NULL,    -- 20 bytes; NULL for SELF-DESTRUCT
    gas              NUMERIC(80, 0) NOT NULL,
    data             BYTEA        NULL,    -- `input` for Call, `init` for Create
    "to"             BYTEA        NULL,    -- 20 bytes
    value            NUMERIC(80, 0) NOT NULL,
    gas_used         NUMERIC(80, 0) NOT NULL,
    contract_address BYTEA        NULL,    -- 20 bytes; for Create
    code             BYTEA        NULL,    -- Create
    output           BYTEA        NULL,    -- Call
    refund_address   BYTEA        NULL,    -- 20 bytes; for SELF-DESTRUCT
    tx_type          SMALLINT     NOT NULL,
    call_type        SMALLINT     NULL,    -- NULL when not a CALL type
    trace_address    VARCHAR(600) NOT NULL,
    error            VARCHAR(200) NULL
);

-- Unique constraint: one trace per (tx_hash, trace_address)
ALTER TABLE history_internaltx
    ADD CONSTRAINT unique_internal_tx_trace_address
    UNIQUE (ethereum_tx_id, trace_address);

-- General indexes
CREATE INDEX IF NOT EXISTS history_internaltx_timestamp_idx
    ON history_internaltx (timestamp);

CREATE INDEX IF NOT EXISTS history_internaltx_ethereum_tx_id_idx
    ON history_internaltx (ethereum_tx_id);

CREATE INDEX IF NOT EXISTS history_internaltx_contract_address_idx
    ON history_internaltx (contract_address);

-- Composite index on (_from, timestamp, id) — important for out-of-order processing
-- Named by Django as history_int__from_2301f6_idx (migration 0094)
CREATE INDEX IF NOT EXISTS history_int__from_2301f6_idx
    ON history_internaltx (_from, timestamp, id);

-- Partial index for incoming ether transfers (to, timestamp) with INCLUDE
-- Named history_internal_transfer_idx (migration 0074)
CREATE INDEX IF NOT EXISTS history_internal_transfer_idx
    ON history_internaltx ("to", timestamp)
    INCLUDE (ethereum_tx_id, block_number)
    WHERE call_type = 0 AND value > 0;

-- Partial index for outgoing ether transfers (_from, timestamp) with INCLUDE
-- Named history_internal_transfer_from (migration 0081)
CREATE INDEX IF NOT EXISTS history_internal_transfer_from
    ON history_internaltx (_from, timestamp)
    INCLUDE (ethereum_tx_id, block_number)
    WHERE call_type = 0 AND value > 0;


-- =============================================================================
-- 7. history_internaltxdecoded
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_internaltxdecoded (
    internal_tx_id  BIGINT       PRIMARY KEY REFERENCES history_internaltx(id) ON DELETE CASCADE,
    function_name   VARCHAR(256) NOT NULL,
    arguments       JSONB        NOT NULL,
    processed       BOOLEAN      NOT NULL DEFAULT FALSE,
    -- Denormalized from internal_tx._from for efficient partial-index queries
    safe_address    BYTEA        NOT NULL   -- 20 bytes
);

-- Index on function_name (implicit from db_index=True on field)
CREATE INDEX IF NOT EXISTS history_internaltxdecoded_function_name_idx
    ON history_internaltxdecoded (function_name);

-- Partial index: unprocessed records (for pending scan)
-- Named history_decoded_processed_idx (migration 0094)
CREATE INDEX IF NOT EXISTS history_decoded_processed_idx
    ON history_internaltxdecoded (internal_tx_id)
    WHERE processed = FALSE;

-- Partial index: processed records (for detecting out-of-order transactions)
-- Named history_decoded_not_proc_idx (migration 0094)
CREATE INDEX IF NOT EXISTS history_decoded_not_proc_idx
    ON history_internaltxdecoded (internal_tx_id)
    WHERE processed = TRUE;

-- Partial index: by safe_address for unprocessed (pending_for_safe query)
-- Named history_decoded_pending_idx (migration 0096)
CREATE INDEX IF NOT EXISTS history_decoded_pending_idx
    ON history_internaltxdecoded (safe_address)
    WHERE processed = FALSE;

-- Partial index: by safe_address for setup function (Safe initialization check)
-- Named history_decoded_setup_idx (migration 0098)
CREATE INDEX IF NOT EXISTS history_decoded_setup_idx
    ON history_internaltxdecoded (safe_address)
    WHERE function_name = 'setup';


-- =============================================================================
-- 8. history_multisigtransaction  (extends TimeStampedModel)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_multisigtransaction (
    safe_tx_hash         BYTEA          PRIMARY KEY,  -- 32 bytes, Keccak256Field
    safe                 BYTEA          NOT NULL,      -- 20 bytes
    proposer             BYTEA          NULL,          -- 20 bytes
    proposed_by_delegate BYTEA          NULL,          -- 20 bytes
    ethereum_tx_id       BYTEA          NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE SET NULL,
    "to"                 BYTEA          NULL,          -- 20 bytes
    value                NUMERIC(80, 0) NOT NULL,
    data                 BYTEA          NULL,
    operation            SMALLINT       NOT NULL,
    safe_tx_gas          NUMERIC(80, 0) NOT NULL,
    base_gas             NUMERIC(80, 0) NOT NULL,
    gas_price            NUMERIC(80, 0) NOT NULL,
    gas_token            BYTEA          NULL,          -- 20 bytes
    refund_receiver      BYTEA          NULL,          -- 20 bytes
    signatures           BYTEA          NULL,
    nonce                NUMERIC(80, 0) NOT NULL,
    failed               BOOLEAN        NULL,
    origin               JSONB          NOT NULL DEFAULT '{}',
    trusted              BOOLEAN        NOT NULL DEFAULT FALSE,
    -- TimeStampedModel fields
    created              TIMESTAMPTZ    NOT NULL,
    modified             TIMESTAMPTZ    NOT NULL
);

-- Individual field indexes
CREATE INDEX IF NOT EXISTS history_multisigtransaction_safe_idx
    ON history_multisigtransaction (safe);

CREATE INDEX IF NOT EXISTS history_multisigtransaction_to_idx
    ON history_multisigtransaction ("to");

CREATE INDEX IF NOT EXISTS history_multisigtransaction_nonce_idx
    ON history_multisigtransaction (nonce);

CREATE INDEX IF NOT EXISTS history_multisigtransaction_failed_idx
    ON history_multisigtransaction (failed);

CREATE INDEX IF NOT EXISTS history_multisigtransaction_trusted_idx
    ON history_multisigtransaction (trusted);

CREATE INDEX IF NOT EXISTS history_multisigtransaction_ethereum_tx_id_idx
    ON history_multisigtransaction (ethereum_tx_id);

-- Composite sort index (safe + nonce DESC + created DESC)
-- Named history_multisigtx_safe_sorted (from Meta.indexes)
CREATE INDEX IF NOT EXISTS history_multisigtx_safe_sorted
    ON history_multisigtransaction (safe, nonce DESC, created DESC);


-- =============================================================================
-- 9. history_moduletransaction  (extends TimeStampedModel)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_moduletransaction (
    internal_tx_id  BIGINT         PRIMARY KEY REFERENCES history_internaltx(id) ON DELETE CASCADE,
    safe            BYTEA          NOT NULL,  -- 20 bytes
    module          BYTEA          NOT NULL,  -- 20 bytes
    "to"            BYTEA          NOT NULL,  -- 20 bytes
    value           NUMERIC(80, 0) NOT NULL,
    data            BYTEA          NULL,
    operation       SMALLINT       NOT NULL,
    failed          BOOLEAN        NOT NULL DEFAULT FALSE,
    -- TimeStampedModel fields
    created         TIMESTAMPTZ    NOT NULL,
    modified        TIMESTAMPTZ    NOT NULL
);

CREATE INDEX IF NOT EXISTS history_moduletransaction_module_idx
    ON history_moduletransaction (module);

CREATE INDEX IF NOT EXISTS history_moduletransaction_to_idx
    ON history_moduletransaction ("to");

-- Covering index for safe-sorted module tx queries
-- Named history_moduletransaction_safe (from Meta.indexes)
CREATE INDEX IF NOT EXISTS history_moduletransaction_safe
    ON history_moduletransaction (safe, created)
    INCLUDE (internal_tx_id);


-- =============================================================================
-- 10. history_multisigconfirmation  (extends TimeStampedModel)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_multisigconfirmation (
    id                        BIGSERIAL   PRIMARY KEY,
    ethereum_tx_id            BYTEA       NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    multisig_transaction_id   BYTEA       NULL REFERENCES history_multisigtransaction(safe_tx_hash) ON DELETE CASCADE,
    multisig_transaction_hash BYTEA       NULL,  -- 32 bytes, denormalized
    owner                     BYTEA       NOT NULL,  -- 20 bytes
    signature                 BYTEA       NULL,      -- HexV2Field
    signature_type            SMALLINT    NOT NULL,
    -- TimeStampedModel fields
    created                   TIMESTAMPTZ NOT NULL,
    modified                  TIMESTAMPTZ NOT NULL
);

-- Unique per (multisig_transaction_hash, owner)
ALTER TABLE history_multisigconfirmation
    ADD CONSTRAINT unique_multisig_transaction_owner_confirmation
    UNIQUE (multisig_transaction_hash, owner);

CREATE INDEX IF NOT EXISTS history_multisigconfirmation_multisig_transaction_hash_idx
    ON history_multisigconfirmation (multisig_transaction_hash);

CREATE INDEX IF NOT EXISTS history_multisigconfirmation_signature_type_idx
    ON history_multisigconfirmation (signature_type);

CREATE INDEX IF NOT EXISTS history_multisigconfirmation_ethereum_tx_id_idx
    ON history_multisigconfirmation (ethereum_tx_id);

CREATE INDEX IF NOT EXISTS history_multisigconfirmation_multisig_transaction_id_idx
    ON history_multisigconfirmation (multisig_transaction_id);


-- =============================================================================
-- 11. history_safestatus  (SafeStatusBase; internal_tx is PK)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_safestatus (
    internal_tx_id  BIGINT         PRIMARY KEY REFERENCES history_internaltx(id) ON DELETE CASCADE,
    address         BYTEA          NOT NULL,   -- 20 bytes
    owners          BYTEA[]        NOT NULL,   -- ArrayField(EthereumAddressBinaryField())
    threshold       NUMERIC(80, 0) NOT NULL,
    nonce           NUMERIC(80, 0) NOT NULL DEFAULT 0,
    master_copy     BYTEA          NOT NULL,   -- 20 bytes
    fallback_handler BYTEA         NOT NULL,   -- 20 bytes
    guard           BYTEA          NULL,       -- 20 bytes
    enabled_modules BYTEA[]        NOT NULL DEFAULT '{}'
);

-- Unique constraint on (internal_tx_id, address)
ALTER TABLE history_safestatus
    ADD CONSTRAINT unique_safe_tx_address_status
    UNIQUE (internal_tx_id, address);

-- Index on (address) used by db_index=True
CREATE INDEX IF NOT EXISTS history_safestatus_address_idx
    ON history_safestatus (address);

-- Composite index on (address, nonce DESC)
CREATE INDEX IF NOT EXISTS history_safestatus_address_nonce_idx
    ON history_safestatus (address, nonce DESC);


-- =============================================================================
-- 12. history_safelaststatus  (SafeStatusBase; address is PK)
-- NOTE: Django typo preserved — "safelaststatus" not "safelaststatus"
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_safelaststatus (
    address          BYTEA          PRIMARY KEY,  -- 20 bytes
    internal_tx_id   BIGINT         NOT NULL UNIQUE REFERENCES history_internaltx(id) ON DELETE CASCADE,
    owners           BYTEA[]        NOT NULL,
    threshold        NUMERIC(80, 0) NOT NULL,
    nonce            NUMERIC(80, 0) NOT NULL DEFAULT 0,
    master_copy      BYTEA          NOT NULL,   -- 20 bytes
    fallback_handler BYTEA          NOT NULL,   -- 20 bytes
    guard            BYTEA          NULL,       -- 20 bytes
    enabled_modules  BYTEA[]        NOT NULL DEFAULT '{}'
);

-- GIN indexes for array containment queries
CREATE INDEX IF NOT EXISTS history_safelaststatus_owners_gin
    ON history_safelaststatus USING GIN (owners);

CREATE INDEX IF NOT EXISTS history_safelaststatus_enabled_modules_gin
    ON history_safelaststatus USING GIN (enabled_modules);


-- =============================================================================
-- 13. history_saferelevanttransaction
-- NOTE: Django typo preserved — "saferelevanttransaction" (Django lowercases SafeRelevantTransaction → double-t at the junction)
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_saferelevanttransaction (
    id              BIGSERIAL   PRIMARY KEY,
    timestamp       TIMESTAMPTZ NOT NULL,
    ethereum_tx_id  BYTEA       NOT NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    safe            BYTEA       NOT NULL  -- 20 bytes
);

-- Unique constraint (ethereum_tx_id, safe) — enforced by unique_together in Django
ALTER TABLE history_saferelevanttransaction
    ADD CONSTRAINT history_saferelevanttransaction_ethereum_tx_id_safe_key
    UNIQUE (ethereum_tx_id, safe);

-- Index for listing safe transactions sorted by timestamp
-- Named history_saf_safe_3768a5_idx (from migration 0086)
CREATE INDEX IF NOT EXISTS history_saf_safe_3768a5_idx
    ON history_saferelevanttransaction (safe, timestamp DESC);


-- =============================================================================
-- 14. history_erc20transfer
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_erc20transfer (
    id              BIGSERIAL      PRIMARY KEY,
    ethereum_tx_id  BYTEA          NOT NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    timestamp       TIMESTAMPTZ    NOT NULL,
    block_number    INTEGER        NOT NULL,
    address         BYTEA          NOT NULL,  -- 20 bytes, token address
    _from           BYTEA          NOT NULL,  -- 20 bytes
    "to"            BYTEA          NOT NULL,  -- 20 bytes
    log_index       INTEGER        NOT NULL,
    value           NUMERIC(80, 0) NOT NULL
);

-- Unique constraint on (ethereum_tx_id, log_index)
ALTER TABLE history_erc20transfer
    ADD CONSTRAINT unique_erc20_transfer_index
    UNIQUE (ethereum_tx_id, log_index);

-- Standard token transfer indexes (inherited from abstract TokenTransfer.Meta)
CREATE INDEX IF NOT EXISTS history_erc20transfer_address_idx
    ON history_erc20transfer (address);

CREATE INDEX IF NOT EXISTS history_erc20transfer__from_timestamp_idx
    ON history_erc20transfer (_from, timestamp);

CREATE INDEX IF NOT EXISTS history_erc20transfer_to_timestamp_idx
    ON history_erc20transfer ("to", timestamp);

-- Additional indexes added in migration 0088
CREATE INDEX IF NOT EXISTS history_erc__from_d88198_idx
    ON history_erc20transfer (_from, address);

CREATE INDEX IF NOT EXISTS history_erc_to_d39948_idx
    ON history_erc20transfer ("to", address);


-- =============================================================================
-- 15. history_erc721transfer
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_erc721transfer (
    id              BIGSERIAL      PRIMARY KEY,
    ethereum_tx_id  BYTEA          NOT NULL REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    timestamp       TIMESTAMPTZ    NOT NULL,
    block_number    INTEGER        NOT NULL,
    address         BYTEA          NOT NULL,  -- 20 bytes, token address
    _from           BYTEA          NOT NULL,  -- 20 bytes
    "to"            BYTEA          NOT NULL,  -- 20 bytes
    log_index       INTEGER        NOT NULL,
    token_id        NUMERIC(80, 0) NOT NULL
);

-- Unique constraint on (ethereum_tx_id, log_index)
ALTER TABLE history_erc721transfer
    ADD CONSTRAINT unique_erc721_transfer_index
    UNIQUE (ethereum_tx_id, log_index);

-- Standard token transfer indexes (inherited from abstract TokenTransfer.Meta)
CREATE INDEX IF NOT EXISTS history_erc721transfer_address_idx
    ON history_erc721transfer (address);

CREATE INDEX IF NOT EXISTS history_erc721transfer__from_timestamp_idx
    ON history_erc721transfer (_from, timestamp);

CREATE INDEX IF NOT EXISTS history_erc721transfer_to_timestamp_idx
    ON history_erc721transfer ("to", timestamp);

-- Additional indexes added in migration 0088
CREATE INDEX IF NOT EXISTS history_erc__from_d919fc_idx
    ON history_erc721transfer (_from, address);

CREATE INDEX IF NOT EXISTS history_erc_to_246e8e_idx
    ON history_erc721transfer ("to", address);


-- =============================================================================
-- 16. history_safecontractdelegate
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_safecontractdelegate (
    id               BIGSERIAL   PRIMARY KEY,
    safe_contract_id BYTEA       NULL REFERENCES history_safecontract(address) ON DELETE CASCADE,
    delegate         BYTEA       NOT NULL,  -- 20 bytes
    delegator        BYTEA       NOT NULL,  -- 20 bytes
    label            VARCHAR(50) NOT NULL,
    read             BOOLEAN     NOT NULL DEFAULT TRUE,
    write            BOOLEAN     NOT NULL DEFAULT TRUE,
    expiry_date      TIMESTAMPTZ NULL
);

-- Unique constraint: one delegation per (safe_contract, delegate, delegator)
ALTER TABLE history_safecontractdelegate
    ADD CONSTRAINT unique_safe_contract_delegate_delegator
    UNIQUE (safe_contract_id, delegate, delegator);

CREATE INDEX IF NOT EXISTS history_safecontractdelegate_delegate_idx
    ON history_safecontractdelegate (delegate);

CREATE INDEX IF NOT EXISTS history_safecontractdelegate_delegator_idx
    ON history_safecontractdelegate (delegator);

CREATE INDEX IF NOT EXISTS history_safecontractdelegate_expiry_date_idx
    ON history_safecontractdelegate (expiry_date);

CREATE INDEX IF NOT EXISTS history_safecontractdelegate_safe_contract_id_idx
    ON history_safecontractdelegate (safe_contract_id);


-- =============================================================================
-- 17. history_indexingstatus
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_indexingstatus (
    indexing_type   SMALLINT  PRIMARY KEY,
    block_number    INTEGER   NOT NULL
);

CREATE INDEX IF NOT EXISTS history_indexingstatus_block_number_idx
    ON history_indexingstatus (block_number);


-- =============================================================================
-- 18. history_chain
-- =============================================================================
CREATE TABLE IF NOT EXISTS history_chain (
    chain_id  BIGINT PRIMARY KEY
);
