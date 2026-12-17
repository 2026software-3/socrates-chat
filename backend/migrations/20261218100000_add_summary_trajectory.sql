-- #989：總結新增思考軌跡（起點、關鍵追問）與帶走的問題，由產生總結的同一次 AI 呼叫整理。
-- 全部可為空：既有總結不回填；AI 沒給、格式不符或對話太短時為空，不影響總結成功。
-- 三欄都屬敏感欄位，遮蔽與可見範圍比照 claim（S-02.1、S-02.2）。
ALTER TABLE summaries
    -- 學生最初的想法（AI 改寫的一句）
    ADD COLUMN starting_point     text,
    -- 這場對話裡引導者真的問過的一句提問；後端對照訊息後才寫入，是對話原文，不送翻譯
    ADD COLUMN key_question       text,
    -- 留給學生繼續想的問題，只提問
    ADD COLUMN take_away_question text;

-- 起點與帶走的問題的譯文；key_question 是對話原文，依 S-12.1 不翻譯，所以沒有譯文欄位。
ALTER TABLE summary_translations
    ADD COLUMN starting_point     text,
    ADD COLUMN take_away_question text;
