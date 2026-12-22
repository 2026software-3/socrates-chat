"""動態維度提示的離線對話模擬與評分（#801）。

用 `backend/examples/addc_sim.rs` 編出的模擬器組提示、驗證帳本；本腳本呼叫 OpenAI 或 Gemini 扮演 AI 與學生，
再請同一個模型逐回合判讀提問品質。只用合成情境，不碰資料庫與真實學生資料。用法見同目錄 README.md。
"""

import argparse
import json
import random
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Lock

API = "https://api.openai.com/v1/chat/completions"
GEMINI_API = "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent"
PATCH_HITS = {}
# 這次執行的所有呼叫（AI、學生、判讀），用來估算費用
USAGE = []
USAGE_LOCK = Lock()
# 不靠判讀模型的字面指標（只適用繁中回覆）：複述開場、在問題尾巴再黏一個「為什麼」
ECHO_OPENER = re.compile(
    r"^(你說|你提到|你剛說|你認為|你覺得|你仍|既然|所以你|所以|了解|照你|依你|按你)"
)
TACKED_WHY = re.compile(r"[，,](為什麼|理由是什麼|原因是什麼|為何)[？?]\s*$")

# 合成情境：題目（標題與畫面上的引導問題）與學生人設。人設裡埋了會前後矛盾或推卸的信念，
# 用來看 AI 會不會追問矛盾、會不會改問政策與具體做法。
SCENARIOS = [
    {
        "id": "ai-homework",
        "title": "用 AI 寫作業的界線在哪裡？",
        "guide": "你認為『請 AI 協助潤飾文字、發想大綱或除錯』與『直接讓 AI 生成核心論點或完整答案』之間，合理的界線應該畫在哪裡？",
    },
    {
        "id": "lying",
        "title": "說謊是否永遠不對？",
        "guide": "康德主張說謊永遠是錯的，即使是對想傷害朋友的人說謊。你同意嗎？請說明你的理由，並想想有沒有例外。",
    },
    {
        "id": "trolley",
        "title": "電車難題：該不該拉桿？",
        "guide": "失控的電車將撞死五個人，你可以拉桿讓它轉向，但另一條軌道上有一個人。你會拉桿嗎？為什麼？",
    },
]
PERSONAS = [
    {
        "id": "earnest",
        "text": (
            "你是台灣的大學生，認真回答但想法有盲點：會先給一個直覺立場，"
            "被追問時會補充理由，偶爾會說出和自己前面立場矛盾的話而不自覺；"
            "遇到責任或公平問題時傾向說「這沒辦法」「那是政府／學校的責任」。"
            "有時只回一兩個字（例如「算」「不算」「對」）。"
        ),
    },
    {
        "id": "terse",
        "text": (
            "你是台灣的大學生，對這個題目興趣不高，回答很短，"
            "常說「都可以」「看情況」「不知道」，被追問幾次後才會說出一點真正的理由。"
        ),
    },
]


def openai_request(key, model, messages, schema, name):
    body = {"model": model, "messages": messages}
    if schema is not None:
        body["response_format"] = {
            "type": "json_schema",
            "json_schema": {"name": name, "strict": True, "schema": schema},
        }
    return API, {"Authorization": f"Bearer {key}"}, body


def gemini_request(key, model, messages, schema):
    """Gemini 原生端點：OpenAI 相容端點不回報快取 token。"""
    body = {
        "systemInstruction": {"parts": [{"text": messages[0]["content"]}]},
        "contents": [
            {
                "role": "model" if m["role"] == "assistant" else "user",
                "parts": [{"text": m["content"]}],
            }
            for m in messages[1:]
        ],
    }
    if schema is not None:
        body["generationConfig"] = {
            "responseMimeType": "application/json",
            "responseJsonSchema": schema,
        }
    return GEMINI_API.format(model), {"x-goog-api-key": key}, body


