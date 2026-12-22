"""staging 語意策略開／關 A/B 的統計（#801）。唯讀，只輸出統計數字，不輸出聊天原文或任何識別資訊。

兩個子指令，中間用 psql 接起來（完整用法見同目錄 README.md）：

  analyze.py sql --parameter-version <版本> --since <A/B 開始時間>   # 印出唯讀 SQL
  analyze.py report [--json] < rows.txt                              # 讀 psql -At 的輸出，依組別統計

SQL 包在 BEGIN READ ONLY; ... ROLLBACK; 裡，只讀計數、版本、時間、延遲與 token 數，不讀 messages.content，
也不輸出對話或使用者 ID。只納入：同一個參數版本、對照組與策略組各自指定的提示詞版本、A/B 開始之後建立、
而且狀態裡記有 A/B 分組（strategy_ab）的動態維度對話。--legacy-arms 只用來驗證 SQL：沒有分組紀錄的舊對話
依有沒有策略狀態歸組，數字不能當成 A/B 結果。
"""

import argparse
import json
import math
import statistics
import sys
from collections import Counter

CONTROL_PROMPT = "addc-local-v0.2.10"
STRATEGY_PROMPT = "addc-local-v0.3.1-phase-a"
ARMS = ("control", "semantic")


def literal(value: str) -> str:
    return "'" + value.replace("'", "''") + "'"


def build_sql(
    parameter_version: str,
    since: str,
    control_prompt: str,
    strategy_prompt: str,
    legacy_arms: bool,
) -> str:
    has_strategy = "jsonb_typeof(s.state->'strategy') = 'object'"
    recorded = "s.state->'strategy_ab'->>'arm'"
    arm = (
        f"COALESCE({recorded}, CASE WHEN {has_strategy} THEN 'semantic' ELSE 'control' END)"
        if legacy_arms
        else recorded
    )
    return f"""BEGIN READ ONLY;
WITH conv AS (
  SELECT c.id, c.status, c.turn_count, {arm} AS arm, s.state->'strategy' AS final_strategy
  FROM exploration_states s JOIN conversations c ON c.id = s.conversation_id
  WHERE s.mode = 'local_active'
    AND s.parameter_version = {literal(parameter_version)}
    AND c.created_at >= {literal(since)}::timestamptz
    AND (({has_strategy} AND s.prompt_version = {literal(strategy_prompt)})
      OR (NOT {has_strategy} AND s.prompt_version = {literal(control_prompt)}))
), evals AS (
  SELECT e.conversation_id, e.accepted, e.reason,
    COALESCE(e.debug->>'actual_ended', 'false') = 'true' AS ended_here,
    jsonb_typeof(e.debug->'strategy_after'->'validation_error') = 'string' AS strategy_error,
    COALESCE(jsonb_typeof(e.debug->'strategy_after'->'conflicts') = 'array'
      AND jsonb_array_length(e.debug->'strategy_after'->'conflicts') > 0, false) AS strategy_conflict,
    e.revision
  FROM exploration_evaluations e JOIN conv ON conv.id = e.conversation_id
), calls AS (
  SELECT t.conversation_id,
    (SELECT COALESCE(sum((a->>'latency_ms')::float8), 0) FROM jsonb_array_elements(t.measurements->'attempts') a) AS latency_ms,
    (SELECT sum((a->>'reported_output_tokens')::float8) FROM jsonb_array_elements(t.measurements->'attempts') a) AS output_tokens,
    (SELECT sum((a->>'reported_input_tokens')::float8) FROM jsonb_array_elements(t.measurements->'attempts') a) AS input_tokens,
    jsonb_array_length(t.measurements->'attempts') AS attempts,
    EXISTS (SELECT 1 FROM jsonb_array_elements(t.measurements->'attempts') a WHERE a->>'success' = 'true') AS succeeded
  FROM exploration_call_traces t JOIN conv ON conv.id = t.conversation_id
  WHERE t.outcome = 'chat_reply' AND jsonb_typeof(t.measurements->'attempts') = 'array'
)
SELECT json_build_object(
  'arm', conv.arm,
  'status', conv.status,
  'turns', conv.turn_count,
  'natural_end', EXISTS (SELECT 1 FROM evals WHERE evals.conversation_id = conv.id AND ended_here),
  'end_reason', CASE WHEN conv.status <> 'ended' THEN 'NOT_ENDED' ELSE COALESCE(
    (SELECT reason FROM evals WHERE evals.conversation_id = conv.id AND ended_here ORDER BY revision DESC LIMIT 1),
    'USER_OR_EXTERNAL_END') END,
  'evaluations', (SELECT count(*) FROM evals WHERE evals.conversation_id = conv.id),
  'rejected', (SELECT count(*) FROM evals WHERE evals.conversation_id = conv.id AND NOT accepted),
  'rejection_reasons', (SELECT json_object_agg(reason, n) FROM (SELECT reason, count(*) AS n FROM evals
    WHERE evals.conversation_id = conv.id AND NOT accepted GROUP BY reason) r),
  'strategy_error_turns', (SELECT count(*) FROM evals WHERE evals.conversation_id = conv.id AND strategy_error),
  'strategy_conflict_turns', (SELECT count(*) FROM evals WHERE evals.conversation_id = conv.id AND strategy_conflict),
  'final_strategy_error', COALESCE(jsonb_typeof(conv.final_strategy->'validation_error') = 'string', false),
  'final_strategy_conflict', COALESCE(jsonb_typeof(conv.final_strategy->'conflicts') = 'array'
    AND jsonb_array_length(conv.final_strategy->'conflicts') > 0, false),
  'calls', (SELECT COALESCE(json_agg(json_build_object('latency_ms', latency_ms, 'output_tokens', output_tokens,
    'input_tokens', input_tokens, 'attempts', attempts, 'succeeded', succeeded)), '[]'::json)
    FROM calls WHERE calls.conversation_id = conv.id)
)
FROM conv WHERE conv.arm IS NOT NULL;
ROLLBACK;
"""


