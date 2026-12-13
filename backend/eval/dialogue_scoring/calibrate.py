"""Offline ADDC calibration from replay_addc output; Python standard library only.

Never deploys parameters. Contains no provider calls. Labels and text are not logged.
"""
import argparse
import hashlib
import itertools
import json
import math
import random
import sys
from collections import Counter, defaultdict
from pathlib import Path

GAIN = {"NO_PROGRESS": 0, "MINOR_CLARIFICATION": .25, "NEW_REASON": .5,
        "IMPORTANT_CLARIFICATION": .75, "NEW_CORE_OR_MAJOR_BREAKTHROUGH": 1}


def sigmoid(z):
    return 1 / (1 + math.exp(-z)) if z >= 0 else math.exp(z) / (1 + math.exp(z))


def split_groups(rows, seed):
    """Conversation, student and paraphrase-family linkage belongs in group_id."""
    conversations = {}
    result = {"train": [], "validation": [], "test": []}
    for row in rows:
        cid, group = row["conversation_id"], row["group_id"]
        if cid in conversations and conversations[cid] != group:
            raise ValueError("conversation crosses groups")
        conversations[cid] = group
        n = int(hashlib.sha256(f"{seed}/{group}".encode()).hexdigest()[:8], 16) % 100
        split = "train" if n < 70 else "validation" if n < 85 else "test"
        result[split].append(row)
    if any(not rows for rows in result.values()):
        raise ValueError("need nonempty grouped train/validation/test; add data, do not tune the split")
    return result


def features(rows, beta):
    """Replay H from zero for every beta; never reuse the recorded H or F."""
    histories = defaultdict(list)
    for row in rows:
        histories[row["conversation_id"]].append(row)
    output = []
    for cid in sorted(histories):
        h, last = 0., 0
        for row in sorted(histories[cid], key=lambda r: r["turn_index"]):
            if row["turn_index"] <= last:
                raise ValueError("duplicate turn")
            last = row["turn_index"]
            if not row["accepted"]:
                continue
            # Confirmation-only no-information turns do not update H (same as Rust).
            if row.get("reason") != "awaiting_explicit_confirmation" or row["progress"] != "NO_PROGRESS":
                h = beta * h + (1 - beta) * (1 - GAIN[row["progress"]])
            action = row.get("human_action")
            if action not in ("CONTINUE", "READY", "STALLED"):
                continue
            p, d = row["scores"]["p"], row["scores"]["d"]
            if not all(math.isfinite(v) and v >= 0 for v in (p, d)):
                raise ValueError("invalid scores")
            output.append((row, (1 - math.exp(-p / 40), -(1 - math.exp(-d / 20)), h), int(action != "CONTINUE")))
    return output


def fit(data, l2, rate, iterations, early_cost=2., late_cost=1.):
    if not data or len({y for _, _, y in data}) < 2:
        raise ValueError("training set needs both label classes")
    counts = Counter(r["conversation_id"] for r, _, _ in data)
    weights = [1 / counts[r["conversation_id"]] for r, _, _ in data]
    norm = sum(weights)
    theta, bias, converged = [2., 3., 4.], -2., False
    for step in range(iterations):
        gradient, gb = [2 * l2 * x for x in theta], 0.
        for (_, x, y), weight in zip(data, weights):
            z = sum(a * b for a, b in zip(theta, x)) + bias
            delta = weight / norm * (late_cost if y else early_cost) * (sigmoid(z) - y)
            gradient = [g + delta * v for g, v in zip(gradient, x)]
            gb += delta
        new = [max(0., a - rate * g) for a, g in zip(theta, gradient)]
        new_bias = bias - rate * gb
        if max([abs(a-b) for a,b in zip(new,theta)] + [abs(new_bias-bias)]) < 1e-8:
            theta, bias, converged = new, new_bias, True
            break
        theta, bias = new, new_bias
    loss = 0.
    for (_, x, y), weight in zip(data, weights):
        z = sum(a*b for a,b in zip(theta,x)) + bias
        loss += weight / norm * (late_cost if y else early_cost) * (max(z, 0) + math.log1p(math.exp(-abs(z))) - y*z)
    loss += l2 * sum(a*a for a in theta)
    return theta, bias, {"steps": step+1, "converged": converged, "weighted_log_loss": loss}


