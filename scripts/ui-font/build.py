# /// script
# requires-python = ">=3.12"
# dependencies = ["fonttools[woff]==4.60.1"]
# ///
"""產生前端的中文子集字型。用法（在 repo 根目錄）：uv run scripts/ui-font/build.py

@fontsource 把 Noto Serif TC 切成一百多片，介面只用幾百個漢字卻散在二十幾片裡，每片都要整片下載。
這裡把介面用字、對話常用字各做成一個檔案；沒收進來的字仍由 @fontsource 的切片提供，不會缺字。
"""

import hashlib
import io
import re
import urllib.request
from pathlib import Path

from fontTools import subset

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "frontend/src"
CSS = SRC / "styles/ui-font.css"
FONT_COMMIT = "8b0a1d0f5983c89bc2b93f1b5fb55f9e252744b5"
FONT_URL = (
    f"https://raw.githubusercontent.com/google/fonts/{FONT_COMMIT}"
    "/ofl/notoseriftc/NotoSerifTC%5Bwght%5D.ttf"
)
FONT_SHA256 = "0077e18f57c6908f4a000969880940bdb0dad057c0e8d98b49dc364c3d1b09c6"

HEADER = """\
/* 由 scripts/ui-font/build.py 產生，不要手改。
   要放在 @fontsource 的 import 之後：unicode-range 重疊時，後宣告的優先。 */
"""
FACE = """
@font-face {{
  font-family: 'Noto Serif TC Variable';
  font-style: normal;
  font-display: swap;
  font-weight: 200 900;
  src: url(../assets/fonts/{file}) format('woff2-variations');
  unicode-range: {ranges};
}}
"""


def cjk(paths) -> set[int]:
    # 較小的碼位（英數、西文標點）由 @fontsource 的 latin 切片提供
    text = "".join(path.read_text(encoding="utf-8") for path in paths)
    text = re.sub(r"^\s*(?://|/?\*).*$", "", text, flags=re.MULTILINE)
    return {ord(char) for char in text if ord(char) > 0x2E7F}


def unicode_ranges(codes: set[int]) -> str:
    spans: list[list[int]] = []
    for code in sorted(codes):
        if spans and code == spans[-1][1] + 1:
            spans[-1][1] = code
        else:
            spans.append([code, code])
    return ",".join(f"U+{a:X}" if a == b else f"U+{a:X}-{b:X}" for a, b in spans)


def build(font: bytes, codes: set[int], file: str) -> str:
    options = subset.Options(flavor="woff2", layout_features=["kern", "locl"])
    face = subset.load_font(io.BytesIO(font), options)
    codes = codes & face.getBestCmap().keys()
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=codes)
    subsetter.subset(face)
    target = SRC / "assets/fonts" / file
    target.parent.mkdir(exist_ok=True)
    subset.save_font(face, target, options)
    print(f"{file}: {len(codes)} 字，{target.stat().st_size // 1024} KB")
    return FACE.format(file=file, ranges=unicode_ranges(codes))


def main() -> None:
    with urllib.request.urlopen(FONT_URL) as response:
        font = response.read()
    if hashlib.sha256(font).hexdigest() != FONT_SHA256:
        raise SystemExit("字型檔的 SHA-256 不符")
    ui = cjk([*SRC.rglob("*messages.ts"), SRC / "i18n/define.ts"])
    dialogue = cjk(
        [
            ROOT / "backend/src/catalog.rs",
            *(ROOT / "backend/eval/cases").glob("*.json"),
            *(ROOT / "backend/examples/data").rglob("*.json"),
        ]
    )
    faces = [
        build(font, ui, "noto-serif-tc-ui.woff2"),
        build(font, dialogue - ui, "noto-serif-tc-dialogue.woff2"),
    ]
    CSS.write_text(HEADER + "".join(faces), encoding="utf-8")


if __name__ == "__main__":
    main()
