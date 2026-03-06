-- Token metadata table (mirrors Django tokens.Token model)
CREATE TABLE IF NOT EXISTS tokens_token (
    address     BYTEA       PRIMARY KEY,
    name        TEXT        NOT NULL DEFAULT '',
    symbol      TEXT        NOT NULL DEFAULT '',
    decimals    INTEGER,
    logo        TEXT        NOT NULL DEFAULT '',  -- file path (e.g. "tokens/logos/0xabc...png")
    logo_uri    TEXT,                             -- explicit URL override
    trusted     BOOLEAN     NOT NULL DEFAULT FALSE,
    spam        BOOLEAN     NOT NULL DEFAULT FALSE
);

CREATE INDEX IF NOT EXISTS tokens_token_trusted_idx ON tokens_token (trusted) WHERE trusted = TRUE;
