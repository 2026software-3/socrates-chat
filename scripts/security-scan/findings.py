#!/usr/bin/env python3
"""比對 ZAP 報告與 baseline.tsv，把新發現寫成 Markdown 並印出 FAIL-NEW；有新發現或涵蓋不足時結束碼為 1。

不用 ZAP 自己的 FAIL-NEW：沒有逐條設定規則等級時它一律是 0，而且等級以規則編號設定，
4xx 與 5xx 回應共用一個編號，忽略 4xx 會連 5xx 一起忽略。

用法：python3 scripts/security-scan/findings.py student teacher admin [--reports zap-work] [--out zap-work/findings.md]
"""

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path
from urllib.parse import urlsplit

BASELINE = Path(__file__).with_name("baseline.tsv")
# 至少這個比例的端點要成功過一次；低於代表登入或範例值失效，「沒有發現」不可信（平常在 88% 以上）
MIN_REACHED = 0.8
SHOWN = 10


def load_baseline(path: Path) -> set[tuple[str, str]]:
    rules = set()
    for line in path.read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            plugin, name, _reason = line.split("\t")
            rules.add((plugin, name))
    return rules


def _place(instance: dict) -> str:
    path = urlsplit(instance["uri"]).path or "/"
    # 5xx 的 evidence 是狀態碼：500 來自後端，502／503 來自 proxy，查的方向不同
    evidence = instance.get("evidence", "")
    return f"{path} → {evidence}" if re.fullmatch(r"5\d\d", evidence) else path


def new_findings(reports: dict[str, dict], baseline: set[tuple[str, str]]) -> dict:
    """回傳 {(編號, 名稱, 風險): {(身分, 方法, 位置), ...}}，不含 baseline 裡的發現。"""
    found = defaultdict(set)
    for role, report in reports.items():
        for site in report["site"]:
            for alert in site["alerts"]:
                if (alert["pluginid"], alert["name"]) in baseline:
                    continue
                key = (alert["pluginid"], alert["name"], alert["riskdesc"])
                found[key] |= {(role, i["method"], _place(i)) for i in alert["instances"]}
    return dict(found)


def shallow_scans(coverage: dict[str, dict]) -> list[str]:
    """回傳涵蓋不足的身分與說明；掃描只碰到輸入驗證時，沒有發現不代表沒有問題。"""
    return [
        f"{role}：{c['operations_reached']}/{c['operations']} 個端點成功過，"
        f"低於 {MIN_REACHED:.0%}，請檢查登入與 `prepare.py` 的範例值"
        for role, c in coverage.items()
        if c["operations_reached"] < MIN_REACHED * max(c["operations"], 1)
    ]


def to_markdown(found: dict, roles: list[str], shallow: list[str]) -> str:
    lines = [f"**FAIL-NEW: {len(found)}**（掃描身分：{'、'.join(roles)}）"]
    if shallow:
        lines += ["", "### 掃描涵蓋不足，結果不可信", "", *(f"- {s}" for s in shallow)]
    for (plugin, name, risk), places in sorted(found.items()):
        lines += ["", f"### {name}（規則 {plugin}，風險 {risk}）", ""]
        lines += [f"- {role}：`{method} {path}`" for role, method, path in sorted(places)[:SHOWN]]
        if len(places) > SHOWN:
            lines.append(f"- 另有 {len(places) - SHOWN} 處，見報告")
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roles", nargs="+")
    parser.add_argument("--reports", type=Path, default=Path("zap-work"))
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()

    def load(kind: str) -> dict[str, dict]:
        return {
            role: json.loads((args.reports / f"{kind}-{role}.json").read_text(encoding="utf-8"))
            for role in args.roles
        }

    found = new_findings(load("zap"), load_baseline(BASELINE))
    shallow = shallow_scans(load("coverage"))
    text = to_markdown(found, args.roles, shallow)
    print(text, end="")
    if args.out:
        args.out.write_text(text, encoding="utf-8")
    return 1 if found or shallow else 0


if __name__ == "__main__":
    sys.exit(main())
