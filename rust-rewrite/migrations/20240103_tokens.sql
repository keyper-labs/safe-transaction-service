-- Token metadata table (mirrors Django tokens.Token model)
CREATE TABLE IF NOT EXISTS tokens_token (
    address     BYTEA       PRIMARY KEY,
    name        TEXT        NOT NULL DEFAULT '',
    symbol      TEXT        NOT NULL DEFAULT '',
    decimals    INTEGER,
    logo        TEXT        NOT NULL DEFAULT '',  -- file path (e.g. "tokens/logos/0xabc...png")
    logo_uri    TEXT,                             -- explicit URL override
    events_bugged BOOLEAN   NOT NULL DEFAULT FALSE, -- tokens with buggy Transfer events (e.g. WETH minting)
    trusted     BOOLEAN     NOT NULL DEFAULT FALSE,
    spam        BOOLEAN     NOT NULL DEFAULT FALSE,
    copy_price  BYTEA                               -- 20 bytes, address to copy price from
);

CREATE INDEX IF NOT EXISTS tokens_token_trusted_idx ON tokens_token (trusted) WHERE trusted = TRUE;
CREATE INDEX IF NOT EXISTS token_events_bugged_idx ON tokens_token (events_bugged) WHERE events_bugged = TRUE;
CREATE INDEX IF NOT EXISTS token_spam_idx ON tokens_token (spam) WHERE spam = TRUE;
