-- Phase 10: Sharded parallel indexing
-- Add shard_id to indexing status for per-shard block cursors
ALTER TABLE history_indexingstatus
  ADD COLUMN shard_id INTEGER NOT NULL DEFAULT 0;

-- Drop the old primary key (indexing_type alone) since we now need
-- a composite unique on (indexing_type, shard_id).
ALTER TABLE history_indexingstatus
  DROP CONSTRAINT IF EXISTS history_indexingstatus_pkey;

-- Composite unique constraint: one cursor per (indexing_type, shard_id)
CREATE UNIQUE INDEX idx_indexingstatus_type_shard
  ON history_indexingstatus (indexing_type, shard_id);
