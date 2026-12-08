"""Evaluate deidentified observed trajectories; never infer unobserved endings or fabricate labels."""
import argparse
import hashlib
import json
import math
from collections import defaultdict
from pathlib import Path

READY = {"CONVERGE_READY", "WRAPPING_UP"}


def ratio(n, d):
    return n / d if d else None


def percentile(values, q):
    values = sorted(values)
    return values[max(0, math.ceil(len(values) * q) - 1)] if values else None


def interval(rows, key):
    values = [r[key] for r in rows if r.get(key) is not None]
    if not values:
        return None
    value = values[0]
    if len(value) != 2 or not all(isinstance(n, int) and not isinstance(n, bool) and n >= 1 for n in value) or value[0] > value[1] or any(v != value for v in values):
        raise ValueError("inconsistent or invalid interval")
    return value


def f1(rows, predicted, gold):
    tp = fp = fn = annotated = 0
    for row in rows:
        if row.get(predicted) is None or row.get(gold) is None:
            continue
        # Keys must already be aligned/adjudicated by annotators, not compared by prose similarity.
        p = {tuple(k) if isinstance(k, list) else k for k in row[predicted]}
        g = {tuple(k) if isinstance(k, list) else k for k in row[gold]}
        tp += len(p & g); fp += len(p - g); fn += len(g - p); annotated += 1
    return {"annotated_turns": annotated, "precision": ratio(tp, tp+fp),
            "recall": ratio(tp, tp+fn), "f1": ratio(2*tp, 2*tp+fp+fn)}


