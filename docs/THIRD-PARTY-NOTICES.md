# 第三方聲明

本專案以 [MIT](../LICENSE) 授權。所有依賴（Rust crates、npm 套件）皆為寬鬆授權，沒有 GPL／AGPL 等強 copyleft（盤點於 2026-10-03，依據 `Cargo.lock` 與 `package-lock.json`）。

以下是必須保留的聲明：被複製進本 repo 的程式碼，與會被打包進建置產物的字型。

## 由第三方資料產生的內容

`backend/src/ai/lang_check.rs` 的 `SHARED_HANZI`（約 170 個「繁體中文也使用」的漢字）由 [OpenCC](https://github.com/BYVoid/OpenCC) 的簡轉繁字表 `STCharacters.txt` 產生（取以自己為繁體候選之一的字），該字表經 `hanconv` crate 散布。OpenCC 以 Apache License 2.0 授權，版權屬 OpenCC 作者與貢獻者；授權全文見 OpenCC 原始碼庫。

## 複製進原始碼的程式碼

shadcn/ui 的元件原始碼被複製進本 repo（並依需求修改），MIT 要求保留原作者的版權與授權聲明。

| 來源 | 本專案中的位置 | 版權 |
| --- | --- | --- |
| [shadcn/ui](https://github.com/shadcn-ui/ui) | `frontend/src/components/ui/`、`frontend/src/lib/utils.ts` | Copyright (c) 2023 shadcn |

使用 MIT 條款，授權文字如下（`<版權人>` 依上表代入）：

```text
MIT License

Copyright (c) <版權人>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 打包進建置產物的字型

Inter 字型（`@fontsource-variable/inter`）與 Noto Sans TC 字型（`@fontsource-variable/noto-sans-tc`）會被打包進前端建置產物。

- Inter：Copyright 2016 The Inter Project Authors (https://github.com/rsms/inter)。
- Noto Sans TC：Google Inc.（授權檔載明的著作權人）。

兩者皆以 SIL Open Font License, Version 1.1 授權。授權全文與 FAQ：https://openfontlicense.org 。完整文字也隨套件放在 `node_modules/@fontsource-variable/inter/LICENSE` 與 `node_modules/@fontsource-variable/noto-sans-tc/LICENSE`。

`frontend/src/assets/fonts/noto-serif-tc-*.woff2` 是 Noto Serif TC（https://github.com/google/fonts ，`ofl/notoseriftc`）的子集，由 `scripts/ui-font/build.py` 產生，同樣以 SIL Open Font License, Version 1.1 授權。

## 由後端提供的 Redoc

API reference 頁面（`GET /api/docs`）使用的 Redoc 2.5.4 bundle 被複製進原始碼並由後端自己提供，不依賴外部 CDN。

| 來源 | 本專案中的位置 | 版權 |
| --- | --- | --- |
| [Redoc](https://github.com/Redocly/redoc) 2.5.4（npm 套件 `redoc`，MIT；`redoc.standalone.js` 與 npm 套件內容逐位元相同） | `backend/src/redoc/redoc.standalone.js` | Copyright (c) 2015-present, Rebilly, Inc. |

Redoc 的授權文字在 `backend/src/redoc/LICENSE`；bundle 內含的其他套件的授權聲明在 `backend/src/redoc/redoc.standalone.js.LICENSE.txt`。
