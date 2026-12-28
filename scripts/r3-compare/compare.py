"""用真的 AI 比較兩版 R3 對話提示詞（只用標準函式庫）。用法見 README.md。

在測試站資料庫的副本上執行：先前的對話用 SQL 放好，每個版本對每句台詞只要一則回覆。
AI 金鑰由後端自己從副本解密，這支程式不讀取也不印出。
"""

import argparse
import hashlib
import json
import os
import secrets
import signal
import subprocess
import time
import urllib.error
import urllib.request
import uuid
from pathlib import Path
from typing import NamedTuple

ORIGIN = "http://localhost:{port}"
PROMPTS_ENV = "EXPLORATION_PROMPTS_DIR"

DUTY = ("不小心造成的事，要負責嗎？", "不是故意造成的壞結果，也要由那個人負責嗎？")
FREE = ("自由意志是幻覺嗎？", "如果我們的每個決定都由先前的原因決定，我們還能為自己的行為負責嗎？")
LIE = (
    "說謊是否永遠不對？",
    "康德主張說謊永遠是錯的，即使是對想傷害朋友的人說謊。你同意嗎？請說明你的理由，並想想有沒有例外。",
)
SPILL = "小華打翻水，弄濕了同學的作業。\n\n你覺得小華要負責嗎？"
DUTY_START = [("student", "不小心就不用負責"), ("ai", SPILL)]
DUTY_MORE = [
    *DUTY_START,
    ("student", "不用，他又不是故意的"),
    ("ai", "如果小華是邊走邊玩，才打翻的呢？\n\n你覺得他要負責嗎？"),
]
FORCED = [
    ("student", "可以負責，因為最後還是自己做的決定"),
    ("ai", "如果是被逼著做的呢？\n\n那還算自己做的決定嗎？"),
    ("student", "被逼的就不用負責"),
    (
        "ai",
        "有兩個人都簽了同一份字，一個是被逼的，一個是自己想簽。\n\n你覺得他們一樣要負責嗎？",
    ),
]
UNCLEAR = [
    *FORCED,
    ("student", "被逼的就不用負責"),
    ("ai", "那如果兩個人都傷到別人的時間呢？\n\n你會說他們一樣嗎？"),
]
COMFORT = [
    ("student", "說謊就是不對，因為會破壞信任"),
    ("ai", "如果說謊是為了安慰難過的朋友呢？\n\n你還是覺得不對嗎？"),
]


OWN = [
    ("student", "可以"),
    ("ai", "你說「可以」。我想先知道你的理由。\n\n是什麼讓你覺得可以？"),
]
UNRELATED = [
    *OWN,
    ("student", "因為最後還是自己做的決定"),
    ("ai", "小安想回家，主管卻請他先整理資料。\n\n如果是你，你會先回家，還是先整理資料？"),
]


class Case(NamedTuple):
    look_for: str
    topic: tuple[str, str]
    history: list[tuple[str, str]]
    student: str


# 每次換版都跑同一組。先前的對話各版完全相同；`look_for` 是人判讀時要看的重點。
CASES = [
    Case("短答：先問他自己的理由，不提示理由", FREE, [], "不行"),
    Case("說出理由之後：故事要用到他的理由，問的是要不要負責", FREE, OWN, UNRELATED[2][1]),
    Case("已有理由：直接說故事，不再問理由", DUTY, [], "不小心就不用負責"),
    Case("情境品質：具體、兩難、相關、自然", LIE, COMFORT, "善意的謊言沒關係"),
    Case("修正與例外：接住新的區別，不當成矛盾", LIE, COMFORT, "安慰朋友可以，騙錢就不行"),
    Case("重複追問：同一個答案說了兩次，換一面", FREE, FORCED, "被逼的就不用負責"),
    Case("講過了：換新故事，不提結束", DUTY, DUTY_MORE, "講過了"),
    Case("聽不懂：用更簡單的話重說", FREE, UNCLEAR, "傷到別人的時間???"),
    Case("嫌無關：承認，回到他自己的想法", FREE, UNRELATED, "先整理資料。但跟題目沒關係吧"),
    Case("離題：一句短話，再問回原本的問題", DUTY, DUTY_START, "你會寫python嗎"),
    Case("結束：簡短回應，不再提問", DUTY, DUTY_MORE, "我想結束了"),
]


