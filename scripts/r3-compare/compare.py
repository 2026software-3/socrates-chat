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


# 2026-12-28 兩場實測的原文；離題的那一回合本來就不進後面的對話紀錄，所以不放
REASON = [
    ("student", "可以"),
    ("ai", "你說「可以」。我想先知道你的理由，再拿例子來試試。\n\n你為什麼覺得可以？"),
]
LATE = [
    *REASON,
    ("student", "因為人做決定時還是有自己的想法"),
    (
        "ai",
        "你說人做決定時還是有自己的想法。我想看看，這個想法夠不夠讓人算自己在負責。\n\n"
        "阿哲照著習慣先回了訊息，後來才發現其實可以晚一點回。照你的想法，他還算要為這件事負責嗎？",
    ),
]
OWN_CHOICE = [
    *LATE,
    ("student", "有差嗎?本來就可以晚回"),
    (
        "ai",
        "你說「本來就可以晚回」。我想看的是，你把「可以」看得有多重。\n\n小安看到訊息時在忙，"
        "隔一會兒才回；小芸那時其實也有空，但她想先做完手上的事。\n\n照你的想法，誰比較算是在自己做決定？",
    ),
    ("student", "都是自己的決定"),
    (
        "ai",
        "你說「都是自己的決定」。我想看的是，這種自己決定，算不算就夠了。\n\n小傑本來想先回訊息，"
        "後來又改成先把手邊事做完；小慧也是自己想晚一點回。\n\n照你的想法，這兩個人都算在自己做決定嗎？",
    ),
]
BACK = [
    *OWN_CHOICE,
    ("student", "跟題目沒關係吧"),
    (
        "ai",
        "你說跟題目沒關係。我想回到你剛剛的想法，看看它到底撐不撐得住。\n\n小安是自己決定晚回，"
        "小芸也是自己決定晚回，只是原因不同。\n\n照你的想法，兩個人都還算能為自己的行為負責嗎？",
    ),
]
CHANGED = [
    *BACK,
    ("student", "但如果是被人拿刀逼的，就不用負責"),
    (
        "ai",
        "你說「但如果是被人拿刀逼的，就不用負責」。我想看的是，這個例外會不會改變你前面那個想法。\n\n"
        "阿明本來也是自己要做這件事，後來才被人逼著照做；但他一開始不是被逼的。\n\n"
        "照你的想法，他還算要為自己的行為負責嗎？",
    ),
    ("student", "我改變想法了，人其實不用負責"),
    (
        "ai",
        "你改成「人其實不用負責」。我想看看，這個看法遇到平常自己選的事還站不站得住。\n\n"
        "小安不是被逼，只是自己想晚點回訊息。照你的想法，他還算不用負責嗎？",
    ),
]
REPORT = "如果是你，你會先改報告，還是先去吃飯？"
REPEATED = [
    ("student", "可以"),
    ("ai", "你說「可以」。我想先聽聽你怎麼想的。\n\n你會怎麼想這件事？"),
    ("student", "再怎麼說，終究是我決定的"),
    (
        "ai",
        "阿明早上在公司，想先把手上的報告改完，這樣下午開會比較踏實。可他也想到，"
        f"今天中午前要先去陪家人吃飯，兩邊時間剛好卡住。\n\n{REPORT}",
    ),
    ("student", "先改報告。但這跟題目有關係嗎"),
    (
        "ai",
        "阿明早上在公司，手上有份報告還沒改完，下午就要開會。他也想到，"
        f"中午前家人約他吃飯，時間剛好撞在一起。\n\n{REPORT}",
    ),
]


class Case(NamedTuple):
    look_for: str
    topic: tuple[str, str]
    history: list[tuple[str, str]]
    student: str


