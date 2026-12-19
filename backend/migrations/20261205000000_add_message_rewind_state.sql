-- F-43.1：學生訊息存下送出當時（AI 回覆前）的對話狀態，回退到這則時恢復成這些值（S-02.5）。
-- 回合數另存：語音回覆沒被聽到時接著說的話是新的一則學生訊息，但回合數不加 1，不能只數學生訊息。
-- 只往前：只新增欄位。既有訊息與 AI 訊息為空值；空值的學生訊息即「功能上線前送出」，不可選為回退目標。
ALTER TABLE messages
    ADD COLUMN rewind_stage smallint,
    ADD COLUMN rewind_converge_ready boolean,
    ADD COLUMN rewind_covered_dimensions text[],
    ADD COLUMN rewind_turn_count integer,
    ADD CONSTRAINT messages_rewind_state_shape CHECK (
        (rewind_stage IS NULL AND rewind_converge_ready IS NULL
            AND rewind_covered_dimensions IS NULL AND rewind_turn_count IS NULL)
        OR (role = 'student' AND rewind_stage BETWEEN 1 AND 3 AND rewind_converge_ready IS NOT NULL
            AND rewind_covered_dimensions IS NOT NULL AND rewind_turn_count >= 1)
    );
