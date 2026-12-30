-- 語意策略已移除（2026-12-29）：分到策略組的對話改用同一版的對照組提示，照樣可以繼續聊。
-- 評分紀錄與快照一起改版本，編輯舊訊息時才找得到先前的帳本。
-- state 裡的 strategy_ab 不動；每回合當時的策略分析仍留在 exploration_evaluations.debug 與 batch。
UPDATE exploration_states
SET prompt_version = CASE prompt_version
        WHEN 'addc-socratic-v3-phase-a' THEN 'addc-socratic-v3'
        WHEN 'addc-socratic-v2-phase-a' THEN 'addc-socratic-v2'
        WHEN 'addc-socratic-v1-phase-a' THEN 'addc-socratic-v1'
        WHEN 'addc-local-v0.3.2-phase-a' THEN 'addc-local-v0.2.11'
        ELSE 'addc-local-v0.2.10' -- v0.3.1 與更早的 v0.3.0，基底都是 v0.2.10
    END,
    rule_version = 'addc-local-v0.2.3',
    state = state - 'strategy'
WHERE rule_version = 'addc-local-v0.3.0-phase-a';

UPDATE exploration_evaluations
SET rule_version = 'addc-local-v0.2.3',
    state_after = state_after - 'strategy'
WHERE rule_version = 'addc-local-v0.3.0-phase-a';