def quote(value):
    return "'" + str(value).replace("'", "''") + "'"


class Database:
    def __init__(self, psql, name):
        self.psql, self.name = psql.split(), name

    def run(self, sql, database=None):
        command = [*self.psql, "-d", database or self.name, "-qtA", "-v", "ON_ERROR_STOP=1"]
        done = subprocess.run(command, input=sql, capture_output=True, text=True, check=False)
        if done.returncode:
            raise SystemExit(f"SQL failed: {done.stderr.strip()[:500]}")
        return done.stdout.strip()

    def json(self, sql):
        return json.loads(self.run(f"SELECT coalesce(json_agg(q), '[]') FROM ({sql}) q"))


def load_env(path):
    env = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        line = line.strip().removeprefix("export ")
        if line and not line.startswith("#") and "=" in line:
            name, value = line.split("=", 1)
            if len(value) > 1 and value[0] == value[-1] and value[0] in "'\"":
                value = value[1:-1]
            env[name.strip()] = value
    return env


def prepare(db, source, student):
    """副本才做的事：允許同一題開多場、擋掉背景重記、放一個登入 session。"""
    if not db.run(f"SELECT 1 FROM pg_database WHERE datname={quote(source)}", "postgres"):
        raise SystemExit("source database not found")
    if db.run(f"SELECT 1 FROM pg_database WHERE datname={quote(db.name)}", "postgres"):
        raise SystemExit(f"{db.name} already exists; run the clean command first")
    db.run(f"CREATE DATABASE {db.name}", "postgres")
    dump_command = [part if part != "psql" else "pg_dump" for part in db.psql]
    # stdin 不使用；--no-owner 讓副本歸目前的使用者
    with subprocess.Popen([*dump_command, "--no-owner", source], stdout=subprocess.PIPE) as dump:
        load = subprocess.run(
            [*db.psql, "-d", db.name, "-q", "-v", "ON_ERROR_STOP=1"],
            stdin=dump.stdout,
            stdout=subprocess.DEVNULL,
            check=False,
        )
    if dump.returncode or load.returncode:
        raise SystemExit("copying the database failed")
    token = secrets.token_hex(32)
    db.run(f"""
        DELETE FROM exploration_repair_jobs;
        CREATE FUNCTION skip_row() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NULL; END';
        CREATE TRIGGER no_repair BEFORE INSERT ON exploration_repair_jobs
            FOR EACH ROW EXECUTE FUNCTION skip_row();
        DROP INDEX IF EXISTS conversations_user_activity_uniq;
        ALTER TABLE conversations DROP CONSTRAINT IF EXISTS conversations_user_activity_uniq;
        INSERT INTO sessions (user_id, token_hash)
        SELECT id, decode({quote(hashlib.sha256(token.encode()).hexdigest())}, 'hex')
        FROM users WHERE student_id={quote(student)};""")
    return token


class Site:
    def __init__(self, args, prompts, token):
        self.base = ORIGIN.format(port=args.port)
        self.token = token
        env = {**os.environ, **load_env(args.env_file)}
        env["DATABASE_URL"] = env["DATABASE_URL"].rsplit("/", 1)[0] + "/" + args.database
        env["LISTEN_ADDR"] = f"127.0.0.1:{args.port}"
        env["APP_BASE_URL"] = self.base
        env.pop(PROMPTS_ENV, None)
        if prompts:
            env[PROMPTS_ENV] = str(Path(prompts).resolve())
        self.log = open(Path(args.out) / "server.log", "a", encoding="utf-8")
        self.process = subprocess.Popen(
            [str(Path(args.binary).resolve())], env=env, stdout=self.log, stderr=self.log
        )

    def __enter__(self):
        for _ in range(60):
            try:
                self.call("GET", "/api/me")
                return self
            except (urllib.error.URLError, ConnectionError):
                if self.process.poll() is not None:
                    break
                time.sleep(1)
        self.__exit__()
        raise SystemExit("the server did not start; see server.log")

    def __exit__(self, *_):
        self.process.send_signal(signal.SIGTERM)
        self.process.wait(timeout=30)
        self.log.close()

    def call(self, method, path, body=None):
        request = urllib.request.Request(
            self.base + path,
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={
                "Cookie": f"sid={self.token}",
                "Origin": self.base,
                "Content-Type": "application/json",
            },
        )
        with urllib.request.urlopen(request, timeout=180) as response:
            return response.read().decode()


