-- Add module_guard column to history_safestatus and history_safelaststatus.
-- Mirrors Django migration 0096_add_module_guard (upstream safe-transaction-service).
--
-- module_guard is a Safe v1.5.0 feature: an optional guard contract that
-- validates transactions executed via execTransactionFromModule().
-- Set via setModuleGuard(), emits ChangedModuleGuard(address indexed moduleGuard).

ALTER TABLE history_safestatus
    ADD COLUMN IF NOT EXISTS module_guard BYTEA DEFAULT NULL;

ALTER TABLE history_safelaststatus
    ADD COLUMN IF NOT EXISTS module_guard BYTEA DEFAULT NULL;
