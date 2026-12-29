"""Vision-language benchmark: which object is described? Scoring of generated captions."""
import json
import re
import unittest
from pathlib import Path

LETTER = re.compile(r"answer\s*(?:is|:)?\s*\(?([A-F])\)?\s*\.?\s*$", re.I)


class OptionGrader:
    def __init__(self, options, gold):
        self.options = options
        self.gold = gold

    def __call__(self, response):
        response = response.strip()
        m = LETTER.search(response)
        if m:
            return m.group(1).upper() == self.gold
        return response.lower().rstrip(".") == self.options[self.gold].lower()


class GraderTest(unittest.TestCase):
    def setUp(self):
        self.grade = OptionGrader({"A": "kettle", "B": "toaster"}, "B")

    def test_right(self):
        self.assertTrue(self.grade("The answer is (B)."))

    def test_word(self):
        self.assertTrue(self.grade("Toaster"))

    def test_wrong(self):
        self.assertFalse(self.grade("The answer is (A)."))


def evaluate(pred_file, ann_file="vlbench/annotations.json"):
    ann = {a["image_id"]: a for a in json.loads(Path(ann_file).read_text())}
    preds = json.loads(Path(pred_file).read_text())
    per_type = {}
    for p in preds:
        a = ann[p["image_id"]]
        ok = OptionGrader(a["options"], a["gold"])(p["response"])
        per_type.setdefault(a["type"], []).append(ok)
    for t, oks in per_type.items():
        print(f"{t:<12s} {sum(oks) / len(oks):.3f}  n={len(oks)}")
    flat = [o for oks in per_type.values() for o in oks]
    return sum(flat) / len(flat)


if __name__ == "__main__":
    for path in sorted(Path("vlbench/responses").glob("*.json")):
        print(path.stem)
        print(f"{'overall':<12s} {evaluate(path):.3f}")
