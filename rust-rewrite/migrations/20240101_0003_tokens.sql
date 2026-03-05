-- Token metadata table (mirrors Django tokens.Token model)
CREATE TABLE IF NOT EXISTS tokens_token (
    address     BYTEA       PRIMARY KEY,
    name        TEXT        NOT NULL DEFAULT '',
    symbol      TEXT        NOT NULL DEFAULT '',
    decimals    INTEGER     NOT NULL DEFAULT 18,
    logo_uri    TEXT,
    trusted     BOOLEAN     NOT NULL DEFAULT FALSE,
    spam        BOOLEAN     NOT NULL DEFAULT FALSE
);

CREATE INDEX IF NOT EXISTS tokens_token_trusted_idx ON tokens_token (trusted) WHERE trusted = TRUE;
