# 3D 蘇格拉底

共用元件 `<Companion outfit={outfit} />`。規則以 [S-07.1](../../../../../docs/specs/S-07.1-character-parts.md) 與 [DESIGN.md](../../../../../DESIGN.md)「蘇格拉底角色」為準。

```tsx
import { Companion } from '@/components/vedute/companion/companion'

<Companion outfit={{ clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: 'olive_wreath' }} />
```

- 每個欄位放一個部件識別碼，`null` 是不穿戴。後端給了這個版本還不認得的識別碼時，該欄位當成空的。
- 高度預設 400px，用 `className` 調整，例如 `className="h-60"`；無法顯示 3D 時的說明也算在這個高度裡。
- 加上 `turnOnChange` 時，換上部件後會轉一圈（1.2 秒），不論原本朝哪個方向，最後都停在正面；使用者一操作就停止，減少動態時直接回到正面。
- `celebration` 給一個會變的數字，每次改變角色就原地跳兩下（1.1 秒），例如儲存成功時；0 不動作，使用者一操作就停止，減少動態時不播。
- 同一頁只放一個。Three.js 在元件出現時才下載。
- 要等使用者操作才載入 3D 的頁面，先放 `<CompanionStill alt={…} />`：同樣的畫框與背景，裡面是預設造型的圖片。兩者給相同的 `className`，切換時版面不變。
- 瀏覽器不支援 WebGL 2 時顯示固定的預設造型，**不會反映穿戴**，所以頁面要另外用文字標示目前穿戴的部件。

## 首批部件清單

