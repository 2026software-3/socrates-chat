-- 維度對話第 3 階段的收斂由後端自己數（不再只信模型的 advance）：每則 AI 回覆記下
--   counterexample_angle：這則回覆在第 3 階段提出的反例／對立觀點的角度標籤（正規化後；沒提出就是空值）
--   counterexample_answered：學生上一則訊息是否實質回應了上一則 AI 回覆的反例（模型判斷且回應類型為 answered）
-- 收斂與否每回合從這兩欄依訊息順序推導，不在 conversations 另存計數，回退刪掉訊息後重放結果一致。
-- 只往前：只新增欄位。既有訊息、學生訊息與舊規則對話的 AI 訊息為空值，空值不算任何反例。
ALTER TABLE messages
    ADD COLUMN counterexample_angle text,
    ADD COLUMN counterexample_answered boolean,
    ADD CONSTRAINT messages_counterexample_shape CHECK (
        (counterexample_angle IS NULL AND counterexample_answered IS NULL)
        OR (role = 'ai' AND (counterexample_angle IS NULL
            OR char_length(counterexample_angle) BETWEEN 1 AND 80))
    );