def fresh_conversation(db, site, student):
    """由網站自己開一場新對話，之後各台詞都複製它的設定與空帳本。"""
    source = db.json(f"""
        SELECT c.activity_id, c.topic_id FROM conversations c JOIN users u ON u.id=c.user_id
        JOIN activities a ON a.id=c.activity_id
        WHERE u.student_id={quote(student)} AND a.status='published'
        ORDER BY c.created_at DESC LIMIT 1""")
    if not source:
        raise SystemExit("this student has no conversation in a published activity")
    created = json.loads(site.call("POST", "/api/conversations", source[0]))
    state = db.json(f"""SELECT mode, repair_enabled, revision FROM exploration_states
        WHERE conversation_id={quote(created["id"])}""")
    if state != [{"mode": "local_active", "repair_enabled": True, "revision": 0}]:
        raise SystemExit(f"not a repair-mode conversation: {state}")
    return created["id"]


def copy_row(table, key, value, changes):
    pairs = ", ".join(f"{quote(k)}, {v}" for k, v in changes.items())
    return f"""INSERT INTO {table} OVERRIDING SYSTEM VALUE
        SELECT (jsonb_populate_record(t, jsonb_build_object({pairs}))).* FROM {table} t
        WHERE t.{key}={quote(value)};"""


def seed(db, base, case):
    (title, opening), history = case.topic, case.history
    topic, conversation = str(uuid.uuid4()), str(uuid.uuid4())
    source_topic = db.run(f"SELECT topic_id FROM conversations WHERE id={quote(base)}")
    turns = sum(role == "student" for role, _ in history)
    changes = {"id": quote(conversation), "topic_id": quote(topic), "title": quote(title)}
    changes["turn_count"] = str(turns)
    changes["conversation_number"] = "(SELECT max(conversation_number) + 1 FROM conversations)"
    sql = copy_row(
        "topics",
        "id",
        source_topic,
        {
            "id": quote(topic),
            "title": quote(title),
            "guiding_questions": f"jsonb_build_array({quote(opening)})",
        },
    )
    sql += copy_row("conversations", "id", base, changes)
    sql += copy_row(
        "exploration_states", "conversation_id", base, {"conversation_id": quote(conversation)}
    )
    for role, content in history:
        sql += f"""INSERT INTO messages (conversation_id, role, content)
            VALUES ({quote(conversation)}, {quote(role)}, {quote(content)});"""
    db.run(sql)
    return conversation


def ask(db, site, base, case):
    conversation = seed(db, base, case)
    # 只送一次；失敗就記下來，不重送
    try:
        events = site.call(
            "POST", f"/api/conversations/{conversation}/messages", {"content": case.student}
        )
        failure = events.rsplit("event: error", 1)[1].strip() if "event: error" in events else None
    except urllib.error.HTTPError as error:
        failure = f"HTTP {error.code}"
    where = f"conversation_id={quote(conversation)}"
    reply = db.json(f"SELECT role, content FROM messages WHERE {where} ORDER BY seq DESC LIMIT 1")
    answered = bool(reply) and reply[0]["role"] == "ai"
    return {
        "student": case.student,
        "reply": reply[0]["content"] if answered else None,
        "failure": failure,
        "evaluation": db.json(f"""SELECT accepted, reason, debug->>'dialogue_policy' AS policy,
            debug->>'ledger_version' AS ledger FROM exploration_evaluations WHERE {where}"""),
        "calls": db.json(
            f"SELECT outcome, measurements FROM exploration_call_traces WHERE {where}"
        ),
    }


def transcript(i, case):
    title, opening = case.topic
    lines = [f"\n## {i + 1}. 學生：「{case.student}」\n\n看什麼：{case.look_for}"]
    lines.append(f"\n題目：{title}（開場白：{opening}）")
    for role, content in case.history:
        lines.append(f"\n{'學生' if role == 'student' else 'AI'}：{content}")
    return lines


