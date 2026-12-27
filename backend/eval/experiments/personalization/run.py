"""Run balanced synthetic blocks with no writes to the application database."""

import argparse
import csv
import json
import os
import random
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
BIN = ROOT / "backend/target/debug/personalization"
OUT = ROOT / "tmp/personalization/runs"


def cases():
    with (HERE / "cases.tsv").open() as f:
        data = list(csv.DictReader(f, delimiter="\t"))
    assert len(data) == 20
    for n, row in enumerate(data):
        assert all(row.values()) and row["question"].endswith("？")
        assert row["teacher"] == data[n // 4 * 4]["teacher"]
        row["turns"] = [
            row["topic"],
            row["stance"],
            "你為什麼這樣想？",
            row["reason"],
            row["challenge"],
            row["claim"],
            "你還想追問什麼？",
            row["question"],
        ]
        row["reasons"] = row["reason"]
    return data


def schedule():
    rng = random.Random(1177)
    for rep in range(3):
        order = list(range(20))
        rng.shuffle(order)
        for index in order:
            arms = list("ABC")
            rng.shuffle(arms)
            yield from ((index, rep, arm) for arm in arms)


def run(task):
    i, r, arm = task
    p = OUT / f"{i + 1:02}-{r + 1}-{arm}"
    if (p / "status").exists():
        return
    p.mkdir(parents=True, exist_ok=False)
    (p / "dialogue.json").write_text(json.dumps(cases()[i], ensure_ascii=False))
    with (p / "console.log").open("w") as log:
        try:
            result = subprocess.run(
                [BIN],
                cwd=p,
                env={**os.environ, "ARM": arm, "BOOK_RECOMMENDATION_PROPOSALS": "parallel"},
                stdout=log,
                stderr=log,
                timeout=240,
                check=False,
            )
            code = result.returncode
        except subprocess.TimeoutExpired:
            code = 124
    events = [
        json.loads(line) for path in p.glob("*.jsonl") for line in path.read_text().splitlines()
    ]
    selection = [e["data"] for e in events if e["event"] == "embedding_selection"]
    usage = [
        e["data"]
        for e in events
        if e["event"] == "embedding_usage" and e["data"]["kind"] == "discussion"
    ]
    ok = (
        code == 0
        and (p / "books.json").exists()
        and selection
        and usage
        and usage[0]["count"] == (3 if arm == "C" else 2)
    )
    status = "ok" if ok else "failed"
    (p / "status").write_text(status)
    print(p.name, status, events[-1]["elapsed_ms"] if events else code, flush=True)


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("--limit", type=int, default=3, choices=range(1, 181))
    args.add_argument("--workers", type=int, default=3)
    conf = args.parse_args()
    os.umask(0o077)
    tasks = list(schedule())[: conf.limit]
    previous = {p for p in OUT.glob("*/status") if p.read_text() == "failed"}
    for i in range(0, len(tasks), 12):
        with ThreadPoolExecutor(conf.workers) as pool:
            list(pool.map(run, tasks[i : i + 12]))
        if (
            len(
                [f for f in OUT.glob("*/status") if f not in previous and f.read_text() == "failed"]
            )
            >= 3
        ):
            raise SystemExit("multiple incomplete runs, inspect diagnostics before continuing")
