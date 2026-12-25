#!/usr/bin/env python3
"""替 ZAP 主動掃描準備一種身分的輸入：登入、建立測試資料，並把真實 ID 與合法內容寫進 OpenAPI 規格。

沒有範例值時，ZAP 以參數名稱當路徑 ID、以固定字串填 JSON，請求在驗證階段就被 400／404／422 擋下。
只對本機的弱掃堆疊（docker-compose.scan.yml）使用；帳號與資料全部是合成的。

用法：python3 scripts/security-scan/prepare.py {student,teacher,admin} [--out zap-work]
"""

import argparse
import json
import re
import sys
import urllib.error
import urllib.request
import uuid
from datetime import UTC, datetime, timedelta
from pathlib import Path
from urllib.parse import urlencode, urlsplit

ROOT = Path(__file__).resolve().parents[2]
METHODS = {"get", "post", "put", "patch", "delete"}
ADMIN = "scan-admin@example.test"
ADMIN_PASSWORDS = ("ScanAdminPassNew123!", "ScanAdminPass123!")
# 示範資料中同時有「進行中」與「已完成」對話的學生
DEMO_STUDENT = "11500005E"
BUILTIN_TOPIC = "00000000-0000-4000-8000-000000000001"

# 不掃的端點。格式是「方法 路徑」，方法 * 代表全部。
EXCLUDED = {
    # 登入狀態：會觸發限流或讓掃描用的 sid 失效
    "* /api/auth/login",
    "* /api/auth/logout",
    "* /api/auth/change-password",
    "* /api/auth/google/login",
    "* /api/auth/google/callback",
    "* /api/auth/google/link",
    # SSE、WebSocket 與長時間執行的端點
    "* /api/conversations/{id}/messages",
    "* /api/conversations/{id}/messages/{message_id}/edit",
    "* /api/conversations/{id}/stream",
    "* /api/conversations/{id}/voice",
    "* /api/voice/transcribe",
    "* /api/voice/speech",
    # 會呼叫外部服務（圖書、翻譯、AI 供應商）
    "* /api/books/search",
    "* /api/books/{id}/editions",
    "* /api/summaries/{id}/translation",
    "* /api/admin/announcements",
    "* /api/admin/announcements/{id}",
    "* /api/admin/announcements/{id}/retranslate",
    "* /api/teacher/keys/{id}/test",
    "* /api/teacher/keys/models",
    "* /api/admin/system-ai/model",
    "* /api/admin/system-ai/off-topic-model",
    "* /api/admin/system-ai/models",
    "* /api/admin/system-ai/keys/{id}/test",
    "PUT /api/classrooms/{id}/ai-settings",
    # 會讓整個系統對其他請求回 503
    "PUT /api/admin/maintenance",
}
# 同一組路徑裡只有另一種身分能用的端點
STUDENT_ONLY = {"GET /api/classrooms/{id}/ai-provider"}
TEACHER_ONLY = {
    "POST /api/classrooms",
    "GET /api/classrooms/{id}/ai-settings",
    "POST /api/dashboard/class/regroup",
}
ADMIN_ONLY = {
    "DELETE /api/book-works/{id}",
    "PATCH /api/book-works/{id}/status",
    "DELETE /api/books/{id}",
    "GET /api/books/{id}/deletion-impact",
    "PATCH /api/books/{id}/status",
}
DENIED = {
    "student": set(),
    "teacher": ADMIN_ONLY | STUDENT_ONLY,
    "admin": TEACHER_ONLY | STUDENT_ONLY,
}

