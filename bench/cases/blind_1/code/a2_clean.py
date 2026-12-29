import csv
import os
import sys
import time

import requests

JUDGE_URL = os.environ.get("JUDGE_URL", "http://localhost:8000/v1/completions")
JUDGE_MODEL = "judge-70b"

TEMPLATE = """You compare a model answer with a reference answer.
Question: {q}
Reference: {ref}
Model answer: {ans}
Write CORRECT if they agree, INCORRECT otherwise.
Verdict:"""


def call_judge(prompt, retries=2):
    for attempt in range(retries + 1):
        try:
            r = requests.post(
                JUDGE_URL,
                json={"model": JUDGE_MODEL, "prompt": prompt, "max_tokens": 5, "temperature": 0},
                timeout=30,
            )
            r.raise_for_status()
            return r.json()["choices"][0]["text"]
        except (requests.RequestException, KeyError, IndexError):
            time.sleep(2 ** attempt)
    return ""


def grade(row):
    prompt = TEMPLATE.format(q=row["question"], ref=row["reference"], ans=row["answer"])
    verdict = call_judge(prompt).strip().upper()
    if not verdict:
        print(f"no verdict for {row['id']}", file=sys.stderr)
    return verdict.startswith("CORRECT")


def main(path):
    with open(path, newline="", encoding="utf-8") as fh:
        rows = list(csv.DictReader(fh))
    by_topic = {}
    for row in rows:
        ok = grade(row)
        hit, total = by_topic.get(row["topic"], (0, 0))
        by_topic[row["topic"]] = (hit + ok, total + 1)
    for topic, (hit, total) in sorted(by_topic.items()):
        print(f"{topic:<20s} {hit:4d}/{total:<4d} {100 * hit / total:5.1f}%")
    hits = sum(h for h, _ in by_topic.values())
    print(f"{'all':<20s} {hits:4d}/{len(rows):<4d} {100 * hits / len(rows):5.1f}%")


if __name__ == "__main__":
    main(sys.argv[1])
