-- Account Abstraction (ERC-4337) tables
-- Matches Django schema from account_abstraction app (migrations 0001-0005)

CREATE TABLE IF NOT EXISTS account_abstraction_useroperation (
    hash                        BYTEA       PRIMARY KEY,  -- Keccak256, 32 bytes
    ethereum_tx_id              BYTEA       REFERENCES history_ethereumtx(tx_hash) ON DELETE CASCADE,
    sender                      BYTEA       NOT NULL,     -- 20 bytes, indexed
    nonce                       NUMERIC(80,0) NOT NULL,
    init_code                   BYTEA,
    call_data                   BYTEA,
    call_gas_limit              NUMERIC(80,0) NOT NULL,
    verification_gas_limit      NUMERIC(80,0) NOT NULL,
    pre_verification_gas        NUMERIC(80,0) NOT NULL,
    max_fee_per_gas             NUMERIC(80,0) NOT NULL,
    max_priority_fee_per_gas    NUMERIC(80,0) NOT NULL,
    paymaster                   BYTEA,                    -- 20 bytes, nullable, indexed
    paymaster_data              BYTEA,
    signature                   BYTEA,
    entry_point                 BYTEA       NOT NULL      -- 20 bytes, indexed
);

CREATE INDEX IF NOT EXISTS idx_userop_sender ON account_abstraction_useroperation (sender);
CREATE INDEX IF NOT EXISTS idx_userop_paymaster ON account_abstraction_useroperation (paymaster);
CREATE INDEX IF NOT EXISTS idx_userop_entry_point ON account_abstraction_useroperation (entry_point);
CREATE INDEX IF NOT EXISTS account_abs_sender_663a75_idx ON account_abstraction_useroperation (sender, nonce DESC);

CREATE TABLE IF NOT EXISTS account_abstraction_useroperationreceipt (
    id                  BIGSERIAL   PRIMARY KEY,
    user_operation_id   BYTEA       NOT NULL UNIQUE REFERENCES account_abstraction_useroperation(hash) ON DELETE CASCADE,
    actual_gas_cost     NUMERIC(80,0) NOT NULL,
    actual_gas_used     NUMERIC(80,0) NOT NULL,
    success             BOOLEAN     NOT NULL,
    reason              VARCHAR(256) NOT NULL DEFAULT '',
    deposited           NUMERIC(80,0) NOT NULL
);

CREATE TABLE IF NOT EXISTS account_abstraction_safeoperation (
    hash                BYTEA       PRIMARY KEY,  -- Keccak256, 32 bytes
    created             TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    modified            TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    user_operation_id   BYTEA       NOT NULL UNIQUE REFERENCES account_abstraction_useroperation(hash) ON DELETE CASCADE,
    valid_after         TIMESTAMPTZ,
    valid_until         TIMESTAMPTZ,
    module_address      BYTEA       NOT NULL      -- 20 bytes, indexed
);

CREATE INDEX IF NOT EXISTS idx_safeop_module_address ON account_abstraction_safeoperation (module_address);

CREATE TABLE IF NOT EXISTS account_abstraction_safeoperationconfirmation (
    id                  BIGSERIAL   PRIMARY KEY,
    created             TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    modified            TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    safe_operation_id   BYTEA       NOT NULL REFERENCES account_abstraction_safeoperation(hash) ON DELETE CASCADE,
    owner               BYTEA       NOT NULL,     -- 20 bytes
    signature           VARCHAR(5000),
    signature_type      SMALLINT    NOT NULL,
    UNIQUE (safe_operation_id, owner)
);

CREATE INDEX IF NOT EXISTS idx_safeopconf_sig_type ON account_abstraction_safeoperationconfirmation (signature_type);