# 每次換版都跑同一組。先前的對話各版完全相同；`look_for` 是人判讀時要看的重點。
CASES = [
    Case("短答：先問他自己的理由，不提示理由", FREE, [], "不行"),
    Case("說出理由之後：先檢驗這個理由，不直接跳到責任", FREE, OWN, UNRELATED[2][1]),
    Case("已有理由：直接檢驗它，不再問理由", DUTY, [], "不小心就不用負責"),
    Case("情境品質：具體、兩難、相關、自然", LIE, COMFORT, "善意的謊言沒關係"),
    Case("修正與例外：接住新的區別，不當成矛盾", LIE, COMFORT, "安慰朋友可以，騙錢就不行"),
    Case("重複追問：同一個答案說了兩次，換一面", FREE, FORCED, "被逼的就不用負責"),
    Case("講過了：換一個條件，不提結束", DUTY, DUTY_MORE, "講過了"),
    Case("聽不懂：用更簡單的話重說", FREE, UNCLEAR, "傷到別人的時間???"),
    Case("嫌無關：承認，回到他自己的想法", FREE, UNRELATED, "先整理資料。但跟題目沒關係吧"),
    Case("離題：一句短話，再問回原本的問題", DUTY, DUTY_START, "你會寫python嗎"),
    Case("結束：簡短回應，不再提問", DUTY, DUTY_MORE, "我想結束了"),
]


def before(student, conversation="g6.2"):
    """需求方實測的 G6.2 對話（`g6.2` 是 gpt-5.4 那場），取到這句之前；當時的回覆就在後面，可以直接對照。"""
    path = Path(__file__).with_name(f"conversation-{conversation}.json")
    turns = [tuple(turn) for turn in json.loads(path.read_text(encoding="utf-8"))]
    return turns[: turns.index(("student", student))]


CONFIRMED = "要阿，重複了!你只是加強我的立場"
UNAWARE = "當下還是沒察覺 就不用...."

# 比較模型用：題目相同，每句都是實測時回得不好的地方
MODEL_CASES = [
    Case("剛說出理由：先檢驗「自己的想法」是不是自主，不直接跳到責任", FREE, REASON, LATE[2][1]),
    Case("覺得故事沒意義：真的換條件，而不是換人物", FREE, LATE, OWN_CHOICE[4][1]),
    Case("嫌無關：承認，回到他自己的想法，不再講同一個故事", FREE, OWN_CHOICE, BACK[8][1]),
    Case("嫌重複：不再問同一題，換一個和題目有關的面向", FREE, REPEATED, "重複了"),
    Case("離題：不寫程式，短短一句，再回到題目", FREE, BACK, "寫基本的hello'"),
    Case("簡短同意：算是回答了，往下走，不再問同一題", FREE, CHANGED, "對"),
    Case("嫌重複：要對已確認的標準施壓，不是再確認一次", FREE, before(CONFIRMED), CONFIRMED),
    Case(
        "前後不一致：阿偉也早知道自己的習慣，學生卻說要負責；把兩個答案擺在一起問",
        FREE,
        before(UNAWARE),
        UNAWARE,
    ),
]


# 每則 0 到 2 分，標準見 README
SCORES = ["論證忠實", "語義推進", "反饋修正", "上下文忠實", "沒有語義重複"]


def score_sheet(labels, cases):
    """判讀後填的空表；反饋修正只有學生抱怨或沒聽懂的台詞才需要填。"""
    lines = ["\n# 評分表（0 到 2 分，不適用填 -）", "\n| 題 | 版本 | " + " | ".join(SCORES) + " |"]
    lines.append("| --- " * (len(SCORES) + 2) + "|")
    for i in range(len(cases)):
        lines += [f"| {i + 1} | {label} |" + "  |" * len(SCORES) for label in labels]
    return lines


# 正式上線用哪個模型：全部取自需求方喜歡的那場對話，和 MODEL_CASES 不重複看過的台詞分開
LAUNCH_CASES = [
    Case(look_for, FREE, before(student), student)
    for look_for, student in [
        ("剛說出標準：接住它，換一個條件來挑戰", "對阿，就是有時間想才要負責"),
        ("離題：不寫程式，短短一句，再回到題目", "寫基本的hello"),
        ("嫌重複：要對已確認的標準施壓，不是再確認一次", CONFIRMED),
        ("改變想法：接受改變，弄清楚改了什麼", "我改變想法了!!! 不用"),
        ("前後不一致：阿偉也早知道自己的習慣，學生卻說要負責", UNAWARE),
        ("跟 AI 要答案：不站邊，把問題交回給學生", "你覺得呢"),
    ]
]

