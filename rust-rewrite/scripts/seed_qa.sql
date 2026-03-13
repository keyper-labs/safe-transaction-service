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

-- =============================================================================
-- SCENARIO 1: Second and third Ethereum blocks + new ethereum txs
-- New addresses:
--   Second Safe:        \x2222000000000000000000000000000000000000
--   Second Owner:       \x3333000000000000000000000000000000000000
--   Third Owner:        \x4444000000000000000000000000000000000000
--   ERC721 Token:       \x6666000000000000000000000000000000000000
--   EthTxHash (eeee):   \xeeee000000000000000000000000000000000000000000000000000000000000
--   EthTxHash (dddd32): \xdddd000000000000000000000000000000000000000000000000000000000000
--   SafeTxHash2:        \x1111000000000000000000000000000000000000000000000000000000000000
--   SafeTxHash3:        \x2222000000000000000000000000000000000000000000000000000000000000
-- =============================================================================

-- 11. Two additional ethereum blocks
INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
VALUES (
    1001,
    30000000,
    42000,
    '2024-01-02T00:00:00Z',
    '\xbbbb000000000000000000000000000000000000000000000000000000000001',
    '\xaaaa000000000000000000000000000000000000000000000000000000000001',
    TRUE
)
ON CONFLICT DO NOTHING;

INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
VALUES (
    1002,
    30000000,
    63000,
    '2024-01-03T00:00:00Z',
    '\xcccc000000000000000000000000000000000000000000000000000000000001',
    '\xbbbb000000000000000000000000000000000000000000000000000000000001',
    TRUE
)
ON CONFLICT DO NOTHING;

-- 12. New ethereum txs
--     0xeeee...: used to create the second Safe (block 1001)
INSERT INTO history_ethereumtx (
    tx_hash, block_id, gas_used, status, logs, transaction_index,
    _from, gas, gas_price, max_fee_per_gas, max_priority_fee_per_gas,
    data, nonce, "to", value, type, created, modified
)
VALUES (
    '\xeeee000000000000000000000000000000000000000000000000000000000000',
    1001,
    42000,
    1,
    NULL,
    0,
    '\x3333000000000000000000000000000000000000',
    42000,
    1000000000,
    NULL,
    NULL,
    NULL,
    0,
    '\x2222000000000000000000000000000000000000',
    0,
    0,
    '2024-01-02T00:00:00Z',
    '2024-01-02T00:00:00Z'
)
ON CONFLICT DO NOTHING;

