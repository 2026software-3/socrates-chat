# 首次使用指引・原型（#737）

2026-12-28 定案，給 #738 實作時參考。規則以 [`docs/specs/decisions.md`](../../docs/specs/decisions.md)「首次使用指引」為準，三種寬度的畫面在 [Figma [03]](https://www.figma.com/design/zW14xVQcXF8S5rQuD6YzDM/socrates-chat?node-id=3765-20115)。資料都是合成的。

## 怎麼看

```bash
python3 -m http.server 4737 --bind 127.0.0.1 --directory prototypes
```

打開 http://localhost:4737/f-onboarding/ ，上方可以換寬度、情境、語言與減少動態。需要連網載入字型。

| 檔案 | 內容 |
| --- | --- |
| `index.html` | 外框：切換寬度與情境 |
| `app.html`、`app.js`、`style.css` | 模擬的學生畫面，單獨打開就是實際尺寸 |
| `guide.js` | 指引本體：遮罩、紅粉筆框、字卡、鍵盤與焦點 |
| `copy.js` | 三語文案（`GUIDE` 就是要搬進 i18n 的內容） |
| `tokens.css` | 由 `frontend/src/styles/tokens.css` 轉出，不手改 |

背景用的是內頁雅典版（#1144）的外觀，但指引不指向任何地名、平面圖或頁首圖，換殼層不受影響。

## 現況盤點（main `83d5d8bd`）

學生登入後先過守門（`app/routes.tsx` 的 `Shell`）：未登入 → 停用 → 維護 → 強制改密碼 → 名單外，全部通過才有殼層。

| 步驟 | 路由 | 畫面上真的有的目標 | 載入與空狀態 |
| --- | --- | --- | --- |
| 找教室 | `/` | 教室卡 `PlateCard`＋「進入教室」 | 3 張 skeleton；沒有可選活動時是「前往個人練習」；失敗是 Alert＋重試 |
| 個人練習 | `/practice` | 題目列 `DirectoryRow`＋「開始練習」 | 3 列 skeleton；空題庫文字 |
| 選題（教室） | `/classrooms/:id/activities` | 「下一步」大卡，或清單列的「開始討論」 | 2 列 skeleton；尚未開放的按鈕停用；沒有教室時一句說明 |
| 題目詳情（可跳過） | `/topics/:id?activity=`、`/practice/:id` | 頁尾動作列的「開始討論／開始練習」 | 整頁 skeleton |
| 第一次對話 | `/conversations/:id` | 開場提問、輸入列（輸入框、麥克風、語音） | 整頁 skeleton；404 與錯誤是 Alert |

三種寬度的差異：

- **375**：沒有側欄，底部固定分頁列（我的教室、個人練習、我的對話、廣場）；教室卡一欄；題目列的按鈕換到下一行；對話頁沒有分頁列。
- **768**：側欄收進 ☰ 抽屜，預設看不到；教室卡兩欄；沒有底部分頁列。
- **1440**：側欄常駐；教室卡三欄；對話頁左邊多出題目與蘇格拉底。

所以指引**不指向側欄或分頁列**，只指內容區的卡片、按鈕與輸入框，三種寬度才會是同一套。

「開始討論」會真的建立一場對話，而且同一活動的同一題只能有一場（`decisions.md` S-04.7）。指引不能替學生按。

## 流程：三步

| 步 | 目標 | 為什麼需要 | 怎麼往下 |
| --- | --- | --- | --- |
| 1 選教室 | 全部教室卡 | 首頁沒有寫「活動在教室裡面」 | 「下一步」進第一間，或直接按任何一間 |
| 2 選題 | 「下一步」大卡；沒有就是第一個可以開始的題目 | 讓學生知道按了就開始、可以中途離開 | **沒有「下一步」**，要自己按亮起來的按鈕 |
| 3 說第一個想法 | 輸入列，同時亮出開場提問 | 說明蘇格拉底只追問、不給答案 | 「完成」，焦點直接進輸入框；直接開始打字也算完成 |

- 「上一步」只在第 2 步出現。第 3 步時對話已經建立，退回去會讓人以為沒開始。
- 「略過」在第 1、2 步都有，Esc 相同。第 3 步只剩「完成」，Esc 視為完成。
- 不另外做歡迎頁；結束討論、點數、換裝都不教，那些畫面自己有說明。
- 走錯路時跟著使用者走：進題目詳情頁時，第 2 步改指那一頁的開始按鈕（原型沒有做這一頁）。

替代：

