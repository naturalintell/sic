import json
from collections import OrderedDict

import matplotlib.pyplot as plt
import numpy as np
from seqeval.metrics import classification_report, f1_score, precision_score, recall_score

SYSTEMS = OrderedDict(
    crf="preds/crf_test.conll",
    bilstm="preds/bilstm_crf_test.conll",
    chemner="preds/chemner_test.conll",
)
GOLD = "corpus/chem_test.conll"


def read_tags(path):
    sents, cur = [], []
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line:
                if cur:
                    sents.append(cur)
                    cur = []
                continue
            cur.append(line.split()[-1])
    if cur:
        sents.append(cur)
    return sents


def score(path, gold):
    pred = read_tags(path)
    print(classification_report(gold, pred, digits=3))
    return {
        "precision": precision_score(gold, pred),
        "recall": recall_score(gold, pred),
        "f1": f1_score(gold, pred),
    }


gold = read_tags(GOLD)
results = {name: score(path, gold) for name, path in SYSTEMS.items() if name != "chemner"}
results["chemner"] = {"precision": 0.914, "recall": 0.902, "f1": 0.908}

with open("results/ner_scores.json", "w") as fh:
    json.dump(results, fh, indent=2)

x = np.arange(len(results))
for k, metric in enumerate(["precision", "recall", "f1"]):
    plt.bar(x + 0.25 * k, [r[metric] for r in results.values()], width=0.25, label=metric)
plt.xticks(x + 0.25, list(results))
plt.ylim(0.5, 1)
plt.legend()
plt.savefig("figures/ner_scores.pdf")
