-- seed_safe_contracts.sql
-- Seeds essential Safe infrastructure contracts + ABIs into the Rust DB.
-- These are well-known contracts with static ABIs that the client-gateway
-- needs to decode batch (MultiSend) transactions and display them properly.
--
-- Usage:
--   psql "$DATABASE_URL" -f scripts/seed_safe_contracts.sql
--
-- Safe to re-run: uses ON CONFLICT DO UPDATE to upsert.

BEGIN;

-- ============================================================================
-- 1. Contract ABIs
-- ============================================================================

INSERT INTO contracts_contractabi (id, description, relevance, abi)
VALUES
  (1, 'Safe MultiSendCallOnly', 100,
   '[{"name": "multiSend", "type": "function", "inputs": [{"name": "transactions", "type": "bytes", "internalType": "bytes"}], "outputs": [], "stateMutability": "payable"}]'::jsonb),

  (2, 'Safe MultiSend', 100,
   '[{"type": "constructor", "inputs": [], "stateMutability": "nonpayable"}, {"name": "multiSend", "type": "function", "inputs": [{"name": "transactions", "type": "bytes", "internalType": "bytes"}], "outputs": [], "stateMutability": "payable"}]'::jsonb),

  (3, 'SafeMigration', 100,
   '[{"type": "constructor", "inputs": [{"name": "safeSingleton", "type": "address", "internalType": "address"}, {"name": "safeL2Singleton", "type": "address", "internalType": "address"}, {"name": "fallbackHandler", "type": "address", "internalType": "address"}], "stateMutability": "nonpayable"}, {"name": "ChangedMasterCopy", "type": "event", "inputs": [{"name": "singleton", "type": "address", "indexed": false, "internalType": "address"}], "anonymous": false}, {"name": "MIGRATION_SINGLETON", "type": "function", "inputs": [], "outputs": [{"name": "", "type": "address", "internalType": "address"}], "stateMutability": "view"}, {"name": "SAFE_FALLBACK_HANDLER", "type": "function", "inputs": [], "outputs": [{"name": "", "type": "address", "internalType": "address"}], "stateMutability": "view"}, {"name": "SAFE_L2_SINGLETON", "type": "function", "inputs": [], "outputs": [{"name": "", "type": "address", "internalType": "address"}], "stateMutability": "view"}, {"name": "SAFE_SINGLETON", "type": "function", "inputs": [], "outputs": [{"name": "", "type": "address", "internalType": "address"}], "stateMutability": "view"}, {"name": "migrateL2Singleton", "type": "function", "inputs": [], "outputs": [], "stateMutability": "nonpayable"}, {"name": "migrateL2WithFallbackHandler", "type": "function", "inputs": [], "outputs": [], "stateMutability": "nonpayable"}, {"name": "migrateSingleton", "type": "function", "inputs": [], "outputs": [], "stateMutability": "nonpayable"}, {"name": "migrateWithFallbackHandler", "type": "function", "inputs": [], "outputs": [], "stateMutability": "nonpayable"}]'::jsonb)

ON CONFLICT (id) DO UPDATE SET
  description = EXCLUDED.description,
  relevance   = EXCLUDED.relevance,
  abi         = EXCLUDED.abi;

-- ============================================================================
-- 2. Contracts (MultiSend — critical for batch transaction decoding)
-- ============================================================================

-- MultiSendCallOnly 1.4.1 (the one used in the batch tx)
INSERT INTO contracts_contract (address, name, display_name, contract_abi_id, trusted_for_delegate_call)
VALUES (decode('9641d764fc13c8B624c04430C7356C1C7C8102e2', 'hex'),
        'MultiSendCallOnly', 'Safe: MultiSendCallOnly 1.4.1', 1, true)
ON CONFLICT (address) DO UPDATE SET
  name = EXCLUDED.name, display_name = EXCLUDED.display_name,
  contract_abi_id = EXCLUDED.contract_abi_id,
  trusted_for_delegate_call = EXCLUDED.trusted_for_delegate_call;

-- MultiSendCallOnly 1.3.0
INSERT INTO contracts_contract (address, name, display_name, contract_abi_id, trusted_for_delegate_call)
VALUES (decode('40A2aCCbd92BCA938b02010E17A5b8929b49130D', 'hex'),
        'MultiSendCallOnly', 'Safe: MultiSendCallOnly 1.3.0', 1, true)
ON CONFLICT (address) DO UPDATE SET
  name = EXCLUDED.name, display_name = EXCLUDED.display_name,
  contract_abi_id = EXCLUDED.contract_abi_id,
  trusted_for_delegate_call = EXCLUDED.trusted_for_delegate_call;

-- MultiSend 1.4.1
INSERT INTO contracts_contract (address, name, display_name, contract_abi_id, trusted_for_delegate_call)
VALUES (decode('38869bf66a61cF6bDB996A6aE40D5853Fd43B526', 'hex'),
        'MultiSend', 'Safe: MultiSend 1.4.1', 2, true)
ON CONFLICT (address) DO UPDATE SET
  name = EXCLUDED.name, display_name = EXCLUDED.display_name,
  contract_abi_id = EXCLUDED.contract_abi_id,
  trusted_for_delegate_call = EXCLUDED.trusted_for_delegate_call;

-- MultiSend 1.3.0
INSERT INTO contracts_contract (address, name, display_name, contract_abi_id, trusted_for_delegate_call)
VALUES (decode('A238CBeb142c10Ef7Ad8442C6D1f9E89e07e7761', 'hex'),
        'MultiSend', 'Safe: MultiSend 1.3.0', 2, true)
ON CONFLICT (address) DO UPDATE SET
  name = EXCLUDED.name, display_name = EXCLUDED.display_name,
  contract_abi_id = EXCLUDED.contract_abi_id,
  trusted_for_delegate_call = EXCLUDED.trusted_for_delegate_call;

-- SafeMigration 1.4.1
INSERT INTO contracts_contract (address, name, display_name, contract_abi_id, trusted_for_delegate_call)
VALUES (decode('526643F69b81B008F46d95CD5ced5eC0EdFfdaC6', 'hex'),
        'SafeMigration', 'Safe: SafeMigration 1.4.1', 3, true)
ON CONFLICT (address) DO UPDATE SET
  name = EXCLUDED.name, display_name = EXCLUDED.display_name,
  contract_abi_id = EXCLUDED.contract_abi_id,
  trusted_for_delegate_call = EXCLUDED.trusted_for_delegate_call;

COMMIT;

-- Verify
SELECT c.name, '0x' || encode(c.address, 'hex') as address, c.display_name, ca.description as abi_name
FROM contracts_contract c
JOIN contracts_contractabi ca ON c.contract_abi_id = ca.id
ORDER BY c.name;