def read_rows(lines):
    rows = []
    for line in lines:
        line = line.strip()
        if line.startswith("{"):
            rows.append(json.loads(line))
    return rows


def quantile(values, q):
    if not values:
        return None
    ordered = sorted(values)
    position = (len(ordered) - 1) * q
    low, high = math.floor(position), math.ceil(position)
    return ordered[low] + (ordered[high] - ordered[low]) * (position - low)


def rate(numerator, denominator):
    return None if denominator == 0 else numerator / denominator


def fisher_two_sided(a, b, c, d):
    """2x2 表 [[a, b], [c, d]] 的 Fisher 精確檢定雙尾 p 值。"""
    row1, col1, n = a + b, a + c, a + b + c + d
    if row1 == 0 or c + d == 0:
        return None

    def probability(x):
        return math.comb(col1, x) * math.comb(n - col1, row1 - x) / math.comb(n, row1)

    observed = probability(a)
    low, high = max(0, row1 + col1 - n), min(row1, col1)
    return min(
        1.0,
        sum(p for x in range(low, high + 1) if (p := probability(x)) <= observed * (1 + 1e-9)),
    )


def summarize(rows):
    conversations = len(rows)
    natural = [r for r in rows if r["natural_end"]]
    ended = [r for r in rows if r["status"] == "ended"]
    calls = [c for r in rows for c in r["calls"]]
    succeeded = [c for c in calls if c["succeeded"]]
    evaluations = sum(r["evaluations"] for r in rows)
    rejected = sum(r["rejected"] for r in rows)
    reasons = Counter()
    for r in rows:
        reasons.update(r["rejection_reasons"] or {})
    latency = [c["latency_ms"] / 1000 for c in succeeded]
    output = [c["output_tokens"] for c in succeeded if c["output_tokens"] is not None]
    input_tokens = [c["input_tokens"] for c in succeeded if c["input_tokens"] is not None]
    natural_turns = [r["turns"] for r in natural]
    return {
        "conversations": conversations,
        "ended": len(ended),
        "natural_end": len(natural),
        "natural_end_rate": rate(len(natural), conversations),
        "end_reasons": dict(Counter(r["end_reason"] for r in rows).most_common()),
        "turns_to_natural_end": {
            "median": statistics.median(natural_turns) if natural_turns else None,
            "mean": statistics.fmean(natural_turns) if natural_turns else None,
            "min": min(natural_turns, default=None),
            "max": max(natural_turns, default=None),
        },
        "reply_turns": len(calls),
        "reply_latency_s": {"p50": quantile(latency, 0.5), "p90": quantile(latency, 0.9)},
        "output_tokens": {
            "p50": quantile(output, 0.5),
            "p90": quantile(output, 0.9),
            "mean": statistics.fmean(output) if output else None,
            "reported_turns": len(output),
        },
        "input_tokens_p50": quantile(input_tokens, 0.5),
        "retry_turn_rate": rate(sum(c["attempts"] > 1 for c in calls), len(calls)),
        "final_failure_rate": rate(len(calls) - len(succeeded), len(calls)),
        "evaluations": evaluations,
        "batch_rejected_rate": rate(rejected, evaluations),
        "batch_rejection_reasons": dict(reasons.most_common()),
        "strategy_error_turn_rate": rate(sum(r["strategy_error_turns"] for r in rows), evaluations),
        "strategy_conflict_turn_rate": rate(
            sum(r["strategy_conflict_turns"] for r in rows), evaluations
        ),
        "final_strategy_error_conversations": sum(r["final_strategy_error"] for r in rows),
        "final_strategy_conflict_conversations": sum(r["final_strategy_conflict"] for r in rows),
    }


