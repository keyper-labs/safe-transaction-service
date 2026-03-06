-- Safe Messages tables (Phase 7A)
-- Mirrors Django's safe_messages app models.

CREATE TABLE IF NOT EXISTS history_safemessage (
    message_hash    BYTEA       PRIMARY KEY,  -- 32 bytes, keccak256 of EIP-712 message
    safe            BYTEA       NOT NULL REFERENCES history_safecontract(address) ON DELETE CASCADE,
    message         JSONB       NOT NULL,     -- arbitrary EIP-712 typed data or EIP-191 string
    proposed_by     BYTEA       NOT NULL,     -- 20 bytes, address that created it
    safe_app_id     INT,                      -- optional Safe app identifier
    origin          JSONB       NOT NULL DEFAULT '{}',
    created         TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    modified        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS history_safemessageconfirmation (
    id              BIGSERIAL   PRIMARY KEY,
    message_hash    BYTEA       NOT NULL REFERENCES history_safemessage(message_hash) ON DELETE CASCADE,
    owner           BYTEA       NOT NULL,     -- 20 bytes
    signature       BYTEA       NOT NULL,
    signature_type  SMALLINT    NOT NULL DEFAULT 0,
    created         TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    modified        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (message_hash, owner)
);

CREATE INDEX IF NOT EXISTS history_safemessage_safe_idx ON history_safemessage (safe);
CREATE INDEX IF NOT EXISTS history_safemessageconfirmation_message_hash_idx ON history_safemessageconfirmation (message_hash);
