# ADDC 探索模型研究原型

這個分支保存現有研究原型，不代表數學模型、事件提取或正式自主收尾已通過驗收。
正式環境預設維持 `legacy`；歷史對話與參數快照不改寫。Q 未啟用。

## 目前範圍

- P、D、H、F 計算、事件與負債帳本、固定事件重播及離線評估。
- 可選的本地自主收尾；保留 F≥0.7 或 H≥0.8 的待收尾條件。
- 依已保存探索分支顯示探索成果，並提供本人可讀的本地除錯圖表。
- 使用既有登入、session、角色、修課名單與對話擁有者檢查。

這次提交不包含本地替代登入、Google 停用、憑證產生／覆寫、合成名單自動開通，
也不包含原始對話、資料庫、金鑰、環境檔或執行報告。

## 參數與操作

[`initial-parameters.json`](initial-parameters.json) 保留初始設定。
[`local-research-parameters.json`](local-research-parameters.json) 是目前研究使用的設定快照，
與 staging 實際設定一致（2026-12-10 版）：theta_p=1、未封頂軸與證據更新開關，
加上防繞圈 `drill_limit=5`、`ambiguous_limit=2`（語意策略移除後沒有作用）、
`settle_answered`（答過的題目由伺服器結清）與 `faithful_closing`（收尾語忠於學生），
其餘公式與參數保持既有值。這些數值未經校準。
不應將 F 解讀成已校準機率、完成率或人格評分。
[`local-research-parameters-novelty.json`](local-research-parameters-novelty.json) 是同一組設定加上
全場新意預算 `novelty_tau=150`，並把收尾門檻提高到 `ready_threshold=0.85`、`stagnation_threshold=0.9`
（2026-12-21，待需求方確認）：讓一直開新維度的對話也一定收得了尾，收尾時約 15 回合。τ=150 這組尚未以模擬驗證。

啟動與測試見 [local-testing.md](local-testing.md)。
固定人工案例見 [local-event-cases.md](local-event-cases.md)。
規格來源見 [ADDC v0.2](../../../docs/specs/ADDC-v0.2-draft.md)、
[本地自主收尾](../../../docs/specs/ADDC-v0.2-local-autonomy.md)、
[本地改良決策](../../../docs/specs/ADDC-v0.2-local-refinement.md) 與
[Phase A 紀錄（已移除）](../../../docs/specs/ADDC-v0.3-phase-a.md)。

## 離線驗證

```powershell
cargo test --test dialogue_scoring --test argument_registry --test exploration_loops --test exploration_prompts
python -m unittest discover -s eval/dialogue_scoring -p 'test_*.py'
```

`replay_addc`、`calibrate.py`、`evaluate.py` 與 `audit_experiments.py` 沿用現有離線工具，
不自動發起模型呼叫或載入候選參數。敏感輸入與產出只存 Git 忽略的 `backend/eval/results/`。

## 未完成與研究邊界

- 事件提取與引用仍可能漏失；拒收或未知不能當成零進展。
- 探索方向仍可能被提取成過於概括的單一 Topic；多邊形只能呈現已保存的有效軸。
  依本次主要討論方向形成動態多邊形的需求仍待後續處理，本次不修改提取器或圖表。
- 高並行逾時及其他待完成整合仍保留；較低並行度或重跑通過不代表已修復。
- 真模型語意品質、獨立人工標註、參數校準、模型比較及正式部署切換尚未定案。

研究階段凍結功能開發，先以數學推導及固定事件序列檢驗模型，再共同決定是否修改。