| 情況 | 改成 |
| --- | --- |
| 沒有可選的教室 | 第 1 步指「前往個人練習」，第 2 步指題目列 |
| 教室裡沒有能開始的題目 | 第 2 步說明原因，「下一步」帶去個人練習 |
| 題庫也是空的 | 不出現指引，畫面自己的空狀態就夠 |

## 文案

| | 繁體中文 | English | Español |
| --- | --- | --- | --- |
| 進度 | 第 1 步，共 3 步 | Step 1 of 3 | Paso 1 de 3 |
| 按鈕 | 略過／上一步／下一步／完成 | Skip / Back / Next / Done | Omitir / Atrás / Siguiente / Listo |
| 1 | **先選一間教室**<br>老師開的討論都在教室裡。之後也可以到「個人練習」自己找題目。 | **Choose a classroom first**<br>Your teacher’s discussions are inside. Later, you can also find topics yourself in Personal practice. | **Primero, elige un aula**<br>Ahí están los debates de tu clase. Más adelante también puedes buscar temas en Práctica personal. |
| 1，沒有教室 | **先從個人練習開始**<br>現在沒有開放的活動，先自己挑一題。個人練習的對話老師看不到。 | **Start with personal practice**<br>No activities are open right now, so pick a topic yourself. Teachers can’t see your practice conversations. | **Empieza con la práctica personal**<br>Ahora no hay actividades abiertas, así que elige un tema por tu cuenta. El profesorado no puede ver estas conversaciones. |
| 2 | **選一題開始**<br>按亮起來的按鈕，就會和蘇格拉底開始對話。中途可以離開，之後從「我的對話」接著聊。 | **Pick a topic to begin**<br>Press a highlighted button to start talking with Socrates. You can leave at any time and continue later from My conversations. | **Elige un tema para empezar**<br>Pulsa un botón resaltado para conversar con Sócrates. Puedes salir cuando quieras y seguir después en Mis conversaciones. |
| 2，沒有題目 | **這間教室目前沒有能開始的題目**<br>先到「個人練習」挑一題，等老師開放再回來。 | **Nothing to start in this classroom right now**<br>Pick a topic in Personal practice for now, and come back when your teacher opens one. | **Ahora no hay temas para empezar en esta aula**<br>Elige uno en Práctica personal y vuelve cuando se abra alguno. |
| 3 | **說出你的第一個想法**<br>蘇格拉底不會給答案，只會繼續問。想到什麼就寫什麼，不用先想好。 | **Share your first thought**<br>Socrates won’t give you answers, only more questions. Write whatever comes to mind. It doesn’t have to be polished. | **Comparte tu primera idea**<br>Sócrates no te dará respuestas, solo más preguntas. Escribe lo que se te ocurra; no tiene que ser perfecto. |
| 略過後的通知 | 想再看一次，按頁尾的「使用說明」。 | To see this again, open User guide at the bottom of the page. | Para verla otra vez, abre Guía de uso al final de la página. |

## 外觀

- 遮罩：墨色 48%，同確認對話框。
- 亮起來的範圍：外擴 6px，2px 紅粉筆框，0.7 秒畫一圈。
- 字卡：沿用 Toast 的紙底、1.5px 墨框、內側淡墨版痕線，沒有投影。寬 360；手機左右各留 16。
- 進度：三段刻線，走過的刻深，另有文字「第 1 步，共 3 步」。
- 位置：平板與桌機依序試右、下、上、左；手機貼底，目標在下半部時放目標上方。手機橫放時靠左或靠右，讓開主要按鈕。

## 情境

**首次**
- Given 學生通過所有守門、帳號還沒有任何對話、這個瀏覽器也沒有略過過，When 進到 `/`、登入轉場結束且教室清單載入完，Then 出現第 1 步。
- Given 同一位學生從連結直接打開其他頁，When 頁面載入，Then 不出現；下次進 `/` 才開始。

**重訪**
- Given 帳號已有對話（含已封存），When 進到 `/`，Then 不出現。
- Given 走到一半關掉頁面、還沒開始對話，When 再次進到 `/`，Then 從第 1 步重新開始。

**略過**
- Given 第 1 或第 2 步，When 按「略過」或 Esc，Then 遮罩立刻收掉，焦點到剛才亮著的按鈕，並以 Toast 說明從哪裡重看；之後不再自動出現。