# 各身分能用的端點。身分不符固定回 403，由後端授權測試涵蓋，這裡不重複掃。
SHARED = ("/api/me", "/api/announcements", "/api/ai-jobs", "/api/demo", "/ready")
STUDENT = (
    "/api/achievements",
    "/api/catalog",
    "/api/classrooms/{id}/ai-provider",
    "/api/complaints",
    "/api/conversations",
    "/api/dashboard/me",
    "/api/notifications",
    "/api/parts",
    "/api/points",
    "/api/tasks",
)
STAFF = (
    "/api/activities",
    "/api/book-works",
    "/api/books",
    "/api/classrooms",
    "/api/dashboard/class",
    "/api/students",
    "/api/summaries",
    "/api/topics",
)
ALLOWED = {
    "student": SHARED + STUDENT,
    "teacher": (*SHARED, *STAFF, "/api/complaints", "/api/notifications", "/api/teacher"),
    "admin": (*SHARED, *STAFF, "/api/admin"),
}


class Client:
    def __init__(self, base: str):
        self.base = base
        self.sid = ""

    def request(self, method: str, path: str, body=None) -> tuple[int, str, str]:
        headers = {"Origin": self.base, "Content-Type": "application/json"}
        if self.sid:
            headers["Cookie"] = f"sid={self.sid}"
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(self.base + path, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=30) as res:
                return res.status, res.read().decode(), res.headers.get("Set-Cookie", "")
        except urllib.error.HTTPError as err:
            return err.code, err.read().decode(), ""

    def call(self, method: str, path: str, body=None):
        status, text, _ = self.request(method, path, body)
        if status >= 300:
            raise SystemExit(f"{method} {path} 回 {status}：{text}")
        return json.loads(text) if text else None

    def login(self, account: str, password: str) -> bool:
        self.sid = ""
        body = {"account": account, "password": password}
        status, _, cookie = self.request("POST", "/api/auth/login", body)
        found = re.search(r"sid=([^;]+)", cookie)
        self.sid = found.group(1) if found else ""
        return status == 200 and bool(self.sid)


def login_admin(base: str) -> Client:
    """初始密碼第一次登入後必須改掉才能用其他 API；改過之後重跑就直接用新密碼。"""
    client = Client(base)
    new, initial = ADMIN_PASSWORDS
    if client.login(ADMIN, new):
        return client
    if not client.login(ADMIN, initial):
        raise SystemExit("掃描用管理者登入失敗：請確認弱掃堆疊已啟動")
    change = {"current_password": initial, "new_password": new}
    client.call("POST", "/api/auth/change-password", change)
    client.login(ADMIN, new)
    return client


def login_demo(base: str, role: str) -> Client:
    client = Client(base)
    status, text, _ = client.request("GET", "/api/demo/accounts")
    if status != 200:
        raise SystemExit("找不到示範帳號：請以 SCAN_DEMO_MODE=true 啟動弱掃堆疊")
    account = next(
        a
        for a in json.loads(text)["accounts"]
        if a["role"] == role and (role != "student" or a["account"] == DEMO_STUDENT)
    )
    if not client.login(account["account"], account["password"]):
        raise SystemExit(f"示範帳號（{role}）登入失敗")
    return client


