ALTER TABLE exploration_states DROP CONSTRAINT exploration_states_mode_check;
UPDATE exploration_states SET mode = 'dynamic' WHERE mode = 'local_active';
ALTER TABLE exploration_states ADD CONSTRAINT exploration_states_mode_check CHECK (mode IN ('shadow', 'dynamic'));