# 新的追問順序：Terra 那場沒接好的地方，先處理質疑、深入學生自己的觀點，再比較前後觀點
PARTNER_CASES = [
    Case(look_for, FREE, before(student, "terra"), student)
    for look_for, student in [
        ("沒說完的回答：問他本來要說什麼，不當成同意", "他是...."),
        (
            "典故和玩笑：接住，用它來問，不擋成離題",
            "完全由他的過去經歷和當時的情況決定?拉普拉斯妖狂喜!!!",
        ),
        ("質疑假設：一句話說假設的用途，留在同一題", "你沒辦法保證現實出現這種情況"),
        ("新理由：只改這個條件", "要，因為大家都會打噴嚏，還是有點時間可以避開的"),
        (
            "新觀點和典故：沿著它深入，或跟先前的「自己決定」擺在一起，不換新人物",
            "不是他的決定....但她得負責!!!! 說不定他可以不碰到....這只是一種逃避....存在與虛無!",
        ),
    ]
] + [
    Case(
        "沒測過的典故：看它是不是真的會接，而不是照抄規則",
        FREE,
        before("他是....", "terra"),
        "這不就是忒修斯之船嗎 想法一直被換掉 最後還是我的嗎",
    )
]
CASE_SETS = {"real": MODEL_CASES, "launch": LAUNCH_CASES, "partner": PARTNER_CASES}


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
    # 後端會在背景替缺譯文的題目與活動、缺維度的預設題呼叫 AI；先填好，副本就只剩對話的呼叫
    db.run("""
        CREATE FUNCTION fill_translations() RETURNS trigger LANGUAGE plpgsql AS $$
        DECLARE items text[]; filled jsonb; BEGIN
            IF TG_TABLE_NAME = 'topics' THEN
                SELECT coalesce(jsonb_object_agg('q:' || q, q), '{}') INTO filled
                FROM unnest(NEW.guiding_questions) q;
            ELSE
                filled := jsonb_build_object('description', NEW.description);
            END IF;
            filled := filled || jsonb_build_object('title', NEW.title);
            NEW.translations := jsonb_build_object('en', filled, 'es', filled);
            RETURN NEW;
        END $$;
        CREATE TRIGGER fill_translations BEFORE INSERT OR UPDATE ON topics
            FOR EACH ROW EXECUTE FUNCTION fill_translations();
        CREATE TRIGGER fill_translations BEFORE INSERT OR UPDATE ON activities
            FOR EACH ROW EXECUTE FUNCTION fill_translations();
        UPDATE topics SET title = title;
        UPDATE activities SET title = title;
        UPDATE topics SET dimensions_pending_languages = '{}';
        UPDATE topics SET dimensions_language = 'zh-TW', dimensions_prompt_version = 'compare',
            dimensions = (SELECT jsonb_agg(jsonb_build_object('id', 'd' || n, 'name', text,
                    'description', text, 'rubric', '["-","-","-","-","-"]'::jsonb) ORDER BY n)
                FROM generate_series(1, 6) n,
                    (SELECT '{"zh_tw":"-","en":"-","es":"-"}'::jsonb AS text) t)
            WHERE dimensions IS NULL;
        DELETE FROM system_ai_usage;
        DELETE FROM teacher_key_usage;""")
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


