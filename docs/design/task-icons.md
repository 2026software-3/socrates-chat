# 任務圖示清單（#740）

「點數與任務」8 種任務的正式圖示、使用規則，以及相關畫面的圖示來源。任務依 [S-07.4](../specs/S-07-points-and-tasks.md) 的識別碼對應；圖示由 `TaskCard` 依任務識別碼顯示（#1005）。

![8 個任務圖示，含 48、32、24 像素與單色版](task-icons/preview.png)

## 正式圖示

全部為本專案自行繪製的 SVG（64×64 畫布），沒有使用外部素材或套件。檔名就是任務識別碼。

- 彩色版（畫面使用）：[`frontend/src/assets/task-icons/`](../../frontend/src/assets/task-icons/)`<id>.svg`
- 單色版（列印或只能用一種顏色時）：[`docs/design/task-icons/mono/`](task-icons/mono/)`<id>.svg`

| 識別碼 | 任務 | 週期 | 圖案 |
| --- | --- | --- | --- |
| `daily_dialogue` | 每日對話 | 每日 | 一個對話框 |
| `daily_second_dialogue` | 再想一題 | 每日 | 兩個對話框，前面那個是紅粉筆問號 |
| `daily_practice` | 自主練習 | 每日 | 蠟板與刻筆 |
| `weekly_dialogue` | 每週對話 | 每週 | 對話框裡的神殿，5 根柱子 |
| `weekly_active_days` | 持續思考 | 每週 | 油燈，3 朵火焰 |
| `weekly_topics` | 換個題目 | 每週 | 3 張不同的題目卡 |
| `weekly_practice` | 練習時光 | 每週 | 沙漏與刻筆 |
| `weekly_daily_tasks` | 每日小成 | 每週 | 3 枚打勾的圓牌 |

圖案裡的數量（5 根柱子、3 朵火焰等）取自 S-07.4 的預設目標。管理者可以修改目標，所以數量只是裝飾，實際目標一律以文字為準。

## 使用規則

- **每日與每週**：每日是圓形外框加一圈短刻度，每週是方形外框加底部 7 格。用形狀區分，不只靠顏色。
- **大小**：三種寬度都用 72px，放在任務名稱上方置中。同一組只有一或兩個任務、改成一列一張時，放在卡片最左邊，用 56px。最小 32px；24px 只看得出外框與大致圖案，不建議使用。
- **線條**：深咖啡細線（`ink-soft` #4A4038，外框在 64 畫布上寬 1.4），單色版用墨色 `ink`、粗細相同。新增圖示時沿用。
- **顏色**：只用 `tokens.css` 既有的顏色，SVG 裡寫的是同一組色碼。改 token 時要一起更新。
- **狀態**：未達標、可領取、領取中、已領取都用同一張圖，不變淡、不換色。狀態由卡片底色、按鈕與文字表示。
- **可及性**：圖示是裝飾（`alt=""` 或 `aria-hidden="true"`），旁邊已有任務名稱，不重複朗讀。
- **不認得的任務**：前端沒有對應圖示時不顯示圖示，名稱照 `task-name.ts` 退回週期名稱。

## 應用示例

#740 定稿時在任務頁暫時放入圖示拍攝，資料是合成的；目前畫面以 `frontend/tests/e2e/__screenshots__/student-gamification.spec.ts/` 的截圖為準。手機圖隱藏了底部導覽列，以免遮住卡片。

| 375 | 768 | 1440 |
| --- | --- | --- |
| ![手機版任務頁](task-icons/tasks-mobile.png) | ![平板版任務頁](task-icons/tasks-tablet.png) | ![桌機版任務頁](task-icons/tasks-desktop.png) |

已領取（第一張卡）：

![每日對話已領取的任務卡](task-icons/claimed.png)

## 各畫面的圖示來源

依現有程式、`DESIGN.md` 與 #740 的盤點整理。

| 畫面 | 位置 | 圖示 | 來源 |
| --- | --- | --- | --- |
| S05 點數與任務 | 任務主圖 | 上面 8 個 | 新繪製 |
| S05 | 領取按鈕（未達標、可領取、領取中） | `trophy` | 沿用 Lucide |
| S05 | 已領取 | `circle-check` | 沿用 Lucide |
| S05 | 進度、點數 | 不用圖示，用文字與進度條 | 沿用 Vedute `TaskProgress` |
| S05 | 讀取或領取失敗 | `Alert`、`Toast` 內建圖示 | 沿用 Vedute |
| S07 點數紀錄 | 完成對話 | `message-circle` | 沿用 Lucide |
| S07 | 任務 | `list-checks` | 沿用 Lucide，不換成 8 個任務圖示 |
| S07 | 成就 | `trophy` | 沿用 Lucide |
| S07 | 商店兌換 | `store` | 沿用 Lucide |
| S07 | 點數調整 | `sliders-horizontal` | 沿用 Lucide |
| E87 任務數值設定 | 任務列 | 目前沒有圖示；要加時用同一組 8 個 | 待 E87 重畫 |

S07 不換圖示，是因為點數紀錄只提供任務週期，不提供是哪一種任務。

## 待確認

- **S05 照片版**：任務主圖是否改用照片。目前以這組圖示交付。
- **S05 的換裝任務示意**：S-07.4 沒有這種任務，不繪製。
- **E87 舊稿的基礎／進階／小組／限時／額外**：S-07.4 沒有這些分類，不繪製，等 E87 重畫時確認。
- **Figma 核對**：2026-12-27 已把 Figma 的 S05 正式版與三種已領取狀態（三種寬度）的任務卡，更新成與程式相同的排法與顏色，8 個圖示做成元件，放在 Guideline 頁的 [Icons (Task)](https://www.figma.com/design/zW14xVQcXF8S5rQuD6YzDM/socrates-chat?node-id=3712-4043)。圖示的大小與位置由設計負責人於同日確認：比照成就卡，置中放大。S05 照片版、S07、E87 沒有對照。