**目標還在載入、不存在或消失**
- Given 清單還是 skeleton，When 等待中，Then 不出現遮罩，頁面照常可用。
- Given 讀取失敗，When 顯示 Alert，Then 不出現指引；重試成功後才出現。
- Given 指引正在顯示，When 目標從畫面消失（重新載入、活動剛截止），Then 立刻收掉遮罩，有新目標再重新指。
- Given 查詢「有沒有對話」失敗，Then 當作不是首次，不出現。

**沒有教室**
- Given 在名單內但沒有可選活動，When 進到 `/`，Then 第 1 步指「前往個人練習」。

**名單尚未開通**
- Given 帳號不在任何名單，When 登入，Then 只看到「尚未開通」，不出現指引，也不記成看過；開通後第一次進 `/` 才開始。

**強制改密碼**
- Given 使用臨時密碼，When 登入，Then 先改密碼；完成後進 `/` 才開始。

**減少動態**
- Given 系統開啟減少動態，When 出現或換步，Then 遮罩、框與字卡直接到位，沒有淡入、描線與移動；步驟與文案不變。

**鍵盤與焦點**
- Given 字卡出現，Then 焦點移到字卡。
- When 按 Tab，Then 只在字卡按鈕與亮起來的目標之間循環，被字卡擋住的目標會捲出來。
- When 按「完成」，Then 焦點進輸入框。When 點暗處，Then 沒有反應，焦點不跑掉。

**螢幕閱讀器**
- Given 字卡出現，Then 以 `role="dialog"`（不設 `aria-modal`，因為目標在字卡外也要能操作）報讀標題與內文；第幾步是可讀文字，刻線設 `aria-hidden`。
- Then 頂欄、側欄、分頁列與頁尾設 `inert`，結束後還原。

## 規則：決定、理由與沒採用的選項

| 規則 | 決定 | 理由 | 沒採用 |
| --- | --- | --- | --- |
| 「首次」怎麼判定 | 看**帳號有沒有對話**：`GET /api/conversations?limit=1`，再查一次 `archived=true` | 不用改後端；換裝置也準；共用電腦不會互相影響 | 後端存狀態：`users` 加 `onboarding_done_at`、`MeResponse` 與 `PATCH /api/me` 各加一個欄位、migration、OpenAPI 快照與測試，另開後端 Issue |
| 既有使用者 | 已有對話的不出現，還沒開始過的會出現 | 不必回填資料 | 上線日之後建立的帳號才出現 |
| 多角色帳號 | 同時是教師或管理者的不自動出現，可從頁尾看 | 他們進學生畫面多半是查看 | 有學生角色就出現 |
| 略過的記憶 | 存在這個瀏覽器，鍵值帶帳號 id。開始過對話後就不需要這個記號 | 代價小：略過後換裝置、又還沒開始對話時，會再看到一次 | 存在帳號（同上面的後端改動） |
| 完成的記憶 | 不另外存，有對話就是完成 | 不會有兩份狀態對不上 | 同上 |
| 重播 | 可以；頁尾「使用說明」就是入口，按了從第 1 步開始 | 一併解掉 #1015，不必另做說明頁 | 另做一頁說明 |
| 教師與管理者 | 這次不做；在有內容之前，他們的頁尾先收起「使用說明」 | 他們的第一件事是建教室、匯名單、設金鑰，跟學生完全不同，要另外設計 | 保留按鈕，繼續顯示「敬請期待」 |

重播時不看帳號狀態。第 2 步已有對話的題目按鈕是「繼續對話」，文案不寫按鈕名稱，所以不會對不上。

## 給 #738 的提醒

- 不需要新依賴。遮罩用 `clip-path` 開洞，洞裡的按鈕是真的可以按。
- 目標用穩定的 `data-guide` 屬性標在頁面元件上，不靠文字或 class。
- 原型用計時器模擬載入，正式版要等資料狀態。
- 強制改密碼頁的欄位在原型有下緣畫線動畫；正式頁面目前沒有（用的是原始輸入框，不是 Vedute 的 `Field`），那一頁不在 #738 的範圍。
- 公告列、通知列會把內容往下推，位置要跟著目標重算。

## 驗證過什麼（2026-12-28，內建瀏覽器 Chromium）

- 320、375、768、1440 與手機橫放（812×375）× 三語 × 三種情境：字卡都在畫面內、按鈕不溢出且至少 44、目標點得到（162 項，定案後重跑一次，全部通過）。
- 只用鍵盤從第 1 步走到輸入框；略過、重新整理、重播、上一步、目標消失、載入很慢。
- 375 寬三步的 axe 沒有 serious、critical。
- **沒驗證**：真的手機、Safari、VoiceOver 等螢幕閱讀器、手機鍵盤彈出時的位置。
