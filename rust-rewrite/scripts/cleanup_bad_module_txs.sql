-- =============================================================================
-- Production Cleanup: Bad Module Transaction Data
-- =============================================================================
-- Context: Pre-fix code (before commit 06a69b0c) had two bugs:
--   1. decode_safe_module_tx_args() only extracted `module` field (not to/value/data/operation)
--      when event data < 320 hex chars — affected 99.9% of SafeModuleTransaction events
--   2. tx_processor skipped module tx insertion when no SafeLastStatus existed
--
-- Strategy: Delete bad InternalTxDecoded rows for module tx functions, which
-- CASCADE-deletes the corresponding ModuleTransaction rows. Then reset the
-- safe_events indexer cursor so re-indexing recreates them correctly.
--
-- Run with: psql $DATABASE_URL -f cleanup_bad_module_txs.sql
-- =============================================================================

BEGIN;

-- Step 0: Diagnostic counts (run first to verify scope)
SELECT 'module_transactions' AS table_name, COUNT(*) AS row_count
FROM history_moduletransaction;

SELECT 'internaltxdecoded_module_fns' AS table_name, COUNT(*) AS row_count
FROM history_internaltxdecoded
WHERE function_name IN ('execTransactionFromModule', 'execTransactionFromModuleReturnData');

SELECT 'saferelevant_for_module_txs' AS table_name, COUNT(*) AS row_count
FROM history_saferelevanttransaction srt
WHERE EXISTS (
    SELECT 1 FROM history_internaltx it
    JOIN history_internaltxdecoded itd ON itd.internal_tx_id = it.id
    WHERE itd.function_name IN ('execTransactionFromModule', 'execTransactionFromModuleReturnData')
      AND it.ethereum_tx_id = srt.ethereum_tx_id
);

-- Step 1: Delete ModuleTransaction rows (CASCADE from InternalTxDecoded delete below)
-- Step 2: Delete InternalTxDecoded rows for module tx functions
-- Step 3: Delete the parent InternalTx rows (CASCADE deletes decoded + module tx)
--
-- We delete InternalTx (the parent) because:
--   - CASCADE deletes InternalTxDecoded and ModuleTransaction automatically
--   - The safe_events re-indexer will recreate InternalTx + InternalTxDecoded + ModuleTransaction
--   - Leaving orphan InternalTx rows would cause ON CONFLICT DO NOTHING on re-index

-- First, delete SafeRelevantTransaction rows linked to these txs
DELETE FROM history_saferelevanttransaction srt
USING history_internaltx it
JOIN history_internaltxdecoded itd ON itd.internal_tx_id = it.id
WHERE itd.function_name IN ('execTransactionFromModule', 'execTransactionFromModuleReturnData')
  AND it.ethereum_tx_id = srt.ethereum_tx_id;

-- Then delete the InternalTx rows (cascades to InternalTxDecoded + ModuleTransaction)
DELETE FROM history_internaltx it
USING history_internaltxdecoded itd
WHERE itd.internal_tx_id = it.id
  AND itd.function_name IN ('execTransactionFromModule', 'execTransactionFromModuleReturnData');

-- Step 4: Reset safe_events indexer cursor to re-scan from block 0
-- The re-indexer will recreate all InternalTx + InternalTxDecoded + ModuleTransaction rows
-- with the fixed decoder that extracts all fields correctly
--
-- NOTE: This resets ALL safe_events shards. Adjust if you only want specific shards.
UPDATE history_indexingstatus
SET block_number = 0
WHERE indexing_type = 1;  -- 1 = safe_events

-- Step 5: Verify cleanup
SELECT 'module_transactions_after' AS check_name, COUNT(*) AS row_count
FROM history_moduletransaction;

SELECT 'internaltxdecoded_module_after' AS check_name, COUNT(*) AS row_count
FROM history_internaltxdecoded
WHERE function_name IN ('execTransactionFromModule', 'execTransactionFromModuleReturnData');

SELECT 'indexing_status' AS check_name, indexing_type, shard_id, block_number
FROM history_indexingstatus
ORDER BY indexing_type, shard_id;

COMMIT;

-- =============================================================================
-- Post-cleanup steps:
-- 1. Clear stale Redis locks:
--      redis-cli DEL locks:tasks:index_safe_events:shard_0
--      redis-cli DEL locks:tasks:index_safe_events:shard_1
-- 2. Deploy new image with commits 572eae07, 0d01db50, 06a69b0c
-- 3. Start workers — safe_events indexer will re-scan from block 0
-- 4. Monitor: SELECT COUNT(*) FROM history_moduletransaction;
-- 5. Run parity check after re-indexing completes
-- =============================================================================