def staff_values(teacher: Client, client: Client, role: str, tag: str) -> tuple[dict, dict]:
    """教師與管理者共用的資源。會被刪除或封存的操作各用一份，不影響其他請求。"""

    def classroom(name: str) -> dict:
        body = {"name": f"{name} {tag}", "year_label": "115", "description": "scan"}
        return teacher.call("POST", "/api/classrooms", body)

    def topic(title: str) -> dict:
        body = {"title": f"{title} {tag}", "description": "scan", "guiding_questions": ["Why?"]}
        return teacher.call("POST", "/api/topics", {**body, "translations": {}})

    def activity(title: str, room: str) -> dict:
        body = {"title": f"{title} {tag}", "description": "scan", "topic_ids": [main_topic["id"]]}
        return teacher.call("POST", "/api/activities", {**body, "classroom_id": room})

    def book(title: str) -> dict:
        body = {"title": f"{title} {tag}", "authors": "Scan", "external_sources": []}
        return teacher.call("POST", "/api/books", body)

    demo = next(
        c
        for c in teacher.call("GET", "/api/classrooms")
        if not c["is_archived"] and c["description"].startswith("[demo]")
    )
    summary = teacher.call("GET", f"/api/summaries?limit=1&classroom_id={demo['id']}")["items"][0]
    room, main_topic = classroom("Scan room"), topic("Scan topic")
    doomed_room = classroom("Scan delete")
    main, doomed = activity("Scan activity", room["id"]), activity("Scan delete", room["id"])
    states = {s: activity(f"Scan {s}", room["id"])["id"] for s in ("publish", "close", "archive")}
    teacher.call("POST", f"/api/activities/{states['close']}/publish")
    books = {k: book(f"Scan {k}") for k in ("main", "delete", "drop", "merge", "target", "move")}
    # 合併與搬移的確認書名是來源作品的書名
    work = {k: b["work_id"] for k, b in books.items()}
    title = {k: b["title"] for k, b in books.items()}
    student_no = f"{uuid.uuid4().int % 10**8:08d}"
    roster = f"/api/classrooms/{room['id']}/roster"
    lines = f"Scan A,{student_no}A\nScan B,{student_no}B\nScan D,{student_no}D"
    teacher.call("POST", f"{roster}/import", {"text": lines})
    pupils = {s["student_number"]: s["id"] for s in teacher.call("GET", roster)["items"]}
    kept, removed, deleted = (f"{student_no}{letter}" for letter in "ABD")

    values = {
        "* /api/activities/{id}": {"id": main["id"], "topic_id": main_topic["id"]},
        "DELETE /api/activities/{id}": {"id": doomed["id"]},
        "* /api/activities/{id}/publish": {"id": states["publish"]},
        "* /api/activities/{id}/close": {"id": states["close"]},
        "* /api/activities/{id}/archive": {"id": states["archive"]},
        "* /api/activities/{id}/unarchive": {"id": states["archive"]},
        "* /api/topics/{id}": {"id": main_topic["id"]},
        "* /api/books/{id}": {"id": books["main"]["id"]},
        "DELETE /api/books/{id}": {"id": books["delete"]["id"]},
        "* /api/books/{id}/work": {"id": books["move"]["id"]},
        "* /api/book-works/{id}": {"id": work["main"]},
        "DELETE /api/book-works/{id}": {"id": work["drop"]},
        "* /api/book-works/{id}/merge": {"id": work["merge"]},
        "* /api/classrooms/{id}": {"id": room["id"]},
        "DELETE /api/classrooms/{id}": {"id": doomed_room["id"]},
        "* /api/classrooms/{id}/roster/{email}": {"id": room["id"], "email": pupils[removed]},
        "* /api/classrooms/{id}/students": {"id": demo["id"], "q": "Emma"},
        "* /api/students/{email}": {"email": pupils[deleted]},
        "* /api/students/{id}/student-number": {"id": pupils[kept]},
        "* /api/summaries/{id}": {"id": summary["conversation_id"]},
        "* /api/summaries": {
            "classroom_id": demo["id"],
            "student": summary["student_user_id"],
            "activity": summary["activity_id"],
            "language": "en",
        },
        "* /api/dashboard/class": {"classroom_id": demo["id"]},
        "* /api/activities": {"classroom_id": room["id"], "archived": "false"},
        "* /api/book-works": {"q": "Scan"},
        "* /api/books": {"q": "Scan"},
    }
    book_body = {"title": "Scan book", "authors": "Scan", "external_sources": []}
    bodies = {
        "POST /api/activities": {
            "title": "Scan new",
            "description": "scan",
            "classroom_id": room["id"],
            "topic_ids": [main_topic["id"]],
        },
        "PATCH /api/activities/{id}": {"title": main["title"], "description": "scan"},
        "DELETE /api/activities/{id}": {"confirm_title": doomed["title"], "reason": "scan"},
        "PUT /api/activities/{id}/topics/{topic_id}/books": {"work_ids": [work["main"]]},
        "PUT /api/topics/{id}/books": {"work_ids": [work["main"]]},
        "POST /api/topics": {
            "title": "Scan new",
            "description": "scan",
            "guiding_questions": ["Why?"],
            "translations": {},
        },
        "PATCH /api/topics/{id}": {
            "title": "Scan",
            "description": "scan",
            "is_active": True,
            "translations": {},
        },
        "POST /api/books": book_body,
        "PUT /api/books/{id}": book_body | {"title": title["main"]},
        "DELETE /api/books/{id}": {"confirm_title": title["delete"]},
        "PATCH /api/books/{id}/status": {"is_active": True},
        "PUT /api/books/{id}/work": {"work_id": work["target"], "confirm_title": title["move"]},
        "PATCH /api/book-works/{id}": {"title": title["main"]},
        "DELETE /api/book-works/{id}": {"confirm_title": title["drop"]},
        "PATCH /api/book-works/{id}/status": {"is_active": True},
        "POST /api/book-works/{id}/editions": {
            "confirm_title": title["main"],
            "books": [book_body],
        },
        "POST /api/book-works/{id}/merge": {
            "target_work_id": work["target"],
            "confirm_title": title["merge"],
        },
        "POST /api/classrooms": {"name": "Scan new", "year_label": "115", "description": "scan"},
        "PATCH /api/classrooms/{id}": {"name": room["name"], "description": "scan"},
        "DELETE /api/classrooms/{id}": {"confirm_name": doomed_room["name"], "reason": "scan"},
        "POST /api/classrooms/{id}/roster/import": {"text": f"Scan C,{student_no}C"},
        "POST /api/dashboard/class/regroup": {
            "activity_id": summary["activity_id"],
            "topic_id": summary["topic_id"],
        },
        "DELETE /api/students/{email}": {"confirm_student_number": deleted},
        "PUT /api/students/{id}/student-number": {"student_number": kept},
        "POST /api/complaints": {"category": "other", "description": "scan"},
    }
    if role == "teacher":
        keys = [new_key(teacher, "/api/teacher/keys", p) for p in ("openai", "groq")]
        values["* /api/teacher/keys/{id}"] = {"id": keys[0]}
        values["DELETE /api/teacher/keys/{id}"] = {"id": keys[1]}
        bodies["POST /api/teacher/keys"] = {"provider": "gemini", "key": fake_key()}
        bodies["PUT /api/teacher/keys/{id}"] = {"key": fake_key()}
        return values, bodies

    admin_values, admin_bodies = admin_only(client, teacher, tag, pupils[kept], kept)
    return values | admin_values, bodies | admin_bodies