def report(rows):
    arms = {arm: summarize([r for r in rows if r["arm"] == arm]) for arm in ARMS}
    c, s = arms["control"], arms["semantic"]
    return {
        "arms": arms,
        "natural_end_fisher_p": fisher_two_sided(
            s["natural_end"],
            s["conversations"] - s["natural_end"],
            c["natural_end"],
            c["conversations"] - c["natural_end"],
        ),
        "note": "reply-level figures pool turns across conversations; turns of one conversation "
        "are not independent. Only natural_end_fisher_p is a conversation-level test.",
    }


def fmt(value):
    if value is None:
        return "-"
    if isinstance(value, float):
        return f"{value:.3f}"
    return str(value)


def print_text(result):
    arms = result["arms"]
    lines = [f"{'metric':<40}{'control':>16}{'semantic':>16}"]

    def row(label, get):
        lines.append(f"{label:<40}{fmt(get(arms['control'])):>16}{fmt(get(arms['semantic'])):>16}")

    row("conversations", lambda a: a["conversations"])
    row("ended", lambda a: a["ended"])
    row("natural end", lambda a: a["natural_end"])
    row("natural end rate", lambda a: a["natural_end_rate"])
    row("turns to natural end (median)", lambda a: a["turns_to_natural_end"]["median"])
    row("turns to natural end (mean)", lambda a: a["turns_to_natural_end"]["mean"])
    row("reply turns", lambda a: a["reply_turns"])
    row("reply latency p50 (s)", lambda a: a["reply_latency_s"]["p50"])
    row("reply latency p90 (s)", lambda a: a["reply_latency_s"]["p90"])
    row("output tokens p50", lambda a: a["output_tokens"]["p50"])
    row("output tokens p90", lambda a: a["output_tokens"]["p90"])
    row("output tokens mean", lambda a: a["output_tokens"]["mean"])
    row("input tokens p50", lambda a: a["input_tokens_p50"])
    row("retry turn rate", lambda a: a["retry_turn_rate"])
    row("final failure rate", lambda a: a["final_failure_rate"])
    row("batch rejected rate", lambda a: a["batch_rejected_rate"])
    row("strategy validation error turn rate", lambda a: a["strategy_error_turn_rate"])
    row("strategy conflict turn rate", lambda a: a["strategy_conflict_turn_rate"])
    row("final strategy error (conversations)", lambda a: a["final_strategy_error_conversations"])
    row(
        "final strategy conflict (conversations)",
        lambda a: a["final_strategy_conflict_conversations"],
    )
    lines.append(f"natural end rate, Fisher exact p: {fmt(result['natural_end_fisher_p'])}")
    for label, key in (("end reasons", "end_reasons"), ("rejections", "batch_rejection_reasons")):
        for arm in ARMS:
            lines.append(f"{label} [{arm}]: {json.dumps(arms[arm][key], ensure_ascii=False)}")
    lines.append(f"note: {result['note']}")
    print("\n".join(lines))


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    sql = sub.add_parser("sql", help="印出唯讀 SQL")
    sql.add_argument("--parameter-version", required=True)
    sql.add_argument(
        "--since", required=True, help="A/B 開始時間（ISO 8601，例如 2026-12-12T00:00:00+08:00）"
    )
    sql.add_argument("--control-prompt", default=CONTROL_PROMPT)
    sql.add_argument("--strategy-prompt", default=STRATEGY_PROMPT)
    sql.add_argument(
        "--legacy-arms",
        action="store_true",
        help="只用來驗證 SQL：沒有分組紀錄的對話依有沒有策略狀態歸組",
    )
    rep = sub.add_parser("report", help="讀 psql -At 的輸出（stdin），依組別統計")
    rep.add_argument("--json", action="store_true")
    args = parser.parse_args()
    if args.command == "sql":
        print(
            build_sql(
                args.parameter_version,
                args.since,
                args.control_prompt,
                args.strategy_prompt,
                args.legacy_arms,
            ),
            end="",
        )
        return
    result = report(read_rows(sys.stdin))
    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
    else:
        print_text(result)


if __name__ == "__main__":
    main()