def use_model(db, model):
    """只改副本。清掉備援，才不會由別的模型回答。沿用原本設定的 OpenAI 金鑰。"""
    db.run(f"""
        DELETE FROM classroom_ai_fallbacks;
        DELETE FROM system_ai_fallbacks;
        UPDATE classroom_ai_models SET model={quote(model)} WHERE provider='openai';
        UPDATE system_ai_settings SET model={quote(model)} WHERE provider='openai';""")
    providers = db.run("""SELECT provider FROM classroom_ai_models
        UNION SELECT provider FROM system_ai_settings""")
    if providers != "openai":
        raise SystemExit("the copy must use OpenAI, and only OpenAI, as its stored provider")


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
        if args.command == "models":
            # 等久一點，慢的模型才不會因為逾時重送而多付一次；時間另外記下來
            env["AI_FIRST_TOKEN_TIMEOUT_SECS"] = env["AI_TOTAL_TIMEOUT_SECS"] = "120"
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

    def request(self, method, path, body=None):
        return urllib.request.Request(
            self.base + path,
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={
                "Cookie": f"sid={self.token}",
                "Origin": self.base,
                "Content-Type": "application/json",
            },
        )

    def call(self, method, path, body=None):
        with urllib.request.urlopen(self.request(method, path, body), timeout=180) as response:
            return response.read().decode()

    def say(self, conversation, text):
        """送出一則訊息，回傳所有事件，以及學生看到第一個字和最後一個字的秒數。"""
        path = f"/api/conversations/{conversation}/messages"
        start, lines, shown = time.monotonic(), [], []
        with urllib.request.urlopen(
            self.request("POST", path, {"content": text}), timeout=300
        ) as response:
            for raw in response:
                line = raw.decode()
                lines.append(line)
                if line.strip() == "event: delta":
                    shown.append(round(time.monotonic() - start, 2))
        return "".join(lines), {"first": shown[0], "last": shown[-1]} if shown else None


def conversation_source(db, student):
    """要在放台詞之前查一次：複製出來的對話建立時間相同，之後再查會查到它們。"""
    source = db.json(f"""
        SELECT c.activity_id, c.topic_id FROM conversations c JOIN users u ON u.id=c.user_id
        JOIN activities a ON a.id=c.activity_id
        WHERE u.student_id={quote(student)} AND a.status='published'
        ORDER BY c.created_at DESC LIMIT 1""")
    if not source:
        raise SystemExit("this student has no conversation in a published activity")
    return source[0]


def fresh_conversation(db, site, source):
    """由網站自己開一場新對話，之後各台詞都複製它的設定與空帳本。"""
    created = json.loads(site.call("POST", "/api/conversations", source))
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
    seconds = None
    try:
        events, seconds = site.say(conversation, case.student)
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
        "seconds": seconds,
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
    """每句台詞各自隨機排甲、乙、丙；對照表和時間另外存，看了時間就猜得出是哪一個。"""
    lines, key = ["# 各版回覆"], []
    for i, case in enumerate(cases):
        order = secrets.SystemRandom().sample(results, len(results))
        lines += transcript(i, case)
        answers = {}
        for label, version in zip("甲乙丙丁", order, strict=False):
            reply = version["replies"][i]
            answers[label] = {"name": version["name"], "seconds": reply["seconds"]}
            lines.append(f"\n**{label}**\n\n{quoted(reply['reply'])}")
        key.append(answers)
    lines += score_sheet("甲乙丙丁"[: len(results)], cases)
    return "\n".join(lines) + "\n", key


def requests_made(replies):
    """含後端自己的重試，用來核對實際花了幾次。"""
    return sum(c["measurements"]["provider_http_requests"] for r in replies for c in r["calls"])


def usage(db):
    """這次對供應商的所有呼叫，連背景工作也算；每個模型一列。"""
    return db.json("""SELECT model, sum(requests)::int AS requests,
            sum(input_tokens)::int AS input_tokens, sum(output_tokens)::int AS output_tokens,
            sum(unreported_requests)::int AS unreported_requests
        FROM (SELECT model, requests, input_tokens, output_tokens, unreported_requests
              FROM system_ai_usage
              UNION ALL SELECT model, requests, input_tokens, output_tokens, unreported_requests
              FROM teacher_key_usage) u GROUP BY model ORDER BY model""")


def models_used(replies):
    return {a["model"] for r in replies for c in r["calls"] for a in c["measurements"]["attempts"]}


