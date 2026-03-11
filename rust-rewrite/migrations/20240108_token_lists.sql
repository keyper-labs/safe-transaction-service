-- Token list metadata table (mirrors Django tokens.TokenList model)
CREATE TABLE IF NOT EXISTS tokens_tokenlist (
    id          BIGSERIAL   PRIMARY KEY,
    url         TEXT        NOT NULL UNIQUE,
    description VARCHAR(200) NOT NULL
);
