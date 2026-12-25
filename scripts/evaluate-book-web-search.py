#!/usr/bin/env python3
"""Small, bounded public-book search pilot. Uses only Python's standard library."""

import argparse
import html
import json
import os
import re
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import UTC, datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
KEYS = {"brave": "BRAVE_SEARCH_API_KEY", "tavily": "TAVILY_API_KEY"}


def request_for(provider, query, key):
    if provider == "brave":
        params = urllib.parse.urlencode(
            {"q": query, "count": 5, "country": "ALL", "search_lang": "zh-hant"}
        )
        return urllib.request.Request(
            "https://api.search.brave.com/res/v1/web/search?" + params,
            headers={"X-Subscription-Token": key, "Accept": "application/json"},
        )
    body = {
        "query": query,
        "search_depth": "basic",
        "max_results": 5,
        "auto_parameters": False,
        "include_answer": False,
        "include_raw_content": False,
        "include_usage": True,
    }
    return urllib.request.Request(
        "https://api.tavily.com/search",
        data=json.dumps(body).encode(),
        headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"},
    )


def plain(value, limit):
    return html.unescape(re.sub(r"<[^>]*>", "", str(value)))[:limit]


def search(provider, query, key):
    started = time.monotonic()
    result = {"results": [], "error": None}
    try:
        with urllib.request.urlopen(request_for(provider, query, key), timeout=20) as response:
            raw = response.read(2_000_001)
        if len(raw) > 2_000_000:
            raise ValueError("response too large")
        payload = json.loads(raw)
        rows = (
            payload.get("web", {}).get("results", [])
            if provider == "brave"
            else payload.get("results")
        )
        if not isinstance(rows, list):
            raise ValueError("invalid results")
        for row in rows[:5]:
            if not isinstance(row, dict):
                raise ValueError("invalid result")
            url = row.get("url", "")
            if not isinstance(url, str) or urllib.parse.urlsplit(url).scheme not in (
                "https",
                "http",
            ):
                continue
            result["results"].append(
                {
                    "title": plain(row.get("title", ""), 300),
                    "url": url[:2000],
                    "snippet": plain(
                        row.get("description" if provider == "brave" else "content", ""), 1200
                    ),
                }
            )
        # Capture only documented numeric credit usage, never response bodies or credentials.
        usage = payload.get("usage", {})
        if isinstance(usage, dict) and isinstance(usage.get("credits"), (int, float)):
            result["reported_credits"] = usage["credits"]
    except urllib.error.HTTPError as error:
        result["error"] = f"http_{error.code}"
    except (urllib.error.URLError, TimeoutError, OSError):
        result["error"] = "connection_or_timeout"
    except (ValueError, TypeError, AttributeError):
        result["error"] = "invalid_response"
    result["elapsed_ms"] = round((time.monotonic() - started) * 1000)
    return result


def save_report(directory, records):
    (directory / "results.json").write_text(
        json.dumps({"schema_version": 1, "records": records}, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )
    lines = [
        "# 公開書目搜尋比較",
        "",
        "每筆只搜尋一次，最多取前五筆。人工核對欄位待填。",
        "",
        "網址與摘要留在 results.json，開啟來源確認書名、作者及版本後再評分。",
        "",
    ]
    for record in records:
        case = record["case"]
        lines.extend(
            [
                f"## {case['id']}／{record['provider']}",
                "",
                f"搜尋輸入 `{record['query']}`",
                "",
                f"參考答案　{case['expected']}",
                "",
                f"耗時 {record['elapsed_ms']} ms，錯誤 {record['error'] or '無'}",
                "",
            ]
        )
        for index, row in enumerate(record["results"], 1):
            lines.append(f"{index}. {row['title'].replace(chr(10), ' ')} — <{row['url']}>")
        lines.extend(["", "人工核對　待填", "", "正式書名／作者／ISBN／證據網址　待填", ""])
    (directory / "review.md").write_text("\n".join(lines), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--provider", choices=["both", *KEYS], default="both")
    parser.add_argument("--case", help="Run just one case ID")
    parser.add_argument("--dry-run", action="store_true", help="List queries without network calls")
    args = parser.parse_args()
    cases = json.loads(
        (ROOT / "backend/eval/f14_1_web_search_cases.json").read_text(encoding="utf-8")
    )
    if args.case:
        cases = [case for case in cases if case["id"] == args.case]
    if not cases or len(cases) > 12:
        parser.error("Expected between 1 and 12 public-book cases")
    providers = list(KEYS) if args.provider == "both" else [args.provider]
    if args.dry_run:
        for case in cases:
            print(case["id"], case["title"], case["author"])
        print(f"最多 {len(cases) * len(providers)} 次搜尋，每家每筆一次。")
        return 0
    missing = [KEYS[p] for p in providers if not os.environ.get(KEYS[p], "").strip()]
    if missing:
        parser.error("Missing environment variables: " + ", ".join(missing))
    stamp = datetime.now(UTC).strftime("%Y%m%dT%H%M%S%fZ")
    directory = ROOT / "tmp" / "book-web-search" / stamp
    directory.mkdir(parents=True, mode=0o700)
    records = []
    for provider in providers:
        for case in cases:
            query = f"{case['title']} {case['author']}"
            result = search(provider, query, os.environ[KEYS[provider]])
            records.append({"provider": provider, "query": query, "case": case, **result})
            save_report(directory, records)
            print(provider, case["id"], result["error"] or f"{len(result['results'])} results")
            if result["error"]:
                break  # Keep partial report, avoid repeating rejected or failing requests.
            time.sleep(1.1)
    print("Report:", directory / "review.md")
    return 1 if any(record["error"] for record in records) else 0


if __name__ == "__main__":
    raise SystemExit(main())