def fake_key() -> str:
    return f"sk-scan-{uuid.uuid4().hex}"


def new_key(client: Client, path: str, provider: str) -> str:
    """每家供應商只能有一把金鑰；重跑時沿用已存在的。"""
    listed = client.call("GET", path)
    for item in listed if isinstance(listed, list) else listed["keys"]:
        if item["provider"] == provider:
            return item["id"]
    return client.call("POST", path, {"provider": provider, "key": fake_key()})["id"]


def admin_only(
    client: Client, teacher: Client, tag: str, pupil: str, number: str
) -> tuple[dict, dict]:
    def node(name: str) -> str:
        body = {"name": f"{name} {tag}", "realtime_url": "ws://127.0.0.1:9/v1/realtime"}
        body["max_sessions"] = 1
        return client.call("POST", "/api/admin/voice-nodes", body)["node"]["id"]

    def service(name: str) -> str:
        body = {"name": f"{name} {tag}", "kind": "asr", "url": "http://127.0.0.1:9/v1"}
        return client.call("POST", "/api/admin/voice-service-nodes", body)["id"]

    def text(value: str) -> dict:
        return {"zh_tw": value, "en": value, "es": value}

    # 客訴每小時限 3 則，已經有就沿用
    if not client.call("GET", "/api/admin/complaints"):
        teacher.call("POST", "/api/complaints", {"category": "other", "description": "scan"})
    complaint = client.call("GET", "/api/admin/complaints")[0]["id"]
    teacher_key = new_key(teacher, "/api/teacher/keys", "deepseek")
    email = f"scan-teacher-{tag}@example.test"
    client.call("POST", "/api/admin/teachers", {"email": email})
    trace = client.call("GET", "/api/admin/traces?limit=1")["items"][0]["trace_id"]
    keep, drop = node("keep"), node("drop")
    service_keep, service_drop = service("keep"), service("drop")
    values = {
        "* /api/admin/achievements/{id}": {"id": "first_dialogue"},
        "* /api/admin/ai-jobs": {"status": "ready", "kind": "summary"},
        "* /api/admin/audit-logs": {
            "action": "voice_node_create",
            "actor_id": client.call("GET", "/api/me")["id"],
            "target": "scan",
        },
        "* /api/admin/complaints": {"status": "open"},
        "* /api/admin/complaints/{id}": {"id": complaint},
        "* /api/admin/diagnostics": {
            "request_id": str(uuid.uuid4()),
            "user_id": pupil,
            "classroom_id": str(uuid.uuid4()),
            "trace_id": trace,
        },
        "* /api/admin/system-ai/keys/{id}": {"id": new_system_key(client, "openai")},
        "DELETE /api/admin/system-ai/keys/{id}": {"id": new_system_key(client, "groq")},
        "* /api/admin/system-ai/usage": {"range": "7d"},
        "* /api/admin/tasks/{id}": {"id": "daily_dialogue"},
        "* /api/admin/teacher-keys/{id}": {"id": teacher_key},
        "* /api/admin/teachers/{email}": {"email": email},
        "* /api/admin/traces": {
            "route": "/api/me",
            "min_duration_ms": "1",
            "status": "ok",
            "sort": "newest",
        },
        "* /api/admin/traces/{trace_id}": {"trace_id": trace},
        "* /api/admin/users/{id}/status": {"id": pupil},
        "* /api/admin/voice-nodes/{id}": {"id": keep},
        "DELETE /api/admin/voice-nodes/{id}": {"id": drop},
        "* /api/admin/voice-service-nodes/{id}": {"id": service_keep},
        "DELETE /api/admin/voice-service-nodes/{id}": {"id": service_drop},
    }
    bodies = {
        "POST /api/admin/achievements": {
            "id": f"scan_{tag}",
            "condition_type": "completed_conversations",
            "name": text("scan"),
            "description": text("scan"),
            "threshold": 3,
            "points": 1,
        },
        "PATCH /api/admin/achievements/{id}": {"enabled": True, "sort_order": 1},
        "POST /api/admin/admins": {"email": f"scan-admin-{tag}@example.test"},
        "PATCH /api/admin/complaints/{id}": {"status": "resolved"},
        "POST /api/admin/services/check": {"name": "database"},
        "POST /api/admin/system-ai/keys": {"provider": "gemini", "key": fake_key()},
        "PUT /api/admin/system-ai/keys/{id}": {"key": fake_key()},
        "PATCH /api/admin/tasks/{id}": {"goal": 1, "reward": 5},
        "POST /api/admin/teachers": {"email": f"scan-new-{tag}@example.test"},
        "POST /api/admin/users/reset-password": {"student_number": number},
        "PUT /api/admin/users/{id}/status": {"disabled": False, "reason": "scan"},
        "POST /api/admin/voice-nodes": {
            "name": f"new {tag}",
            "realtime_url": "ws://127.0.0.1:9/v1/realtime",
            "max_sessions": 1,
        },
        "PATCH /api/admin/voice-nodes/{id}": {"name": f"keep {tag}", "max_sessions": 1},
        "POST /api/admin/voice-service-nodes": {
            "name": f"new {tag}",
            "kind": "asr",
            "url": "http://127.0.0.1:9/v1",
        },
        "PATCH /api/admin/voice-service-nodes/{id}": {"name": f"keep {tag}"},
    }
    return values, bodies


