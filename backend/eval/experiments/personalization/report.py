"""Render a local, self-contained comparison without conversation IDs or API credentials."""

import csv
import json
from html import escape

from assess import REPORT
from run import OUT, cases


def table(name):
    with (REPORT / name).open(encoding="utf-8-sig") as f:
        return list(csv.DictReader(f))


def make():
    rows = table("summary.csv")
    metrics = {r["id"]: r for r in table("runs.csv")}
    rating = (
        {
            (int(r["topic"]), r["title"], r["authors"]): json.loads(r["scores"])
            for r in table("ratings.csv")
        }
        if (REPORT / "ratings.csv").exists()
        else {}
    )
    doc = [
        """<!doctype html><html lang="zh-Hant"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>同一題，不同的書？</title>
<style>body{max-width:1200px;margin:auto;padding:3%;color:#153840;background:#f7f5ef;font:16px/1.6 system-ui}h1,h2,h3{font-family:serif}section{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(310px,100%),1fr));gap:14px}article,details{background:white;padding:14px;border-radius:10px;margin:10px 0}summary{cursor:pointer;font-weight:bold}table{border-collapse:collapse;width:100%;white-space:nowrap}td,th{padding:8px;border-bottom:1px solid #c8d3d5;text-align:right}small,em{color:#536866}aside{overflow:auto}a{color:#136d66}h3{margin:0}nav{position:sticky;top:0;background:#f7f5ef;padding:8px 0}nav a{margin-right:1em}h2{scroll-margin-top:80px}</style>
<h1>同一題，不同的書？</h1><p>A 沿用原流程　 B 強調個人推理　 C 採用 B，另對理由、對話與疑問加權</p>
<p>每本書只以書名及作者交給模型，對同題四人各評 0–3 分。原配與交換分數差愈大，代表這份書單愈貼合原讀者。重跑與換人兩欄是書單交集除以聯集，重跑高、換人低較理想。空書單不計適合度與重疊率。去重本數按正規化書名計算，含失敗及空書單。來源異常包含任一供應商請求失敗或取消，即使後續已成功備援。</p>"""
    ]

    def summary(topic):
        doc.append(
            "<aside><table><tr>"
            + "".join(
                "<th>" + s + "</th>"
                for s in "組別 非空/總數 原配 交換 差距 首本 重跑 換人 本數 去重本數 秒數 LLM_tokens Google Brave 來源異常 失敗".split()
            )
            + "</tr>"
        )
        for row in rows:
            if row["topic"] != str(topic):
                continue
            values = [row["arm"], row["nonempty"] + "/" + row["n"]]
            for key in "own swapped advantage first repeat different books unique seconds tokens google brave affected failed".split():
                v = row[key]
                values.append("—" if not v else f"{float(v):.2f}" if "." in v else v)
            doc.append("<tr>" + "".join("<td>" + escape(v) + "</td>" for v in values) + "</tr>")
        doc.append("</table></aside>")

    paired = [r for r in table("sensitivity.csv") if r["check"] == "nonempty_matched"]
    doc.append(
        "<h2>同場比較</h2><p>僅納入三組都有書單的 "
        + paired[0]["n"]
        + " 組配對。每組均為相同題目、對話與輪次。模型與生成端相同，未經真人評分。</p>"
    )
    doc.append(
        "<aside><table><tr><th>組別</th><th>原配</th><th>交換</th><th>差距</th><th>首本</th></tr>"
    )
    for r in paired:
        doc.append(
            "<tr><td>"
            + r["arm"]
            + "</td>"
            + "".join("<td>" + r[k] + "</td>" for k in ["own", "swapped", "advantage", "first"])
            + "</tr>"
        )
    doc.append(
        "</table></aside><h2>全部執行紀錄</h2><p>各組按自己有書單的場次計算評分。速度與用量涵蓋所有嘗試，含失敗。請留意 Google Books 限流可能導致外部候選減少。</p>"
    )
    summary("all")
    doc.append(
        "<nav>跳至題目　" + "".join(f'<a href="#t{n}">{n}</a>' for n in range(1, 6)) + "</nav>"
    )
    for i, c in enumerate(cases()):
        topic = i // 4 + 1
        if i % 4 == 0:
            teacher_counts = {
                r["teacher"] for r in metrics.values() if int(r["topic"]) == topic - 1
            }
            note = "（未進入候選，沒有教師加分）" if teacher_counts == {"0"} else ""
            doc.append(
                f'<h2 id="t{topic}">{topic}　{escape(c["topic"])}</h2>指定教師書目　{escape(c["teacher"])}{note}'
            )
            summary(topic)
        doc.append(f"<details><summary>{i + 1}　{escape(c['claim'])}</summary>")
        for n, line in enumerate(c["turns"]):
            doc.append(
                "<div>" + ("學生　" if n % 2 else "<small>引導　</small>") + escape(line) + "</div>"
            )
        for rep in (1, 2, 3):
            doc.append(f"<h3>第 {rep} 輪</h3><section>")
            for arm in "ABC":
                rid = f"{i + 1:02}-{rep}-{arm}"
                folder = OUT / rid
                r = metrics.get(rid)
                if not r:
                    continue
                doc.append(
                    f"<article><h3>{arm}　{r['seconds']} 秒</h3><small>LLM {int(r['input']) + int(r['output'])} tokens　Google {r['google']}　Brave {r['brave']}</small>"
                )
                if r["errors"] != "{}":
                    doc.append("<p>來源異常　" + escape(r["errors"]) + "</p>")
                if r["ok"] != "True":
                    doc.append("未完成")
                elif r["books"] == "0":
                    doc.append("沒有入選書目")
                else:
                    for book in json.loads((folder / "books.json").read_text()):
                        ed = book["editions"][0]
                        scores = rating.get((topic, ed["title"], ed["authors"] or ""))
                        doc.append("<p><b>" + escape(ed["title"]) + "</b></p>")
                        if scores:
                            doc.append(
                                f"<small>原配 {scores[i % 4]}　交換平均 {(sum(scores) - scores[i % 4]) / 3:.2f}</small>"
                            )
                        doc.append(
                            "<p>"
                            + escape(book["reason"])
                            + "</p><em>"
                            + escape(book["question"])
                            + "</em><hr>"
                        )
                doc.append("</article>")
            doc.append("</section>")
        doc.append("</details>")
    (REPORT / "index.html").write_text("".join(doc) + "</html>")


if __name__ == "__main__":
    make()