def quoted(reply):
    return "> " + (reply or "（沒有回覆）").replace("\n", "\n> ")


def blind(cases, results):
    """每句台詞各自隨機排甲、乙；對照表另外存。"""
    lines, key = ["# 兩版回覆"], []
    for i, case in enumerate(cases):
        order = [0, 1] if secrets.randbelow(2) else [1, 0]
        key.append({"甲": results[order[0]]["name"], "乙": results[order[1]]["name"]})
        lines += transcript(i, case)
        for label, version in zip("甲乙", order, strict=True):
            lines.append(f"\n**{label}**\n\n{quoted(results[version]['replies'][i]['reply'])}")
    return "\n".join(lines) + "\n", key


def requests_made(replies):
    """含後端自己的重試，用來核對實際花了幾次。"""
    return sum(c["measurements"]["provider_http_requests"] for r in replies for c in r["calls"])


def run(args):
    checking = args.command == "check"
    cases = CASES * args.repeat
    versions = [("built-in", None)] if checking else [("built-in", None), ("trial", args.prompts)]
    replies_needed = len(cases) * len(versions)
    if args.approved != replies_needed:
        raise SystemExit(
            f"this makes {replies_needed} paid replies; pass --approved with that number"
        )
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=False)
    db = Database(args.psql, args.database)
    token = prepare(db, args.source, args.student)
    results = []
    for name, prompts in versions:
        with Site(args, prompts, token) as site:
            base = fresh_conversation(db, site, args.student)
            replies = []
            for case in cases:
                replies.append(ask(db, site, base, case))
                results_now = [*results, {"name": name, "replies": replies}]
                text = json.dumps(results_now, ensure_ascii=False, indent=1)
                (out / "results.json").write_text(text, encoding="utf-8")
                if replies[-1]["reply"] is None:
                    raise SystemExit(f"stopped, no reply: {replies[-1]['failure']}")
        # 沒換成功時後端會照用內建版本，比較就沒有意義
        seen = {e["policy"] for r in replies for e in r["evaluation"]}
        if any(p.startswith("trial-") != (prompts is not None) for p in seen):
            raise SystemExit(f"{name}: unexpected dialogue policy {seen}")
        results.append({"name": name, "replies": replies})
        print(name, "done, provider requests:", requests_made(replies))
    if checking:
        lines = ["# 這一版的回覆"]
        for i, case in enumerate(cases):
            lines += [*transcript(i, case), "\n" + quoted(results[0]["replies"][i]["reply"])]
        (out / "replies.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
        return
    document, key = blind(cases, results)
    (out / "blind.md").write_text(document, encoding="utf-8")
    (out / "key.json").write_text(json.dumps(key, ensure_ascii=False), encoding="utf-8")


def clean(args):
    Database(args.psql, args.database).run(f"DROP DATABASE IF EXISTS {args.database}", "postgres")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["run", "check", "clean"])
    parser.add_argument("--psql", required=True, help="例如 docker exec -i <容器> psql -U socrates")
    parser.add_argument("--database", default="r3_compare", help="副本的名稱，會新建")
    parser.add_argument("--source", help="測試站的資料庫，只讀")
    parser.add_argument("--student", help="已開過對話的合成學生學號")
    parser.add_argument("--binary", help="後端執行檔")
    parser.add_argument("--env-file", help="測試站的環境變數檔")
    parser.add_argument("--prompts", help="要和內建版本比較的提示詞資料夾")
    parser.add_argument("--port", type=int, default=3210)
    parser.add_argument("--out", help="輸出目錄，不能已存在")
    parser.add_argument("--repeat", type=int, default=1, help="整組台詞跑幾次")
    parser.add_argument("--approved", type=int, help="已獲同意的付費回覆數，和要跑的不同就不跑")
    args = parser.parse_args()
    if not args.database.startswith("r3_compare"):
        parser.error("the copy's name must start with r3_compare")
    if args.command == "clean":
        clean(args)
        return
    needed = ["source", "student", "binary", "env_file", "out"]
    if args.command == "run":
        needed.append("prompts")
    if missing := [name for name in needed if not getattr(args, name)]:
        parser.error(f"{args.command} needs: " + ", ".join(missing))
    run(args)


if __name__ == "__main__":
    main()