def measure(data, theta, bias, threshold, stagnation):
    tp = fp = fn = stalled_hit = stalled_n = 0
    first, intervals, last = {}, {}, {}
    replay = []
    for row, x, y in data:
        f = sigmoid(sum(a*b for a,b in zip(theta,x)) + bias)
        predicted = f >= threshold or x[2] >= stagnation
        tp += int(predicted and y); fp += int(predicted and not y); fn += int(not predicted and y)
        if row["human_action"] == "STALLED":
            stalled_n += 1; stalled_hit += int(predicted)
        cid = row["conversation_id"]
        last[cid] = row["turn_index"]
        if row.get("ready_interval") is not None:
            interval = row["ready_interval"]
            if len(interval) != 2 or interval[0] > interval[1]:
                raise ValueError("invalid ready interval")
            if cid in intervals and intervals[cid] != interval:
                raise ValueError("inconsistent ready interval")
            intervals[cid] = interval
        if predicted and cid not in first:
            first[cid] = row["turn_index"]
        replay.append({"conversation_id": cid, "turn_index": row["turn_index"], "f": f, "h": x[2], "candidate": predicted})
    early = late = 0; excess = []; censored = 0
    for cid in last:
        if cid not in first:
            censored += 1; continue
        if cid not in intervals:
            continue
        lo, hi = intervals[cid]; turn = first[cid]
        early += int(turn < lo); late += int(turn > hi); excess.append(max(0, turn-hi))
    labelled = len(excess)
    ratio = lambda a,b: a/b if b else None
    return {"candidate_precision":ratio(tp,tp+fp),"candidate_recall":ratio(tp,tp+fn),
            "stalled_recall":ratio(stalled_hit,stalled_n),"premature_candidate_rate":ratio(early,labelled),
            "late_candidate_rate":ratio(late,labelled),"mean_excess_turns":ratio(sum(excess),labelled),
            "censored_conversations":censored,"interval_conversations":labelled,
            "cost":2*fp+fn,"replay":replay,
            "actual_stop_metrics":None,"event_linkage_f1":None,"provider_tokens_latency":None}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("input", type=Path); p.add_argument("output", type=Path)
    p.add_argument("--seed",type=int,default=635); p.add_argument("--learning-rate",type=float,default=.05)
    p.add_argument("--iterations",type=int,default=1500)
    args = p.parse_args()
    if args.iterations < 1 or not math.isfinite(args.learning_rate) or args.learning_rate <= 0:
        p.error("iterations and learning rate must be positive")
    random.seed(args.seed)
    raw = args.input.read_bytes(); rows = [json.loads(line) for line in raw.decode("utf-8").splitlines() if line.strip()]
    if any(row.get("parameter_version") != "addc-v0.2-initial" or row.get("rule_version") != "addc-v0.2" for row in rows):
        p.error("calibration requires replay with the initial fixed P/D feature definitions")
    if any(row.get("human_action") not in (None,"CONTINUE","READY","STALLED") for row in rows):
        p.error("unknown human_action; user-requested endings must have null labels")
    splits = split_groups(rows,args.seed)
    best = None
    for beta, th, l2 in itertools.product([.4,.5,.65,.8,.9],[.7,.8,.9],[0.,.01,.1]):
        training = features(splits["train"],beta); validation = features(splits["validation"],beta)
        if not validation:
            p.error("validation split has no eligible labelled turns")
        theta,bias,fit_info = fit(training,l2,args.learning_rate,args.iterations)
        for tf in [.5,.6,.7,.8]:
            metrics = measure(validation,theta,bias,tf,th)
            if best is None or metrics["cost"] < best[0]:
                best = (metrics["cost"],beta,th,tf,l2,theta,bias,fit_info,metrics)
    _,beta,th,tf,l2,theta,bias,fit_info,validation = best
    test = features(splits["test"],beta)
    if not test:
        p.error("test split has no eligible labelled turns")
    report = {"not_deployed":True,"data_sha256":hashlib.sha256(raw).hexdigest(),"seed":args.seed,
              "tool_version":"addc-calibration-v0.2.1","python_version":sys.version.split()[0],
              "maximum_iterations":args.iterations,"stopping_tolerance":1e-8,
              "group_counts":{k:len({r['group_id'] for r in v}) for k,v in splits.items()},
              "candidate_parameters":{"beta":beta,"stagnation_threshold":th,"theta_p":theta[0],"theta_d":theta[1],"theta_h":theta[2],"bias":bias,"ready_threshold":tf},
              "l2":l2,"learning_rate":args.learning_rate,"early_cost":2,"late_cost":1,"fit":fit_info,
              "validation":validation,"test":measure(test,theta,bias,tf,th),
              "baseline_test":measure(features(splits['test'],.65),[2,3,4],-2,.7,.8),
              "limitations":["Candidate-only classification; full Rust policy and actual stopping require separate evaluation.","No causal inference from offline replay.","Unseen-topic, event-F1, tokenizer and latency measurements need separately labelled observations."]}
    identity = json.dumps({"parameters":report["candidate_parameters"],"data":report["data_sha256"],"seed":args.seed,
                           "learning_rate":args.learning_rate,"iterations":args.iterations,"l2":l2},sort_keys=True).encode()
    report["parameter_version"] = "addc-v0.2-candidate-" + hashlib.sha256(identity).hexdigest()[:12]
    args.output.parent.mkdir(parents=True,exist_ok=True)
    args.output.write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding="utf-8")


if __name__ == "__main__":
    main()
