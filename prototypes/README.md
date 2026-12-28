# 視覺原型 prototypes

Vedute（廣場版畫）視覺方向的 HTML 原型，給前端實作時參考畫面與動畫。資料、帳號都是示意，跟正式前端程式無關。視覺規範見根目錄 [DESIGN.md](../DESIGN.md)，各頁設計稿在 [Figma](https://www.figma.com/design/zW14xVQcXF8S5rQuD6YzDM/socrates-chat)（從 [00] Guideline 開始讀）。

## 內容

| 檔案 | 內容 |
| --- | --- |
| [b-roman-forum/vedute.html](b-roman-forum/vedute.html) | **舊入口**（2026-12-25 由提案十一取代，只留作紀錄）：可以轉動的 3D 廣場版畫（排線著色、墨線輪廓、版痕框）。編號圖例就是導覽，I 廣場、II 講壇、III 檔案館、IV 元老院之門依序移動鏡頭；登入在元老院之門，成功後穿門、墨水淹滿畫面再進入內頁。 |
| [c-interior/index.html](c-interior/index.html) | **系統內頁（登入後）**：地名、平面圖與版畫已於 2026-12-26 改成雅典（見 [e-entry/11-agora/sidebar.html](e-entry/11-agora/sidebar.html)），其餘版面與動態仍以這份為準。Topbar＋廣場平面圖側欄＋版畫頁首。換頁時平面圖上的建築打開、Topbar 的拉丁名逐字刻出；手機改成底部分頁列＋平面圖面板。可以切換學生、教師與對話頁。細節見 [c-interior/README.md](c-interior/README.md)。 |
| [e-entry/](e-entry/README.md) | **入口重新設計提案**（#837）：共十一個登入前頁面，從 `e-entry/index.html` 切換。提案十一（雅典）2026-12-25 定案，正式程式在 `frontend/src/components/vedute/entry/`；其他提案只留作紀錄。 |
| [d-companion-3d/](d-companion-3d/PROPOSAL.md) | **3D 蘇格拉底換裝**：可旋轉、可換衣服、鞋子與配件。正式畫風是「銅版淡彩」。需要先 `npm ci`，啟動方式見 [PROPOSAL.md](d-companion-3d/PROPOSAL.md)。 |
| [e-argument-tree/](e-argument-tree/PROPOSAL.md) | **邏輯樹**：定案是 D 橄欖樹，放不下時點了才往上長、鏡頭帶過去。可以切換寬度、狀態與內容，其他方案留作紀錄。啟動方式與實作規劃見 [PROPOSAL.md](e-argument-tree/PROPOSAL.md)。 |
| [f-onboarding/](f-onboarding/README.md) | **首次使用指引**（#737，2026-12-28 定案）：遮罩＋三步字卡，可切換寬度、情境、語言與減少動態。給 #738 實作時參考。 |

其他入口提案（`a-plaza/`、`b-roman-forum/` 的 sticker-v1、moneta、salve）沒有採用，只留作紀錄，不再維護。

## 怎麼開

內頁會載入同資料夾的 css、js 與圖片，要用本機伺服器開：

```bash
python3 prototypes/serve.py
```

然後打開 http://localhost:4173/b-roman-forum/vedute.html ，登入後會進到內頁；也可以直接開 http://localhost:4173/c-interior/index.html 。需要連網，才能載入 CDN 上的函式庫與字型。這個伺服器會讓瀏覽器每次確認有沒有新檔；換成別的伺服器時，改版後可能要強制重新整理。

示意帳號：student@demo.tw、teacher@demo.tw、admin@demo.tw、outsider@demo.tw（名單外），密碼隨意輸入、不能空白。

## 注意

- 入口原型用 Three.js（3D 繪製）與 GSAP（動畫），正式前端也照這樣採用（2026-11-20，見 `docs/specs/decisions.md` S-11）。原型是從 CDN 載入；正式前端改用 npm 套件。
- 文案依 S-02.1：教師可以唯讀查看自己教室已結束活動的對話原文；進行中的對話與個人練習看不到。