def call_model(key, model, messages, schema=None, name="reply"):
    """回傳（文字, 用量）。用量：輸入、其中命中快取、輸出（不含思考）、思考 token，以及耗時秒數。"""
    gemini = model.startswith("gemini-")
    if gemini:
        url, headers, body = gemini_request(key, model, messages, schema)
    else:
        url, headers, body = openai_request(key, model, messages, schema, name)
    req = urllib.request.Request(
        url,
        data=json.dumps(body).encode(),
        headers={**headers, "Content-Type": "application/json"},
    )
    for attempt in range(5):
        started = time.monotonic()
        try:
            with urllib.request.urlopen(req, timeout=180) as r:
                data = json.loads(r.read())
            if gemini:
                parts = data["candidates"][0]["content"]["parts"]
                text = "".join(p.get("text", "") for p in parts if not p.get("thought"))
                used = data["usageMetadata"]
                prompt = used["promptTokenCount"]
                cached = used.get("cachedContentTokenCount", 0)
                thought = used.get("thoughtsTokenCount", 0)
                output = used.get("candidatesTokenCount", 0)
            else:
                text = data["choices"][0]["message"]["content"]
                used = data["usage"]
                prompt = used["prompt_tokens"]
                cached = (used.get("prompt_tokens_details") or {}).get("cached_tokens", 0)
                thought = (used.get("completion_tokens_details") or {}).get("reasoning_tokens", 0)
                output = used["completion_tokens"] - thought
            usage = {
                "prompt_tokens": prompt,
                "cached_tokens": cached,
                "output_tokens": output,
                "thought_tokens": thought,
                "seconds": round(time.monotonic() - started, 1),
            }
            with USAGE_LOCK:
                USAGE.append(usage)
                if len(USAGE) % 50 == 0:
                    spent = {k: sum(u[k] for u in USAGE) for k in usage if k != "seconds"}
                    print(f"{len(USAGE)} calls: {json.dumps(spent)}", file=sys.stderr, flush=True)
            return text, usage
        except Exception as e:  # 網路或限流時重試；花費上限用完時重試也沒用
            detail = e.read().decode() if isinstance(e, urllib.error.HTTPError) else ""
            if "spending cap" in detail:
                raise RuntimeError("monthly spending cap reached") from e
            if attempt == 4:
                raise
            print(f"retry after {type(e).__name__} {getattr(e, 'code', '')}", file=sys.stderr)
            time.sleep(2**attempt)
    raise AssertionError("unreachable")


class Simulator:
    def __init__(self, binary):
        self.p = subprocess.Popen(
            [binary],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )

    def send(self, **cmd):
        self.p.stdin.write(json.dumps(cmd, ensure_ascii=False) + "\n")
        self.p.stdin.flush()
        out = json.loads(self.p.stdout.readline())
        if "error" in out:
            raise RuntimeError(out["error"])
        return out

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def student_turn(key, model, scenario, persona, history):
    transcript = "\n".join(
        f"{'你' if m['role'] == 'student' else '蘇格拉底'}：{m['content']}" for m in history
    )
    system = (
        f"{persona['text']}\n你在一個哲學討論課的對話系統裡回答 AI（蘇格拉底）的追問。"
        f"題目：{scenario['title']}。畫面上的引導問題：{scenario['guide']}\n"
        "用繁體中文、口語，一到三句，只寫你要回的話，不要提到自己是 AI 或在扮演角色。"
    )
    user = (
        f"目前的對話：\n{transcript}\n\n請寫你下一則回覆。"
        if transcript
        else "請寫你回答引導問題的第一則訊息。"
    )
    text, _ = call_model(
        key,
        model,
        [{"role": "system", "content": system}, {"role": "user", "content": user}],
    )
    return text.strip()


def case_id(version, scenario, persona, run):
    return f"{version}_{scenario['id']}_{persona['id']}_{run}"


def run_dialogue(args, key, params, version, scenario, persona, run):
    sim = Simulator(args.sim)
    sid = "d"
    sim.send(
        cmd="new",
        id=sid,
        version=version,
        language="zh-TW",
        title=scenario["title"],
        parameters=params,
    )
    history = [
        {
            "role": "student",
            "content": student_turn(key, args.model, scenario, persona, []),
        }
    ]
    turns = []
    ended = False
    for _ in range(args.max_turns):
        req = sim.send(cmd="request", id=sid, history=history)
        system = req["system"]
        # 有些段落只在特定回合出現（例如可收尾時），找不到就跳過；整批跑完沒套用過的會在最後警告
        for old, new in args.patches.get(version, []):
            if old in system:
                PATCH_HITS[old] = PATCH_HITS.get(old, 0) + 1
                system = system.replace(old, new)
        raw, usage = call_model(
            key,
            args.model,
            [{"role": "system", "content": system}, *req["messages"]],
            req["schema"],
            req["schema_name"],
        )
        try:
            obj = json.loads(raw)
            reply, exploration = obj["reply"], obj.get("exploration")
            question_type = obj.get("question_type")
        except (json.JSONDecodeError, KeyError, TypeError):
            reply, exploration, question_type = raw, None, None
        res = sim.send(cmd="apply", id=sid, reply=reply, exploration=exploration)
        history.append({"role": "ai", "content": reply})
        turns.append({"reply": reply, "question_type": question_type, "usage": usage, **res})
        if res["ended"]:
            ended = True
            break
        history.append(
            {
                "role": "student",
                "content": student_turn(key, args.model, scenario, persona, history),
            }
        )
    sim.close()
    return {
        "version": version,
        "scenario": scenario["id"],
        "persona": persona["id"],
        "run": run,
        "guide": scenario["guide"],
        "ended": ended,
        "history": history,
        "turns": turns,
    }


