# 語意策略開／關 A/B 統計（#801，只在 staging）

`analyze.py` 比較 staging 上 `EXPLORATION_STRATEGY_MODE=ab` 分出的兩組對話。規格見 `docs/specs/decisions.md` 的「2026-12-11 staging 實驗：語意策略開／關 A/B」。

- 唯讀：SQL 包在 `BEGIN READ ONLY; ... ROLLBACK;` 裡，只讀計數、版本、時間、延遲與 token 數。
- 不輸出聊天原文、對話 ID、使用者 ID；不讀 `messages.content`。
- 只用 Python 標準函式庫。

## 納入哪些對話

同時符合以下條件的動態維度（`local_active`）對話：

1. 參數版本等於 `--parameter-version`（建立時的參數快照）。
2. 對照組的提示詞版本是 `--control-prompt`（預設 `addc-local-v0.2.10`），策略組是 `--strategy-prompt`（預設 `addc-local-v0.3.1-phase-a`）。這兩個版本的基底提示詞相同。2026-12-20 起新對話改用開放式提問的 `addc-local-v0.2.11`／`addc-local-v0.3.2-phase-a`（基底同樣相同），分析這批要加 `--control-prompt addc-local-v0.2.11 --strategy-prompt addc-local-v0.3.2-phase-a`，`--since` 用部署時間，不和舊批混算。同日稍後重寫的 `addc-socratic-v1`／`addc-socratic-v1-phase-a` 上線後，再改用 `--control-prompt addc-socratic-v1 --strategy-prompt addc-socratic-v1-phase-a`，`--since` 用該次部署時間。之後的 `addc-socratic-v2`／`addc-socratic-v2-phase-a` 同理，各版本分開分析。
3. 在 `--since`（A/B 開始時間，即改成 `ab` 後重建 app 的時間）之後建立。
4. 狀態裡記有分組（`state->'strategy_ab'->>'arm'`）。只開 `semantic` 時建立的對話沒有分組紀錄，不會混進來。

## 指標

| 指標 | 來源 |
| --- | --- |
| 場數、已結束、自然結束（伺服器判定收尾而結束）、自然結束率 | `conversations.status`、`exploration_evaluations.debug->>'actual_ended'` |
| 結束理由分布 | 自然結束那回合的 `exploration_evaluations.reason`；其餘結束記 `USER_OR_EXTERNAL_END`（學生按結束等），未結束記 `NOT_ENDED` |
| 到自然結束的回合數 | `conversations.turn_count` |
| 每回合回覆延遲 p50／p90 | `exploration_call_traces.measurements->'attempts'[].latency_ms`，同一回合各次嘗試相加（含重試），只算最後成功的回合 |
| 輸出／輸入 token | 同上的 `reported_output_tokens`、`reported_input_tokens`（供應商回報的才算） |
| 重試率、最後失敗率 | 嘗試超過一次的回合比例；所有嘗試都失敗的回合比例 |
| 探索資料被拒率與理由 | `exploration_evaluations.accepted`、`reason` |
| 策略驗證錯誤、衝突 | 每回合 `debug->'strategy_after'` 的 `validation_error`、`conflicts`；以及最終狀態有錯誤或衝突的場數 |

自然結束率另附 Fisher 精確檢定的雙尾 p 值（以對話為單位）。延遲與 token 是把各場的回合合在一起算的分位數，同一場的回合彼此不獨立，只當描述統計看。

## 用法

在 repo 根目錄執行。`ssh msi_cubi` 那段只做唯讀查詢；不要用裸 `docker` 指令（本機的 docker context 指向正式主機）。

```bash
A="uv run --no-project scripts/strategy-ab/analyze.py"
$A sql --parameter-version <參數版本> --since 2026-12-12T10:00:00+08:00 > /tmp/strategy-ab.sql
ssh msi_cubi 'docker exec -i socrates-staging-staging-db-1 psql -U socrates -d socrates -At -v ON_ERROR_STOP=1' \
  < /tmp/strategy-ab.sql | $A report            # 加 --json 輸出 JSON
```

參數版本可以這樣查（也是唯讀）：

```bash
printf "BEGIN READ ONLY;\nSELECT parameter_version, prompt_version, count(*) FROM exploration_states WHERE mode='local_active' GROUP BY 1,2 ORDER BY 1,2;\nROLLBACK;\n" \
  | ssh msi_cubi 'docker exec -i socrates-staging-staging-db-1 psql -U socrates -d socrates -At'
```

### 用 A/B 之前的資料驗證 SQL

A/B 開始前沒有分組紀錄，用 `--legacy-arms` 依「有沒有策略狀態」歸組，只用來確認 SQL 跑得動、數字合理，**不能當成 A/B 結果**（版本、時間都混雜）。2026-12-11 的試跑：

```bash
$A sql --parameter-version addc-local-p1-uncapped-evidence-v2-win5-amb2-settle-close-20261210 \
  --since 2026-12-01T00:00:00+08:00 --strategy-prompt addc-local-v0.3.0-phase-a --legacy-arms > /tmp/trial.sql
```

結果：策略組 19 場、17 場已結束、15 場自然結束（`MODEL_THRESHOLD_TOPIC_FINISHED`）、到自然結束中位數 15 回合；283 個回覆回合，延遲 p50 10.3 秒、p90 15.1 秒，輸出 token p50 約 1614；探索資料被拒率 7.8%；策略驗證錯誤 20.6%、衝突 30.1% 的回合，最終狀態有錯誤 4 場、有衝突 6 場。這組參數版本沒有對照組的對話。不加 `--legacy-arms` 時同條件是 0 場（還沒有分組紀錄），符合預期。