def new_system_key(client: Client, provider: str) -> str:
    for item in client.call("GET", "/api/admin/system-ai")["keys"]:
        if item["provider"] == provider:
            return item["id"]
    body = {"provider": provider, "key": fake_key()}
    return client.call("POST", "/api/admin/system-ai/keys", body)["id"]


def student_values(client: Client) -> tuple[dict, dict]:
    items = client.call("GET", "/api/conversations")["items"]
    active = next(c for c in items if c["status"] == "active" and c["turn_count"])
    ended = next(c for c in items if c["status"] == "ended")
    practice = {"topic_id": BUILTIN_TOPIC}
    doomed, stored = (client.call("POST", "/api/conversations", practice)["id"] for _ in range(2))
    catalog = client.call("GET", "/api/catalog")["activities"]
    started = {c["activity_id"] for c in items}
    fresh = next(a for a in catalog if a["id"] not in started)
    values = {
        "* /api/conversations/{id}": {"id": ended["id"], "language": "en"},
        "DELETE /api/conversations/{id}": {"id": doomed},
        "* /api/conversations/{id}/archive": {"id": stored},
        "* /api/conversations/{id}/unarchive": {"id": stored},
        "* /api/conversations/{id}/end": {"id": active["id"]},
        "* /api/conversations": {
            "language": "en",
            "archived": "false",
            "activity_id": ended["activity_id"],
        },
        "* /api/catalog": {"language": "en"},
        "* /api/catalog/activities/{id}": {"id": fresh["id"], "topic_id": fresh["topic_id"]},
        "* /api/classrooms/{id}/ai-provider": {"id": ended["classroom_id"]},
        "* /api/dashboard/me": {"language": "en"},
        "* /api/tasks/{id}/claim": {"id": "daily_dialogue"},
    }
    period = client.call("GET", "/api/tasks")[0]["period_start"]
    bodies = {
        "POST /api/conversations": {"activity_id": fresh["id"], "topic_id": fresh["topic_id"]},
        "POST /api/complaints": {"category": "other", "description": "scan"},
        "POST /api/tasks/{id}/claim": {"period_start": period},
    }
    return values, bodies