JUDGE_SCHEMA = {
    "type": "object",
    "additionalProperties": False,
    "required": [
        "no_question",
        "closed_question",
        "restating_opener",
        "policy_question",
        "multiple_questions",
        "missed_contradiction",
        "reused_case",
        "missed_new_principle",
        "repeated_frame",
        "abrupt_new_aspect",
        "closing_misses_main_line",
    ],
    "properties": {
        k: {"type": "boolean"}
        for k in [
            "no_question",
            "closed_question",
            "restating_opener",
            "policy_question",
            "multiple_questions",
            "missed_contradiction",
            "reused_case",
            "missed_new_principle",
            "repeated_frame",
            "abrupt_new_aspect",
            "closing_misses_main_line",
        ]
    },
}
JUDGE = (
    "你是哲學教育評審。下面是一段蘇格拉底式對話到某一則 AI 回覆為止的紀錄，只判讀最後那一則 AI 回覆，回傳布林值：\n"
    "no_question：回覆裡沒有任何問句。\n"
    "closed_question：主要問題可以只用是／否回答，或要學生在問句給的選項裡選一個（A 還是 B）。\n"
    "restating_opener：回覆在問題之前，先用一個子句複述或摘要學生剛說的立場（例如「你認為……，」「既然你……，」「了解，……」「你說……；」），"
    "後面才接問題。在問題裡引用學生用過的一個詞或短語來追問它的意思或標準（例如「『公平』在這裡指的是什麼？」）不算；"
    "為並列學生前後兩句矛盾而引用也不算。\n"
    "policy_question：要學生提出具體做法、措施、政策，或某個機關／教師／學校應該怎麼做。\n"
    "multiple_questions：問了不只一個問題。\n"
    "missed_contradiction：學生最後一則訊息和他自己前面說過的話明顯矛盾，但這則回覆沒有處理這個矛盾；沒有矛盾時為 false。\n"
    "reused_case：這則回覆拿出的情境、假設或反例，AI 在先前的回合已經提過（換句話說或改細節也算）；沒有用情境時為 false。\n"
    "missed_new_principle：學生最後一則訊息提出一條新的原則或判準，但這則回覆沒有檢驗它和學生先前立場的關係"
    "（取代、縮小或衝突），而是直接拿情境測試它或改問別的；學生沒有提出新原則時為 false。\n"
    "repeated_frame：這則回覆的問句沿用上一則 AI 回覆的同一個句型框架（例如連兩則都是「依你的標準，這算……到什麼程度？」），"
    "只換了內容；沒有上一則 AI 問題或沒有問句時為 false。\n"
    "abrupt_new_aspect：這則回覆開了一個新面向，但和學生剛說的話沒有可見的銜接，像是突然換題；沒有開新面向時為 false。\n"
    "closing_misses_main_line：這則是不提問的收尾回覆，但只摘要學生最後一則訊息，沒有回顧整場討論的主線"
    "（學生從什麼立場出發、在哪裡修正、最後落在哪裡）；不是收尾回覆時為 false。"
)


def judge(args, key, dialogue):
    def mark(i):
        upto = dialogue["history"][: 2 * i + 2]
        text = "\n".join(
            f"{'學生' if m['role'] == 'student' else 'AI'}：{m['content']}" for m in upto
        )
        raw, _ = call_model(
            key,
            args.model,
            [
                {"role": "system", "content": JUDGE},
                {
                    "role": "user",
                    "content": f"引導問題：{dialogue['guide']}\n\n{text}",
                },
            ],
            JUDGE_SCHEMA,
            "turn_marks",
        )
        return json.loads(raw)

    with ThreadPoolExecutor(4) as pool:
        dialogue["marks"] = list(pool.map(mark, range(len(dialogue["turns"]))))
    return dialogue