--     0xdddd...(32-byte hash): used for the executed-failed multisig tx (block 1002)
--     NOTE: 0xdddd000000000000000000000000000000000000 (20 bytes) is the mastercopy ADDRESS —
--     this is a 32-byte tx_hash and lives in a separate table/column, no collision.
INSERT INTO history_ethereumtx (
    tx_hash, block_id, gas_used, status, logs, transaction_index,
    _from, gas, gas_price, max_fee_per_gas, max_priority_fee_per_gas,
    data, nonce, "to", value, type, created, modified
)
VALUES (
    '\xdddd000000000000000000000000000000000000000000000000000000000000',
    1002,
    63000,
    1,
    NULL,
    0,
    '\xcccc000000000000000000000000000000000000',
    63000,
    1000000000,
    NULL,
    NULL,
    NULL,
    1,
    '\xaaaa000000000000000000000000000000000000',
    0,
    0,
    '2024-01-03T00:00:00Z',
    '2024-01-03T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 2: Second Safe with multiple owners (threshold=2, owners=[0xcccc,0x3333,0x4444])
-- =============================================================================

-- 13. Internal tx for the second Safe's setup (needed for safelaststatus)
INSERT INTO history_internaltx (
    id, ethereum_tx_id, timestamp, block_number, _from, gas, data,
    "to", value, gas_used, contract_address, code, output,
    refund_address, tx_type, call_type, trace_address, error
)
VALUES (
    2,
    '\xeeee000000000000000000000000000000000000000000000000000000000000',
    '2024-01-02T00:00:00Z',
    1001,
    '\x3333000000000000000000000000000000000000',
    42000,
    NULL,
    '\x2222000000000000000000000000000000000000',
    0,
    42000,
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

-- Bump the sequence to stay ahead of manually inserted ids
SELECT setval('history_internaltx_id_seq', GREATEST((SELECT MAX(id) FROM history_internaltx), 2));

-- 14. history_safecontract for the second Safe
INSERT INTO history_safecontract (address, ethereum_tx_id, created, banned)
VALUES (
    '\x2222000000000000000000000000000000000000',
    '\xeeee000000000000000000000000000000000000000000000000000000000000',
    '2024-01-02T00:00:00Z',
    FALSE
)
ON CONFLICT DO NOTHING;

-- 15. history_safelaststatus for the second Safe (threshold=2, three owners)
INSERT INTO history_safelaststatus (
    address, internal_tx_id, owners, threshold, nonce,
    master_copy, fallback_handler, guard, enabled_modules
)
VALUES (
    '\x2222000000000000000000000000000000000000',
    2,
    ARRAY[
        '\xcccc000000000000000000000000000000000000'::BYTEA,
        '\x3333000000000000000000000000000000000000'::BYTEA,
        '\x4444000000000000000000000000000000000000'::BYTEA
    ],
    2,
    0,
    '\xdddd000000000000000000000000000000000000',
    '\x0000000000000000000000000000000000000000',
    NULL,
    '{}'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 3: Unexecuted (pending) multisig tx for the first Safe (0xaaaa)
-- safe_tx_hash = 0x1111..., nonce=1, ethereum_tx_id=NULL, trusted=FALSE
-- =============================================================================

-- 16. Pending multisig transaction (no ethereum_tx_id — not yet executed)
INSERT INTO history_multisigtransaction (
    safe_tx_hash, safe, proposer, proposed_by_delegate, ethereum_tx_id,
    "to", value, data, operation, safe_tx_gas, base_gas, gas_price,
    gas_token, refund_receiver, signatures, nonce, failed, origin,
    trusted, created, modified
)
VALUES (
    '\x1111000000000000000000000000000000000000000000000000000000000000',
    '\xaaaa000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    NULL,
    NULL,
    '\x3333000000000000000000000000000000000000',
    500000000000000000,
    NULL,
    0,
    0,
    0,
    0,
    NULL,
    NULL,
    NULL,
    1,
    NULL,
    '{}',
    FALSE,
    '2024-01-02T00:00:00Z',
    '2024-01-02T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 4: Executed-and-failed multisig tx for the first Safe (0xaaaa)
-- safe_tx_hash = 0x2222...(32-byte), nonce=2, failed=TRUE
-- =============================================================================

-- 17. Executed-and-failed multisig transaction
INSERT INTO history_multisigtransaction (
    safe_tx_hash, safe, proposer, proposed_by_delegate, ethereum_tx_id,
    "to", value, data, operation, safe_tx_gas, base_gas, gas_price,
    gas_token, refund_receiver, signatures, nonce, failed, origin,
    trusted, created, modified
)
VALUES (
    '\x2222000000000000000000000000000000000000000000000000000000000000',
    '\xaaaa000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    NULL,
    '\xdddd000000000000000000000000000000000000000000000000000000000000',
    '\x4444000000000000000000000000000000000000',
    0,
    NULL,
    0,
    0,
    0,
    0,
    NULL,
    NULL,
    NULL,
    2,
    TRUE,
    '{}',
    TRUE,
    '2024-01-03T00:00:00Z',
    '2024-01-03T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 5: Confirmation for the original executed tx (safe_tx_hash=0xffff...)
-- owner=0xcccc, signature_type=0 (EOA), 65-byte signature (130 hex chars)
-- =============================================================================

-- 18. Multisig confirmation for the 0xffff... tx
INSERT INTO history_multisigconfirmation (
    ethereum_tx_id, multisig_transaction_id, multisig_transaction_hash,
    owner, signature, signature_type, created, modified
)
VALUES (
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '\xffff000000000000000000000000000000000000000000000000000000000000',
    '\xffff000000000000000000000000000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    '\xabcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890ab',
    0,
    '2024-01-01T00:00:00Z',
    '2024-01-01T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 6: ERC721 transfer to first Safe (0xaaaa)
-- Uses existing ethereum tx (0xbbbb...), log_index=1 (ERC20 already uses log_index=0)
-- token=0x6666, from=0xcccc, to=0xaaaa, token_id=42
-- =============================================================================

-- 19. ERC721 transfer
INSERT INTO history_erc721transfer (
    ethereum_tx_id, timestamp, block_number, address, _from, "to", log_index, token_id
)
VALUES (
    '\xbbbb000000000000000000000000000000000000000000000000000000000000',
    '2024-01-01T00:00:00Z',
    1000,
    '\x6666000000000000000000000000000000000000',
    '\xcccc000000000000000000000000000000000000',
    '\xaaaa000000000000000000000000000000000000',
    1,
    42
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 7: Module transaction for first Safe (0xaaaa)
-- Requires a new internal_tx (id=3) linked to the 0xeeee... ethereum tx.
-- The module transaction then references internal_tx id=3.
-- =============================================================================

-- 20. New internal tx for the module transaction
--     Using 0xeeee... eth tx, trace_address '[0]' (distinct from '0' used in id=2)
INSERT INTO history_internaltx (
    id, ethereum_tx_id, timestamp, block_number, _from, gas, data,
    "to", value, gas_used, contract_address, code, output,
    refund_address, tx_type, call_type, trace_address, error
)
VALUES (
    3,
    '\xeeee000000000000000000000000000000000000000000000000000000000000',
    '2024-01-02T00:00:00Z',
    1001,
    '\xaaaa000000000000000000000000000000000000',
    30000,
    NULL,
    '\x3333000000000000000000000000000000000000',
    0,
    20000,
    NULL,
    NULL,
    NULL,
    NULL,
    0,
    0,
    '[0]',
    NULL
)
ON CONFLICT DO NOTHING;

-- Bump sequence again after inserting id=3
SELECT setval('history_internaltx_id_seq', GREATEST((SELECT MAX(id) FROM history_internaltx), 3));

-- 21. Module transaction for first Safe (0xaaaa), executed via a module (0x3333)
INSERT INTO history_moduletransaction (
    internal_tx_id, safe, module, "to", value, data, operation, failed, created, modified
)
VALUES (
    3,
    '\xaaaa000000000000000000000000000000000000',
    '\x3333000000000000000000000000000000000000',
    '\x4444000000000000000000000000000000000000',
    0,
    NULL,
    0,
    FALSE,
    '2024-01-02T00:00:00Z',
    '2024-01-02T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 8: history_saferelevanttransaction entries for new txs
-- The pending multisig tx (0x1111...) has no ethereum_tx_id, so it cannot be
-- linked here (the FK requires a non-null ethereum_tx_id).
-- Add entries for:
--   - 0xeeee... ethereum tx -> first Safe (module tx occurred on that eth tx)
--   - 0xeeee... ethereum tx -> second Safe (safe creation)
--   - 0xdddd... ethereum tx -> first Safe (executed-failed multisig tx)
-- =============================================================================

-- 22. Relevant transaction: 0xeeee tx for first Safe (module tx)
INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
VALUES (
    '\xeeee000000000000000000000000000000000000000000000000000000000000',
    '2024-01-02T00:00:00Z',
    '\xaaaa000000000000000000000000000000000000'
)
ON CONFLICT DO NOTHING;

-- 23. Relevant transaction: 0xeeee tx for second Safe (creation/setup)
INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
VALUES (
    '\xeeee000000000000000000000000000000000000000000000000000000000000',
    '2024-01-02T00:00:00Z',
    '\x2222000000000000000000000000000000000000'
)
ON CONFLICT DO NOTHING;

-- 24. Relevant transaction: 0xdddd tx for first Safe (executed-failed multisig)
INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
VALUES (
    '\xdddd000000000000000000000000000000000000000000000000000000000000',
    '2024-01-03T00:00:00Z',
    '\xaaaa000000000000000000000000000000000000'
)
ON CONFLICT DO NOTHING;

-- =============================================================================
-- SCENARIO 9: Plain Ethereum transaction (no multisig or module tx associated)
-- This creates an ETHEREUM_TRANSACTION item in the all-transactions endpoint.
-- =============================================================================

-- 25. Block 1003
INSERT INTO history_ethereumblock (number, gas_limit, gas_used, timestamp, block_hash, parent_hash, confirmed)
VALUES (
    1003,
    30000000,
    21000,
    '2024-01-04T00:00:00Z',
    '\xffff000000000000000000000000000000000000000000000000000000000001',
    '\xcccc000000000000000000000000000000000000000000000000000000000001',
    TRUE
)
ON CONFLICT DO NOTHING;

-- 26. Plain ETH transfer tx (0xffff...) — no multisig or module tx references this hash
INSERT INTO history_ethereumtx (
    tx_hash, block_id, gas_used, status, logs, transaction_index,
    _from, gas, gas_price, max_fee_per_gas, max_priority_fee_per_gas,
    data, nonce, "to", value, type, created, modified
)
VALUES (
    '\xffff000000000000000000000000000000000000000000000000000000000000',
    1003,
    21000,
    1,
    NULL,
    0,
    '\x3333000000000000000000000000000000000000',
    21000,
    1000000000,
    NULL,
    NULL,
    NULL,
    1,
    '\xaaaa000000000000000000000000000000000000',
    1000000000000000000,
    0,
    '2024-01-04T00:00:00Z',
    '2024-01-04T00:00:00Z'
)
ON CONFLICT DO NOTHING;

-- 27. Relevant transaction: plain ETH transfer for first Safe
INSERT INTO history_saferelevanttransaction (ethereum_tx_id, timestamp, safe)
VALUES (
    '\xffff000000000000000000000000000000000000000000000000000000000000',
    '2024-01-04T00:00:00Z',
    '\xaaaa000000000000000000000000000000000000'
)
ON CONFLICT DO NOTHING;