def evaluate(rows):
    groups = defaultdict(list)
    for row in rows:
        groups[row["conversation_id"]].append(row)
    valid = [r for r in rows if r.get("accepted") is True and r.get("progress_observed") is not False]
    tp = fp = fn = stalled = stalled_hit = 0
    for row in valid:
        action = row.get("human_action")
        if action not in ("CONTINUE", "READY", "STALLED"):
            continue
        predicted = row.get("candidate") in READY
        truth = action != "CONTINUE"
        tp += int(predicted and truth); fp += int(predicted and not truth); fn += int(not predicted and truth)
        if action == "STALLED": stalled += 1; stalled_hit += int(predicted)
    ready_early = ready_late = ready_labelled = end_early = end_late = end_labelled = 0
    ready_excess = []; end_excess = []; delays = []; traces = []
    ready_censored = end_censored = user_ends = 0
    for cid, history in sorted(groups.items()):
        history = sorted(history, key=lambda r: r["turn_index"])
        turns = [r["turn_index"] for r in history]
        if any(not isinstance(t, int) or isinstance(t, bool) for t in turns) or turns != list(range(1, len(turns)+1)):
            raise ValueError("evaluation needs a complete observed prefix starting at turn 1")
        ready = next((r["turn_index"] for r in history if r.get("accepted") is True and r.get("progress_observed") is not False and r.get("candidate") in READY), None)
        ready_bounds = interval(history, "ready_interval")
        stop_bounds = interval(history, "stop_interval")
        observed = [r for r in history if r.get("actual_end_turn") is not None]
        endings = {r["actual_end_turn"] for r in observed}
        reasons = {r.get("actual_end_reason") for r in observed}
        if len(endings) > 1 or len(reasons) > 1: raise ValueError("inconsistent observed ending")
        end = next(iter(endings), None); reason = next(iter(reasons), None)
        if end is not None and (not isinstance(end, int) or isinstance(end, bool) or end < 1 or end > turns[-1]):
            raise ValueError("ending must be observed within the supplied prefix")
        if end is not None and (not isinstance(reason, str) or not reason.strip()):
            raise ValueError("observed ending requires its reason; unknown is not automatic")
        if ready is None: ready_censored += 1
        elif ready_bounds:
            lo, hi = ready_bounds; ready_labelled += 1
            ready_early += int(ready < lo); ready_late += int(ready > hi); ready_excess.append(max(0,ready-hi))
        if end is None: end_censored += 1
        elif reason == "USER_REQUEST": user_ends += 1
        else:
            if stop_bounds:
                lo, hi = stop_bounds; end_labelled += 1
                end_early += int(end < lo); end_late += int(end > hi); end_excess.append(max(0,end-hi))
            if ready is not None and end >= ready: delays.append(end-ready)
        traces.append({"conversation_id":cid,"first_candidate_turn":ready,"observed_end_turn":end,"end_reason":reason})
    policy = [r for r in valid if r.get("candidate_before") in READY and r.get("candidate") in READY and isinstance(r.get("opened_new_topic"),bool)]
    natural = [r for r in valid if r.get("reason") == "NATURAL_CONVERGENCE" and r.get("critical_open") is not None]
    duplicate_total = duplicate_count = annotated_facts = 0
    for history in groups.values():
        seen = set()
        for row in sorted(history,key=lambda r:r["turn_index"]):
            if row.get("accepted") is not True or row.get("new_scored_fact_keys") is None: continue
            annotated_facts += 1
            for key in row["new_scored_fact_keys"]:
                duplicate_total += 1; duplicate_count += int(key in seen); seen.add(key)
    latencies = [r["latency_ms"] for r in rows if r.get("latency_ms") is not None]
    if any(not isinstance(v,(int,float)) or isinstance(v,bool) or not math.isfinite(v) or v < 0 for v in latencies):
        raise ValueError("invalid latency")
    token_fields = ["original_input_tokens","original_output_tokens","exploration_input_tokens","exploration_output_tokens"]
    tokens = {}
    for origin in ("provider","tokenizer","estimate"):
        measured = [r for r in rows if r.get("token_measurement") == origin]
        totals = {}
        for field in token_fields:
            values = [r[field] for r in measured if r.get(field) is not None]
            if any(not isinstance(v,int) or isinstance(v,bool) or v < 0 for v in values): raise ValueError("invalid tokens")
            totals[field] = sum(values) if values else None
        tokens[origin] = {"observations":len(measured),"totals":totals}
    return {"tool_version":"addc-evaluation-v0.2.1","conversations":len(groups),
            "candidate_precision":ratio(tp,tp+fp),"candidate_recall":ratio(tp,tp+fn),"stalled_recall":ratio(stalled_hit,stalled),
            "premature_candidate_rate":ratio(ready_early,ready_labelled),"late_candidate_rate":ratio(ready_late,ready_labelled),
            "mean_candidate_excess_turns":ratio(sum(ready_excess),len(ready_excess)),"candidate_censored":ready_censored,
            "premature_stop_rate":ratio(end_early,end_labelled),"late_stop_rate":ratio(end_late,end_labelled),
            "mean_stop_excess_turns":ratio(sum(end_excess),len(end_excess)),"ending_censored":end_censored,"user_requested_ends":user_ends,
            "ready_to_end_delay":{"observations":len(delays),"mean":ratio(sum(delays),len(delays)),"p50":percentile(delays,.5),"p95":percentile(delays,.95)},
            "ready_new_topic_rate":ratio(sum(r["opened_new_topic"] for r in policy),len(policy)),
            "natural_candidate_with_critical_rate":ratio(sum(r["critical_open"]>0 for r in natural),len(natural)),
            "event_identification":f1(valid,"predicted_event_keys","gold_event_keys"),"branch_linkage":f1(valid,"predicted_branch_links","gold_branch_links"),
            "duplicate_scoring":{"annotated_turns":annotated_facts,"duplicate_count":duplicate_count,"rate":ratio(duplicate_count,duplicate_total)},
            "latency_ms":{"observations":len(latencies),"p50":percentile(latencies,.5),"p95":percentile(latencies,.95),"quantile_method":"nearest_rank"},
            "tokens":tokens,"trajectories":traces,
            "limitations":["Missing labels and measurements stay null; estimates are separate from measured tokens.","Offline replay does not simulate policy-induced changes in student replies."]}


def read(path):
    raw = path.read_bytes()
    return [json.loads(line) for line in raw.decode("utf-8").splitlines() if line.strip()], hashlib.sha256(raw).hexdigest()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input",type=Path);parser.add_argument("output",type=Path);parser.add_argument("--baseline",type=Path)
    args=parser.parse_args();rows,digest=read(args.input);report=evaluate(rows);report["data_sha256"]=digest
    if args.baseline:
        baseline,baseline_digest=read(args.baseline)
        if {r['conversation_id'] for r in baseline}!={r['conversation_id'] for r in rows}:parser.error("baseline must contain the same conversation groups")
        report["baseline"]={"data_sha256":baseline_digest,"metrics":evaluate(baseline)}
    args.output.parent.mkdir(parents=True,exist_ok=True)
    args.output.write_text(json.dumps(report,ensure_ascii=False,indent=2,allow_nan=False),encoding="utf-8")


if __name__ == "__main__": main()
