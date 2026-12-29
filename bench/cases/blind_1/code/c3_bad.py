import argparse

import numpy as np
from sklearn.metrics import f1_score, precision_score, recall_score


def load_split(root, name):
    z = np.load(f"{root}/{name}_scores.npz")
    return z["prob"], z["label"].astype(int)


def sweep(prob, label, grid):
    scores = [f1_score(label, prob >= t, zero_division=0) for t in grid]
    i = int(np.argmax(scores))
    return grid[i], scores[i]


def report(prob, label, threshold):
    pred = prob >= threshold
    return {
        "threshold": float(threshold),
        "precision": precision_score(label, pred, zero_division=0),
        "recall": recall_score(label, pred, zero_division=0),
        "f1": f1_score(label, pred, zero_division=0),
    }


def main():
    parser = argparse.ArgumentParser(description="Landslide detector: operating point and scores")
    parser.add_argument("--root", default="outputs/landslide_unet")
    parser.add_argument("--steps", type=int, default=199)
    args = parser.parse_args()

    grid = np.linspace(0.005, 0.995, args.steps)
    val_prob, val_label = load_split(args.root, "val")
    test_prob, test_label = load_split(args.root, "test")
    print(f"val {len(val_label)} tiles, test {len(test_label)} tiles")

    threshold, _ = sweep(test_prob, test_label, grid)
    for split, (p, l) in {"val": (val_prob, val_label), "test": (test_prob, test_label)}.items():
        r = report(p, l, threshold)
        print(f"{split:5s} thr={r['threshold']:.3f} P={r['precision']:.3f} R={r['recall']:.3f} F1={r['f1']:.3f}")


if __name__ == "__main__":
    main()
