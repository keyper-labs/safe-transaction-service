-- Add creation metadata columns to history_safecontract.
-- These are populated by ProxyFactoryIndexer from the ProxyCreation event
-- and the deployment transaction's input data.
--
-- All columns are nullable because:
--   1. Existing rows don't have this data yet (until reindexed).
--   2. Some factory variants (v1.1.1) don't emit a singleton in the event.

ALTER TABLE history_safecontract
    ADD COLUMN IF NOT EXISTS master_copy     BYTEA         NULL,
    ADD COLUMN IF NOT EXISTS factory_address BYTEA         NULL,
    ADD COLUMN IF NOT EXISTS setup_data      BYTEA         NULL,
    ADD COLUMN IF NOT EXISTS salt_nonce      NUMERIC(80,0) NULL;