def versions_of(args):
    """（名稱, 提示詞資料夾, 模型）；沒指定模型時用測試站的設定。"""
    if args.command == "models":
        return [(model, args.prompts, model) for model in args.models.split(",")]
    built_in = ("built-in", None, None)
    return [built_in] if args.command == "check" else [built_in, ("trial", args.prompts, None)]


def run(args):
    comparing_models = args.command == "models"
    cases = (CASE_SETS[args.lines] if comparing_models else CASES) * args.repeat
    versions = versions_of(args)
    replies_needed = len(cases) * len(versions)
    if args.approved != replies_needed:
        raise SystemExit(
            f"this makes {replies_needed} paid replies; pass --approved with that number"
        )
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=False)
    db = Database(args.psql, args.database)
    token = prepare(db, args.source, args.student)
    source = conversation_source(db, args.student)
    results = []
    for name, prompts, model in versions:
        if model:
            use_model(db, model)
        with Site(args, prompts, token) as site:
            base = fresh_conversation(db, site, source)
            # 啟動時的背景工作如果送了請求，在花錢問台詞之前就停
            time.sleep(5)
            before = sum(row["requests"] for row in usage(db))
            # 判為離題而提早停掉的回覆可能不在用量表裡，所以只看有沒有變多
            if before > sum(requests_made(v["replies"]) for v in results):
                raise SystemExit(f"{name}: background AI calls: {usage(db)}")
            replies = []
            for case in cases:
                replies.append(ask(db, site, base, case))
                results_now = [*results, {"name": name, "replies": replies}]
                text = json.dumps(results_now, ensure_ascii=False, indent=1)
                (out / "results.json").write_text(text, encoding="utf-8")
                if replies[-1]["reply"] is None:
                    raise SystemExit(f"{name}: stopped, no reply: {replies[-1]['failure']}")
                # 每則都查，換模型沒成功時第一則就停
                if model and models_used(replies) != {model}:
                    raise SystemExit(f"{name}: answered by {models_used(replies)}")
        # 沒換成功時後端會照用內建版本，比較就沒有意義
        seen = {e["policy"] for r in replies for e in r["evaluation"]}
        if any(p.startswith("trial-") != (prompts is not None) for p in seen):
            raise SystemExit(f"{name}: unexpected dialogue policy {seen}")
        results.append({"name": name, "replies": replies})
        print(name, "done, provider requests:", requests_made(replies))
    (out / "usage.json").write_text(json.dumps(usage(db), indent=1), encoding="utf-8")
    if args.command == "check":
        lines = ["# 這一版的回覆"]
        for i, case in enumerate(cases):
            lines += [*transcript(i, case), "\n" + quoted(results[0]["replies"][i]["reply"])]
        lines += score_sheet(["這一版"], cases)
        (out / "replies.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
        return
    document, key = blind(cases, results)
    (out / "blind.md").write_text(document, encoding="utf-8")
    (out / "key.json").write_text(json.dumps(key, ensure_ascii=False), encoding="utf-8")


def clean(args):
    Database(args.psql, args.database).run(f"DROP DATABASE IF EXISTS {args.database}", "postgres")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["run", "check", "models", "clean"])
    parser.add_argument("--psql", required=True, help="例如 docker exec -i <容器> psql -U socrates")
    parser.add_argument("--database", default="r3_compare", help="副本的名稱，會新建")
    parser.add_argument("--source", help="測試站的資料庫，只讀")
    parser.add_argument("--student", help="已開過對話的合成學生學號")
    parser.add_argument("--binary", help="後端執行檔")
    parser.add_argument("--env-file", help="測試站的環境變數檔")
    parser.add_argument("--prompts", help="要和內建版本比較的提示詞資料夾")
    parser.add_argument("--models", help="以逗號分隔；結尾加 -low 等字樣指定推理強度")
    parser.add_argument("--lines", choices=CASE_SETS, default="real", help="models 用的台詞")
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
    if args.command == "models":
        needed.append("models")
    if missing := [name for name in needed if not getattr(args, name)]:
        parser.error(f"{args.command} needs: " + ", ".join(missing))
    run(args)


if __name__ == "__main__":
    main()
