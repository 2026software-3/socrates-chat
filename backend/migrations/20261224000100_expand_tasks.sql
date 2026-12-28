-- F-19.6、S-07.4：任務由 2 種擴充為 8 種，條件型別由程式內建。

ALTER TABLE tasks
    DROP CONSTRAINT tasks_period_key,
    ADD COLUMN condition text NOT NULL DEFAULT 'conversations'
        CHECK (condition IN ('conversations', 'practices', 'active_days', 'topics', 'daily_task_claims')),
    ADD COLUMN sort_order integer NOT NULL DEFAULT 0;
ALTER TABLE tasks ALTER COLUMN condition DROP DEFAULT;

UPDATE tasks SET sort_order = CASE id WHEN 'daily_dialogue' THEN 1 ELSE 4 END;

INSERT INTO tasks (id, period, condition, goal, reward, sort_order) VALUES
    ('daily_second_dialogue', 'daily', 'conversations', 2, 5, 2),
    ('daily_practice', 'daily', 'practices', 1, 5, 3),
    ('weekly_active_days', 'weekly', 'active_days', 3, 10, 5),
    ('weekly_topics', 'weekly', 'topics', 3, 15, 6),
    ('weekly_practice', 'weekly', 'practices', 3, 10, 7),
    ('weekly_daily_tasks', 'weekly', 'daily_task_claims', 3, 10, 8);
ALTER TABLE tasks ALTER COLUMN sort_order DROP DEFAULT;
