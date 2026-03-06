-- Seed data for Sonic Mainnet (chain ID 146)
-- Safe v1.4.1 + v1.3.0 contract addresses
-- Idempotent: uses ON CONFLICT DO NOTHING

-- ═══════════════════════════════════════════════════════════════════
-- Safe v1.3.0 Master Copies
-- ═══════════════════════════════════════════════════════════════════

INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
VALUES
  -- GnosisSafeL2 v1.3.0 (L2 singleton)
  (decode('3E5c63644E683549055b9Be8653de26E0B4CD36E', 'hex'), 93, 93, '1.3.0+L2', 'Safe', true),
  -- GnosisSafe v1.3.0 (non-L2 singleton)
  (decode('d9Db270c1B5E3Bd161E8c8503c55cEABeE709552', 'hex'), 95, 95, '1.3.0', 'Safe', false),
  -- GnosisSafeL2 v1.3.0 (alternate deployment)
  (decode('fB1bffC9d739B8D520DaF37dF666da4C687191EA', 'hex'), 5728153, 5728153, '1.3.0+L2', 'Safe', true),
  -- GnosisSafe v1.3.0 (alternate deployment)
  (decode('69f4D1788e39c87893C980c06EdF4b7f686e2938', 'hex'), 5780860, 5780860, '1.3.0', 'Safe', false)
ON CONFLICT (address) DO NOTHING;

-- ═══════════════════════════════════════════════════════════════════
-- Safe v1.4.1 Master Copies
-- ═══════════════════════════════════════════════════════════════════

INSERT INTO history_safemastercopy (address, initial_block_number, tx_block_number, version, deployer, l2)
VALUES
  -- Safe v1.4.1 (non-L2 singleton)
  (decode('41675C099F32341bf84BFc5382aF534df5C7461a', 'hex'), 107741, 107741, '1.4.1', 'Safe', false),
  -- SafeL2 v1.4.1 (L2 singleton)
  (decode('29fcB43b46531BcA003ddC8FCB67FFE91900C762', 'hex'), 107743, 107743, '1.4.1+L2', 'Safe', true)
ON CONFLICT (address) DO NOTHING;

-- ═══════════════════════════════════════════════════════════════════
-- Proxy Factories
-- ═══════════════════════════════════════════════════════════════════

INSERT INTO history_proxyfactory (address, initial_block_number, tx_block_number)
VALUES
  -- GnosisSafeProxyFactory v1.3.0
  (decode('a6B71E26C5e0845f74c812102Ca7114b6a896AB2', 'hex'), 79, 79),
  -- SafeProxyFactory v1.4.1
  (decode('4e1DCf7AD4e460CfD30791CCC4F9c8a4f820ec67', 'hex'), 107724, 107724),
  -- SafeProxyFactory (alternate deployment)
  (decode('C22834581EbC8527d974F8a1c97E1bEA4EF910BC', 'hex'), 5714149, 5714149)
ON CONFLICT (address) DO NOTHING;
