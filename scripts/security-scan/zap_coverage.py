"""zap-api-scan.py 的 hook：掃描結束時統計各狀態碼與「至少成功一次」的端點，寫成 JSON。"""

import json
import os
import re
from collections import Counter
from urllib.parse import urlsplit

METHODS = {"get", "post", "put", "patch", "delete"}
PAGE = 5000
_spec_file = ""


def importing_openapi(_target_url, target_file):
    global _spec_file
    _spec_file = target_file


def _operations(spec: dict) -> list[tuple[str, str, re.Pattern]]:
    found = []
    for path, item in spec["paths"].items():
        pattern = re.compile(re.sub(r"\\\{[^/]+?\\\}", "[^/]+", re.escape(path)) + r"\Z")
        found += [(m.upper(), path, pattern) for m in METHODS & item.keys()]
    # 固定路徑優先於帶變數的路徑
    return sorted(found, key=lambda op: op[1].count("{"))


def _messages(zap):
    start = 0
    while page := zap.core.messages(start=start, count=PAGE):
        yield from page
        start += len(page)


def zap_pre_shutdown(zap):
    with open(_spec_file) as f:
        operations = _operations(json.load(f))
    codes, reached = Counter(), {f"{m} {p}": Counter() for m, p, _ in operations}
    for message in _messages(zap):
        request = message["requestHeader"].split(" ", 2)
        response = message["responseHeader"].split(" ", 2)
        if len(request) < 3 or len(response) < 2 or not response[1].isdigit():
            continue
        method, path, code = request[0], urlsplit(request[1]).path, response[1]
        codes[code] += 1
        for op_method, template, pattern in operations:
            if op_method == method and pattern.match(path):
                reached[f"{op_method} {template}"][code] += 1
                break

    total = sum(codes.values())
    success = sum(n for code, n in codes.items() if code.startswith("2"))
    never = {
        op: dict(seen)
        for op, seen in sorted(reached.items())
        if not any(c.startswith("2") for c in seen)
    }
    report = {
        "requests": total,
        "success_ratio": round(success / total, 4) if total else 0,
        "status_codes": dict(sorted(codes.items())),
        "operations": len(reached),
        "operations_reached": len(reached) - len(never),
        "never_succeeded": never,
    }
    output = os.path.splitext(_spec_file)[0].replace("openapi-", "coverage-") + ".json"
    with open(output, "w") as f:
        json.dump(report, f, ensure_ascii=False, indent=2)
    print(f"COVERAGE: {total} requests, {report['success_ratio']:.1%} 2xx, ", end="")
    print(f"{report['operations_reached']}/{len(reached)} operations succeeded at least once")