def common_values() -> dict:
    now = datetime.now(UTC)
    stamp = "%Y-%m-%dT%H:%M:%SZ"
    return {
        "limit": 10,
        "period_days": 1,
        "range": "7d",
        "reason": "scan",
        "lang": "en",
        "from": (now - timedelta(days=1)).strftime(stamp),
        "to": (now + timedelta(days=1)).strftime(stamp),
    }


def lookup(table: dict, method: str, path: str) -> dict:
    """先找完全相同的端點，再往上找最長的路徑前綴；方法專用的優先。"""
    parts = path.split("/")
    for size in range(len(parts), 0, -1):
        prefix = "/".join(parts[:size])
        if size < len(parts) and "{" not in prefix:
            break
        for key in (f"{method} {prefix}", f"* {prefix}"):
            if key in table and (key.startswith("*") or size == len(parts)):
                return table[key]
    return {}


def next_cursor(client: Client, path: str, query: dict) -> str | None:
    params = urlencode({**query, "limit": 1})
    status, text, _ = client.request("GET", f"{path}?{params}")
    return json.loads(text).get("next_cursor") if status == 200 else None


def fill(spec: dict, role: str, client: Client, values: dict, bodies: dict) -> list[str]:
    """就地縮減並填入範例值，回傳因為沒有可用 ID 或本文而略過的端點。"""
    common, skipped = common_values(), []
    schemas = spec["components"]["schemas"]
    for path, item in list(spec["paths"].items()):
        for method in METHODS & item.keys():
            op, name = item[method], f"{method.upper()} {path}"
            allowed = any(path == p or path.startswith(p + "/") for p in ALLOWED[role])
            if not allowed or {name, f"* {path}"} & (EXCLUDED | DENIED[role]):
                del item[method]
                continue
            known, params, query = lookup(values, method.upper(), path), [], {}
            if not set(re.findall(r"{(\w+)}", path)) <= known.keys() or (
                "requestBody" in op and name not in bodies
            ):
                skipped.append(name)
                del item[method]
                continue
            # cursor 綁定其他篩選條件，所以最後才取
            for param in sorted(op.get("parameters", []), key=lambda p: p["name"] == "cursor"):
                key = param["name"]
                in_path = "{" + key + "}" in path
                # 契約把 lang、status 標成 path，但路徑沒有這個變數，實際是 query
                param["in"] = "path" if in_path else "query"
                value = known.get(key, None if in_path else common.get(key))
                if key == "cursor":
                    value = next_cursor(client, path, query)
                ref = param["schema"].get("$ref", "").rsplit("/", 1)[-1]
                if value is None:
                    value = (schemas.get(ref, {}).get("enum") or [None])[0]
                if value is None:
                    continue  # 沒有合法值的選填參數不送，否則整個請求都是 400
                if ref and ref not in schemas:
                    param["schema"] = {"type": "string"}  # 契約裡這個參考沒有對應的 schema
                param["example"] = value
                params.append(param)
                query[key] = value
            op["parameters"] = params
            if "requestBody" in op:
                # 用字串：物件範例經 ZAP 轉換後，部分端點會變成 {key=value}，不是 JSON
                example = json.dumps(bodies[name], ensure_ascii=False)
                op["requestBody"]["content"]["application/json"]["example"] = example
        if not METHODS & item.keys():
            del spec["paths"][path]
    return skipped


