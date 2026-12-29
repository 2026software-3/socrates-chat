-- Ledger after each managed turn (repair_enabled conversations only), so editing any earlier
-- message restores exactly what was known before it. Same sensitivity as batch: never expose it.
-- Rows written before this migration stay NULL.
ALTER TABLE exploration_evaluations ADD COLUMN state_after jsonb;