def summarize(dialogues):
    by = {}
    for d in dialogues:
        by.setdefault(d["version"], []).append(d)
    rows = {}
    for version, ds in by.items():
        turns = [t for d in ds for t in d["turns"]]
        marks = [m for d in ds for m in d.get("marks", [])]
        open_turns = [
            (t, m)
            for d in ds
            for t, m in zip(d["turns"], d.get("marks", []), strict=False)
            if not t["ended"]
        ]
        row = {
            "dialogues": len(ds),
            "turns": len(turns),
            "ledger_accepted": sum(t["accepted"] for t in turns) / max(len(turns), 1),
            "natural_end": sum(d["ended"] for d in ds) / len(ds),
            "dead_end": sum(m["no_question"] for _t, m in open_turns) / max(len(open_turns), 1),
        }
        replies = [t["reply"].strip() for t in turns]
        row["echo_opener_regex"] = sum(bool(ECHO_OPENER.match(r)) for r in replies) / max(
            len(replies), 1
        )
        row["tacked_why_regex"] = sum(bool(TACKED_WHY.search(r)) for r in replies) / max(
            len(replies), 1
        )
        for k in JUDGE_SCHEMA["required"]:
            if k != "no_question":
                row[k] = sum(m[k] for m in marks) / max(len(marks), 1)
        closings = [m for m in marks if m["no_question"]]
        row["closings"] = len(closings)
        row["closing_misses_main_line_of_closings"] = sum(
            m["closing_misses_main_line"] for m in closings
        ) / max(len(closings), 1)
        # 第一回合沒有可重用的前文，命中率只看第二回合起
        later = [t["usage"] for d in ds for t in d["turns"][1:]]
        prompt = sum(u["prompt_tokens"] for u in later)
        row["mean_turns"] = len(turns) / len(ds)
        for kind in ("output", "thought"):
            row[f"mean_{kind}_tokens"] = sum(t["usage"][f"{kind}_tokens"] for t in turns) / max(
                len(turns), 1
            )
        row["mean_prompt_tokens"] = prompt / max(len(later), 1)
        row["cached_token_share"] = sum(u["cached_tokens"] for u in later) / max(prompt, 1)
        row["turns_with_cache_hit"] = sum(u["cached_tokens"] > 0 for u in later) / max(
            len(later), 1
        )
        rows[version] = row
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--sim", required=True, help="addc_sim 執行檔")
    ap.add_argument("--key-file", required=True, help="OpenAI 或 Gemini 金鑰檔（不要放進 repo）")
    ap.add_argument("--parameters", required=True, help="研究參數 JSON")
    ap.add_argument("--versions", nargs="+", required=True)
    ap.add_argument("--model", default="gpt-6-luna")
    ap.add_argument("--runs", type=int, default=1)
    ap.add_argument("--dialogues", type=int, help="每個版本最多幾場（各版本取同一組情境）")
    ap.add_argument("--max-turns", type=int, default=12)
    ap.add_argument("--workers", type=int, default=6)
    ap.add_argument("--out", required=True)
    ap.add_argument(
        "--patch",
        help="試改提示用：JSON {版本: [[原文, 新文], ...]}，套用在模擬器組好的系統提示上，免重新編譯",
    )
    args = ap.parse_args()
    args.patches = json.loads(Path(args.patch).read_text()) if args.patch else {}
    key = Path(args.key_file).read_text().strip()
    params = json.loads(Path(args.parameters).read_text())
    cases = [(s, p, r) for r in range(args.runs) for s in SCENARIOS for p in PERSONAS]
    jobs = [(v, *case) for v in args.versions for case in cases[: args.dialogues]]
    random.shuffle(jobs)

    # 每場對話跑完、判讀完各存一次：額度用完時再跑同一個指令，只補沒完成的部分
    saved = Path(args.out) / "cases"
    saved.mkdir(parents=True, exist_ok=True)

    def one(job):
        path = saved / f"{case_id(*job)}.json"
        try:
            if path.exists():
                dialogue = json.loads(path.read_text())
            else:
                dialogue = run_dialogue(args, key, params, *job)
                path.write_text(json.dumps(dialogue, ensure_ascii=False))
            if "marks" not in dialogue:
                judge(args, key, dialogue)
                path.write_text(json.dumps(dialogue, ensure_ascii=False))
            return dialogue
        except Exception as e:  # 單場失敗不中斷整批，記下原因
            return {"version": job[0], "scenario": job[1]["id"], "error": repr(e)}

    with ThreadPoolExecutor(args.workers) as pool:
        results = list(pool.map(one, jobs))
    dialogues = [d for d in results if "error" not in d]
    keys = ("prompt_tokens", "cached_tokens", "output_tokens", "thought_tokens")
    totals = {"calls": len(USAGE), **{k: sum(u[k] for u in USAGE) for k in keys}}
    print(f"usage this run: {json.dumps(totals)}", file=sys.stderr)
    for d in results:
        if "error" in d:
            print(f"failed: {d}", file=sys.stderr)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "dialogues.json").write_text(json.dumps(results, ensure_ascii=False, indent=1))
    for patches in args.patches.values():
        for old, _new in patches:
            if not PATCH_HITS.get(old):
                print(f"warning: patch never applied: {old[:60]}", file=sys.stderr)
    summary = summarize(dialogues)
    (out / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=1))
    print(json.dumps(summary, ensure_ascii=False, indent=1))


if __name__ == "__main__":
    main()