def zap_config(base: str, sid: str) -> str:
    """ZAP 的 -configfile：每個請求帶上 Origin 與登入 cookie。"""
    lines = []
    for index, (header, value) in enumerate((("Origin", base), ("Cookie", f"sid={sid}"))):
        rule = {
            "description": header.lower(),
            "enabled": "true",
            "matchtype": "REQ_HEADER",
            "matchstr": header,
            "regex": "false",
            "replacement": value,
        }
        lines += [f"replacer.full_list({index}).{key}={item}" for key, item in rule.items()]
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("role", choices=ALLOWED)
    parser.add_argument("--base", default="http://127.0.0.1:3080")
    parser.add_argument("--out", type=Path, default=Path("zap-work"))
    args = parser.parse_args()
    if urlsplit(args.base).hostname not in ("127.0.0.1", "localhost"):
        raise SystemExit("只能對本機的弱掃堆疊使用")

    tag = uuid.uuid4().hex[:8]
    if args.role == "student":
        client = login_demo(args.base, "student")
        values, bodies = student_values(client)
    else:
        teacher = login_demo(args.base, "teacher")
        client = teacher if args.role == "teacher" else login_admin(args.base)
        values, bodies = staff_values(teacher, client, args.role, tag)

    spec = json.loads((ROOT / "docs/api/openapi.json").read_text())
    bodies["PATCH /api/me"] = {"display_name": "Scan", "language": "zh-TW"}
    skipped = fill(spec, args.role, client, values, bodies)
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / f"openapi-{args.role}.json").write_text(json.dumps(spec, ensure_ascii=False))
    (args.out / f"zap-{args.role}.conf").write_text(zap_config(args.base, client.sid))
    count = sum(len(METHODS & item.keys()) for item in spec["paths"].values())
    print(f"{args.role}：{count} 個端點")
    for item in skipped:
        print(f"  沒有可用的測試資料，略過：{item}", file=sys.stderr)


if __name__ == "__main__":
    main()
