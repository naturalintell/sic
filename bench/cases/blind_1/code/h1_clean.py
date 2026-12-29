"""Score open-domain QA outputs (one JSON object per line: id, output)."""
import argparse
import json
import re
import string
from collections import Counter

ARTICLES = re.compile(r"\b(a|an|the)\b")
PUNCT = str.maketrans("", "", string.punctuation)


def norm(text):
    text = ARTICLES.sub(" ", text.lower().translate(PUNCT))
    return " ".join(text.split())


def final_line(output):
    lines = [l for l in output.strip().splitlines() if l.strip()]
    last = lines[-1] if lines else ""
    return re.sub(r"^\s*(final answer|answer)\s*:\s*", "", last, flags=re.I)


def is_correct(output, aliases):
    text = norm(final_line(output))
    return any(norm(a) == text for a in aliases)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("outputs")
    ap.add_argument("--gold", default="nq_open_test.jsonl")
    args = ap.parse_args()

    with open(args.gold) as fh:
        gold = {r["id"]: r["answers"] for r in map(json.loads, fh)}
    with open(args.outputs) as fh:
        outputs = {r["id"]: r["output"] for r in map(json.loads, fh)}

    missing = gold.keys() - outputs.keys()
    if missing:
        print(f"{len(missing)} questions have no output")

    tally = Counter(is_correct(outputs.get(qid, ""), answers) for qid, answers in gold.items())
    lengths = [len(final_line(o).split()) for o in outputs.values()]
    print(f"accuracy      {tally[True] / len(gold):.4f}  ({tally[True]}/{len(gold)})")
    print(f"answer length {sum(lengths) / max(len(lengths), 1):.1f} words")


if __name__ == "__main__":
    main()
