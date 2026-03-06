-- Seed data for Creator Testnet (chain ID 278701, ZKsync OS testnet)
-- Safe v1.4.1 + v1.3.0 contract addresses
-- Idempotent: uses ON CONFLICT DO NOTHING

-- ═══════════════════════════════════════════════════════════════════
-- Safe v1.4.1 Master Copies
-- ═══════════════════════════════════════════════════════════════════

INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
VALUES
  -- SafeL2 v1.4.1 (L2 singleton)
  (decode('29fcB43b46531BcA003ddC8FCB67FFE91900C762', 'hex'), 0, 0, '1.4.1+L2', 'Safe Ecosystem Foundation', true),
  -- Safe v1.4.1 (non-L2 singleton)
  (decode('41675C099F32341bf84BFc5382aF534df5C7461a', 'hex'), 0, 0, '1.4.1', 'Safe Ecosystem Foundation', false)
ON CONFLICT (address) DO NOTHING;

-- ═══════════════════════════════════════════════════════════════════
-- Safe v1.3.0 Master Copies
-- ═══════════════════════════════════════════════════════════════════

INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
VALUES
  -- GnosisSafeL2 v1.3.0 (L2 singleton)
  (decode('3E5c63644E683549055b9Be8653de26E0B4CD36E', 'hex'), 0, 0, '1.3.0+L2', 'Gnosis', true),
  -- GnosisSafe v1.3.0 (non-L2 singleton)
  (decode('d9Db270c1B5E3Bd161E8c8503c55cEABeE709552', 'hex'), 0, 0, '1.3.0', 'Gnosis', false)
ON CONFLICT (address) DO NOTHING;

-- ═══════════════════════════════════════════════════════════════════
-- Proxy Factories
-- ═══════════════════════════════════════════════════════════════════

INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number)
VALUES
  -- SafeProxyFactory v1.4.1
  (decode('4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67', 'hex'), 0, 0),
  -- GnosisSafeProxyFactory v1.3.0
  (decode('a6B71E26C5e0845f74c812102Ca7114b6a896AB2', 'hex'), 0, 0)
ON CONFLICT (address) DO NOTHING;
