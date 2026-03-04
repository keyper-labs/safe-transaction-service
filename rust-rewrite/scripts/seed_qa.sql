-- =============================================================================
-- QA seed data for the Safe Transaction Service Rust rewrite
--
-- Inserts minimal, consistent test data across key tables.
-- All inserts use ON CONFLICT DO NOTHING for idempotency.
--
-- Test addresses (20-byte BYTEA, hex-encoded):
--   Safe:       \xaaaa000000000000000000000000000000000000
--   Owner:      \xcccc000000000000000000000000000000000000
--   Delegate:   \x7777000000000000000000000000000000000000
--   Master copy:\xdddd000000000000000000000000000000000000
--   Token:      \x5555000000000000000000000000000000000000
--
-- Test hashes (32-byte BYTEA, hex-encoded):
--   EthTx hash: \xbbbb0000000000000000000000000000000000000000000000000000000000000000
--   SafeTxHash: \xffff0000000000000000000000000000000000000000000000000000000000000000
-- =============================================================================

-- 1. history_ethereumblock (no FKs)
INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
VALUES (
    1000,
    30000000,
    21000,
    '2024-01-01T00:00:00Z',
    '\xaaaa000000000000000000000000000000000000000000000000000000000001',
    '\xaaaa000000000000000000000000000000000000000000000000000000000000',
    TRUE
)
ON CONFLICT DO NOTHING;

-- 2. history_ethereumtx (FK: block_id -> history_ethereumblock.number)
INSERT INTO history_ethereumtx (
    tx_hash, block_id, gas_used, status, logs, transaction_index,
    _from, gas, gas_price, max_fee_per_gas, max_priority_fee_per_gas,
    data, nonce, "to", value, type, created, modified
)
VALUES (
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    1000,
    21000,
    1,
    NULL,
    0,
    '\xcccc000000000000000000000000000000000000',
    21000,
    1000000000,
    NULL,
    NULL,
    NULL,
    0,
    '\xaaaa000000000000000000000000000000000000',
    0,
    0,
    '2024-01-01T00:00:00Z',
    '2024-01-01T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- 3. history_internaltx (FK: ethereum_tx_id -> history_ethereumtx.tx_hash)
--    Needed for history_safelaststatus.internal_tx_id
INSERT INTO history_internaltx (
    id, ethereum_tx_id, timestamp, block_number, _from, gas, data,
    "to", value, gas_used, contract_address, code, output,
    refund_address, tx_type, call_type, trace_address, error
)
VALUES (
    1,
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '2024-01-01T00:00:00Z',
    1000,
    '\xcccc000000000000000000000000000000000000',
    21000,
    NULL,
    '\xaaaa000000000000000000000000000000000000',
    0,
    21000,
    NULL,
    NULL,
    NULL,
    NULL,
    0,
    0,
    '0',
    NULL
)
ON CONFLICT DO NOTHING;

-- Reset the sequence so future inserts don't collide with id=1
SELECT setval('history_internaltx_id_seq', GREATEST((SELECT MAX(id) FROM history_internaltx), 1));

-- 4. history_safecontract (FK: ethereum_tx_id -> history_ethereumtx.tx_hash)
INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
VALUES (
    '\xaaaa000000000000000000000000000000000000',
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '2024-01-01T00:00:00Z',
    FALSE
)
ON CONFLICT DO NOTHING;

-- 5. history_safemastercopy (no FKs)
INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
VALUES (
    '\xdddd000000000000000000000000000000000000',
    0,
    1000,
    '1.3.0',
    'Safe',
    TRUE
)
ON CONFLICT DO NOTHING;

-- 6. history_safelaststatus (FK: address -> history_safecontract.address; FK: internal_tx_id -> history_internaltx.id)
INSERT INTO history_safelaststatus (
    address, internal_tx_id, owners, threshold, nonce,
    master_copy, fallback_handler, guard, enabled_modules
)
VALUES (
    '\xaaaa000000000000000000000000000000000000',
    1,
    ARRAY['\xcccc000000000000000000000000000000000000'::BYTEA],
    1,
    0,
    '\xdddd000000000000000000000000000000000000',
    '\x0000000000000000000000000000000000000000',
    NULL,
    '{}'
)
ON CONFLICT DO NOTHING;

-- 7. history_multisigtransaction (FK: safe -> history_safecontract.address)
INSERT INTO history_multisigtransaction (
    safe_tx_hash, safe, proposer, proposed_by_delegate, ethereum_tx_id,
    "to", value, data, operation, safe_tx_gas, base_gas, gas_price,
    gas_token, refund_receiver, signatures, nonce, failed, origin,
    trusted, created, modified
)
VALUES (
    '\xffff000000000000000000000000000000000000000000000000000000000000',
    '\xaaaa000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    NULL,
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    1000000000000000000,
    NULL,
    0,
    0,
    0,
    0,
    NULL,
    NULL,
    NULL,
    0,
    FALSE,
    '{}',
    TRUE,
    '2024-01-01T00:00:00Z',
    '2024-01-01T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- 8. history_erc20transfer (FK: ethereum_tx_id -> history_ethereumtx.tx_hash)
INSERT INTO history_erc20transfer (
    ethereum_tx_id, timestamp, block_number, address, _from, "to", log_index, value
)
VALUES (
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '2024-01-01T00:00:00Z',
    1000,
    '\x5555000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    '\xaaaa000000000000000000000000000000000000',
    0,
    500000000000000000
)
ON CONFLICT DO NOTHING;

-- 9. history_saferelevanttransaction (FK: ethereum_tx_id -> history_ethereumtx.tx_hash; FK: safe -> ...)
--    Note: Django typo preserved — "saferelevantransaction" (missing 'a')
INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
VALUES (
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '2024-01-01T00:00:00Z',
    '\xaaaa000000000000000000000000000000000000'
)
ON CONFLICT DO NOTHING;

-- 10. history_safecontractdelegate (FK: safe_contract_id -> history_safecontract.address)
INSERT INTO history_safecontractdelegate (
    safe_contract_id, delegate, delegator, label, read, write, expiry_date
)
VALUES (
    '\xaaaa000000000000000000000000000000000000',
    '\x7777000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    'QA Test Delegate',
    TRUE,
    TRUE,
    NULL
)
ON CONFLICT DO NOTHING;
