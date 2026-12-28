# 成就徽章清單（#741）

12 個成就、20 枚徽章的正式圖稿與使用規則，供成就圖鑑（#94）與 Vedute 頁面（#682）使用。成就與等級依 [S-07.3](../specs/S-07.3-achievements.md) 的識別碼對應；圖稿已接上「點數與任務」的「成就」分頁（#94，`features/tasks/achievements.tsx`）。

![20 枚徽章，含小尺寸、最小尺寸、單色版與未解鎖](achievement-badges/preview.png)

## 正式圖稿

全部為本專案自行繪製的 SVG（64×64 畫布），沒有使用外部素材或套件。檔名是 `<成就識別碼>-<等級>.svg`；單一解鎖的成就等級固定是 `1`，分級成就 `1` 是銅、`2` 是銀、`3` 是金。

- 已解鎖（彩色）：[`frontend/src/assets/achievement-badges/`](../../frontend/src/assets/achievement-badges/)
- 未解鎖：[`frontend/src/assets/achievement-badges/locked/`](../../frontend/src/assets/achievement-badges/locked/)，檔名相同
- 單色版（列印或只能用一種顏色時）：[`docs/design/achievement-badges/mono/`](achievement-badges/mono/)，檔名相同

| 成就（S-07.3） | 顯示名稱 | 圖案 | 檔名與預設門檻 |
| --- | --- | --- | --- |
| 初試問答 | 初試問答 | 對話框裡的問號 | `first_dialogue-1`：1 場 |
| 累積對話 | 思辨之路 | 通往神殿的路 | `dialogue_path-1`：5 場<br>`dialogue_path-2`：20 場<br>`dialogue_path-3`：50 場 |
| 高分思辨 | 思辨高手 | 智慧女神的貓頭鷹 | `sharp_reasoner-1`：任一維度 5 分 |
| 連續三天 | 連續三天 | 日曆上的羅馬數字 III | `three_day_streak-1`：連續 3 天 |
| 第一桶金 | 第一桶金 | 裝滿金幣的桶子 | `first_task_reward-1`：首次領取任務獎勵 |
| 時尚入門 | 時尚入門 | 哲學家披袍（古希臘長衣外斜披一塊布） | `first_character_part-1`：首次解鎖部件 |
| 持之以恆 | 持之以恆 | 火炬 | `steady_thinker-1`：連續 7 天<br>`steady_thinker-2`：連續 14 天<br>`steady_thinker-3`：連續 30 天 |
| 百場思辨 | 百場思辨 | 對話框裡的 C（羅馬數字 100） | `hundred_dialogues-1`：100 場 |
| 廣泛涉獵 | 廣泛涉獵 | 羅盤 | `wide_explorer-1`：10 個不同題目 |
| 面面俱到 | 面面俱到 | 六角雷達圖 | `all_rounder-1`：6 個維度都 4 分以上 |
| 任務達人 | 任務達人 | 打勾的任務板 | `task_regular-1`：10 次<br>`task_regular-2`：30 次<br>`task_regular-3`：60 次 |
| 造型收藏家 | 造型收藏家 | 帽子與眼鏡 | `style_collector-1`：3 件<br>`style_collector-2`：8 件<br>`style_collector-3`：15 件 |

管理者可以修改門檻，所以圖案裡的 III 與 C 只對應預設值，實際條件一律以文字為準。

## 使用規則

- **種類**：單一解鎖是波浪邊加緞帶，分級是圓牌加底座，用形狀就能區分。
- **等級**：銅 1 顆星；銀 2 顆星、半圈月桂；金 3 顆星、整圈月桂。旁邊必須有「銅／銀／金」文字，不能只靠圖或顏色。
- **線條**：深咖啡細線（`ink-soft` #4A4038，外框在 64 畫布上寬 1.26），與任務圖示（#740）一致；未解鎖同色，單色版用墨色 `ink`。
- **光澤**：銅是外框一小段暗金反光；銀是外框白色亮邊、牌面兩道淡藍灰斜光；金是外框長亮邊、牌面寬斜光與兩顆星芒。光澤是圖稿的一部分，不會動；未解鎖與單色版沒有光澤。小尺寸看不清楚光澤，不能只靠它分辨等級。
- **未解鎖**：灰色、虛線外框，看得出圖案。旁邊必須有「未解鎖」文字。直接使用 `locked/` 的圖，不要把彩色版調淡。
- **大小**：主圖建議 96px，等級列用 40px，最小 32px。32px 時看不清楚星星，要靠等級文字。
- **底色**：可放在白底、紙色底與赭金淡底；線條是深咖啡色，不要放在深色底。
- **顏色**：只用 `tokens.css` 的顏色，SVG 裡寫的是同一組色碼。銅級的外框與底座用 `--badge-bronze` #9A5A36，這個顏色只能用在徽章圖形。改 token 時要一起更新。
- **可及性**：徽章是裝飾（`alt=""`），名稱、等級、是否解鎖都由文字提供，不重複朗讀。
- **管理者新增的成就**：沒有對應徽章，成就圖鑑改用 Lucide `trophy`（#94）。

三種底色（每列左邊 6 枚已解鎖、右邊 6 枚未解鎖）：

![白底、紙色底、赭金淡底上的徽章](achievement-badges/backgrounds.png)

## 應用示例

在實際的「點數與任務」頁暫時開啟成就分頁、放入徽章後拍攝，資料是合成的，這些程式沒有留在版本裡。手機圖隱藏了底部導覽列，以免遮住卡片。卡片的排版只是示意，正式版面見 `DESIGN.md` 與 #94 的基準截圖。

| 375 | 768 | 1440 |
| --- | --- | --- |
| ![手機版成就圖鑑](achievement-badges/achievements-mobile.png) | ![平板版成就圖鑑](achievement-badges/achievements-tablet.png) | ![桌機版成就圖鑑](achievement-badges/achievements-desktop.png) |

S05 的成就入口是頁面上方的「成就」分頁，只有文字，不需要徽章。

## 待確認

- **S06 的示意名稱與「搖滾蘇格拉底」**：S-07.3 沒有這些成就，依 #741 列為佔位，不繪製。
- **S06 照片版**：是否改用照片。目前以這組徽章交付。
- **動態效果**：這批是靜態圖稿。光澤掃過、解鎖與升級的動畫沒有包含，屬於 #94。
- **Figma 核對**：本清單沒有逐一對照 Figma 的 S05、S06 節點，徽章的大小與位置仍需設計負責人確認。