由 [#90](https://github.com/2026software-3/socrates-chat/issues/90) 匯入 `store_parts`。識別碼與 `parts-index.ts` 相同，同類排序是固定值，1 是免費的第一件。前端不使用這裡的名稱，畫面上的名稱以後端資料為準。

| 類別 | 排序 | 識別碼 | zh-TW | en | es |
| --- | --- | --- | --- | --- | --- |
| 衣服 `clothes` | 1 | `robe_classic` | 古典長袍 | Classical robe | Túnica clásica |
| 衣服 `clothes` | 2 | `robe_trim` | 金邊禮袍 | Gold-trimmed robe | Túnica con ribete dorado |
| 衣服 `clothes` | 3 | `top_06` | 休閒西裝 | Casual suit | Traje informal |
| 鞋子 `shoes` | 1 | `sandals` | 涼鞋 | Sandals | Sandalias |
| 鞋子 `shoes` | 2 | `sneakers` | 運動鞋 | Sneakers | Zapatillas deportivas |
| 鞋子 `shoes` | 3 | `boots` | 長靴 | Tall boots | Botas altas |
| 配件 `accessory` | 1 | `round` | 復古圓框眼鏡 | Vintage round glasses | Gafas redondas retro |
| 配件 `accessory` | 2 | `sunglasses` | 經典墨鏡 | Classic sunglasses | Gafas de sol clásicas |
| 配件 `accessory` | 3 | `hoop` | 圓圈耳環 | Hoop earrings | Pendientes de aro |
| 帽子 `hat` | 1 | `olive_wreath` | 橄欖枝頭冠 | Olive wreath | Corona de olivo |
| 帽子 `hat` | 2 | `mortarboard` | 學士帽 | Graduation cap | Birrete |
| 帽子 `hat` | 3 | `straw_hat` | 草帽 | Straw hat | Sombrero de paja |

## 主題部件清單

規則見 [S-07.1 第 3.1 節](../../../../../docs/specs/S-07.1-character-parts.md#31-主題系列2026-12-23-需求方決定擴充)。同類排序從 11 開始，排在首批之後。

| 主題 | 類別 | 排序 | 識別碼 | zh-TW | en | es |
| --- | --- | --- | --- | --- | --- | --- |
| 農曆新年（[#1276](https://github.com/2026software-3/socrates-chat/issues/1276)） | 衣服 `clothes` | 11 | `lunar_gown` | 長褂 | Lunar New Year gown | Túnica de Año Nuevo lunar |
| 農曆新年 | 鞋子 `shoes` | 11 | `embroidered_shoes` | 繡花布鞋 | Embroidered cloth shoes | Zapatos de tela bordados |
| 農曆新年 | 帽子 `hat` | 11 | `fortune_hat` | 招財帽 | Fortune hat | Gorro de la fortuna |
| 畫家（[#1277](https://github.com/2026software-3/socrates-chat/issues/1277)） | 衣服 `clothes` | 12 | `painter_smock` | 畫家罩衫 | Painter's smock | Blusón de pintor |
| 畫家 | 配件 `accessory` | 11 | `ear_brush` | 耳後畫筆 | Paintbrush behind the ear | Pincel tras la oreja |
| 畫家 | 帽子 `hat` | 12 | `beret` | 貝雷帽 | Beret | Boina |
| 醫生（[#1278](https://github.com/2026software-3/socrates-chat/issues/1278)） | 衣服 `clothes` | 21 | `doctor_coat` | 醫師袍 | Doctor's coat | Bata de médico |
| 醫生 | 鞋子 `shoes` | 21 | `doctor_shoes` | 黑色醫師鞋 | Doctor's shoes | Zapatos de médico |
| 醫生 | 配件 `accessory` | 21 | `face_mask` | 口罩 | Face mask | Mascarilla |
| 聖誕節（[#1279](https://github.com/2026software-3/socrates-chat/issues/1279)） | 衣服 `clothes` | 22 | `santa_suit` | 聖誕裝 | Santa suit | Traje de Papá Noel |
| 聖誕節 | 鞋子 `shoes` | 22 | `santa_boots` | 聖誕靴 | Santa boots | Botas de Papá Noel |
| 聖誕節 | 帽子 `hat` | 21 | `santa_hat` | 聖誕帽 | Santa hat | Gorro de Papá Noel |

縮圖是 `src/assets/companion-parts/<識別碼>.webp`，頁面用 `part-images.ts` 的 `partImage(id)` 取得。

## 新增一個部件

以橄欖枝頭冠（`hats.ts` 的 `oliveWreath`）為例：

1. 在 `parts-index.ts` 的 `partIds` 加上識別碼，與後端 `store_parts.id` 相同，之後不可改名。
2. 在對應的檔案（`clothes.ts`、`shoes.ts`、`accessories.ts`、`hats.ts`）寫一個函式，用 `shapes.ts` 的形狀組出部件：`oval`（橢球）、`ring`（圓環）、`cord`（等粗的線）、`stroke`（兩端漸細的線）、`turned`（繞 Y 軸旋轉成形，例如靴筒與帽冠）、`blossom`（梅花）、`furBand`／`furStrip`／`pompom`（毛邊與毛球）、`sock`（沿著路徑彎折的布套，例如垂下的帽尖），其他形狀用 `mesh` 包住 Three.js 的 geometry。
3. 每個形狀都要指定 `pigments.ts` 裡的顏料。銅版線條、外框與淡彩由顏料決定，不用另外設定材質；沒有合用的才新增，色碼寫在 `src/styles/tokens.css` 的 `--companion-*`。
4. 在 `parts.ts` 登記這個函式。漏掉時 `npm run typecheck` 會失敗。
5. 執行 `npm run dev`，打開 `/__design/companion`，換上部件並轉一圈，搭配其他部件檢查有沒有穿模。
6. 產生縮圖：`npm run companion:images -- <識別碼>`，輸出 `src/assets/companion-parts/<識別碼>.webp`（512×512、透明）；衣服、配件與帽子另外輸出頭像用的 `src/assets/companion-avatars/<識別碼>.webp`。新帽子還要在 `avatar-layers.ts` 的 `crops` 選取景（`width` 越小，臉越小、帽子越完整；`middle` 越小，畫面越往下移），在 `/account` 確認整頂帽子看得到，漏掉時 `npm run typecheck` 會失敗。改到 `figure.ts` 或素色長衫時，用 `avatar` 重新產生頭像的底圖。
7. 執行 `npx vitest run src/components/vedute/companion`。它會檢查每個部件的幾何、換裝後釋放資源，以及最重的一套穿搭不超過 45 個網格、10 萬個三角形。

`model.test.ts` 裡的部件清單也要加上新的識別碼。

## 改到 3D 的 PR 要跑效能測試

新增或修改部件、畫風、相機時，在至少一支真手機上測過，並把結果寫進 PR：手機型號、瀏覽器、穿搭、角色多久出現、旋轉順不順。模擬器用的是電腦的效能，不能代替。

手機與電腦連同一個 Wi-Fi，執行 `npm run dev -- --host`，用手機打開終端機顯示的網址加上 `/__design/companion`，換上最重的一套並轉幾圈。需要每秒張數時，向 @whyhugo 要量測頁。

2026-12-23 的結果，供比較（西裝、運動鞋、墨鏡、頭冠）：

| 手機晶片 | 旋轉平均 | 最慢的一張 | 角色出現 |
| --- | --- | --- | --- |
| Adreno 618（中階） | 每秒 60 張 | 33 毫秒 | 974 毫秒 |
| Adreno 740（高階） | 每秒 59 張 | 67 毫秒 | 392 毫秒 |

## 位置

Y 軸朝上，臉朝 +Z，鞋底在 y = 0.2。

| 部件 | 座標 | 定位 |
| --- | --- | --- |
| 衣服 | 全身座標 | 肩膀約 y = 2.4；袖子用 `figure.ts` 的 `arm(part, side)`，跟手臂對齊 |
| 鞋子 | 全身座標 | 每隻腳用 `ankle(side)` |
| 配件、帽子 | 頭部座標：原點在頭的中心 | 頭頂 y = 1.03，眼睛 y = 0.05；兩側捲髮外緣約 x = ±1.1 |

欄位是空的時候，衣服換成素色長衫，鞋子換成赤腳（`parts.ts` 的 `emptyParts`）。

## 檔案

| 檔案 | 內容 |
| --- | --- |
| `paint-splash.ts` | 畫家罩衫上的顏料漬 |
| `figure.ts` | 身體、臉、頭髮與鬍子 |
| `engraving.ts` | 銅版淡彩的 shader；`print` 把一個部件依顏料合併成少數網格 |
| `model.ts` | 換裝與釋放資源，不需要畫布 |
| `view.ts` | 相機、底座與 WebGL |
| `avatar-layers.ts` | 頭像要疊哪些圖片與取景，由 `vedute/avatar.tsx` 使用 |
| `companion.tsx` | React 元件：旋轉、載入中、無法顯示 3D |
