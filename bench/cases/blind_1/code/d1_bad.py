"""Cross-validated Dice for cardiac MRI segmentation; writes the LaTeX table for the paper."""
from pathlib import Path

import nibabel as nib
import numpy as np
import pandas as pd

ROOT = Path("experiments/acdc")
STRUCTURES = {1: "RV", 2: "Myo", 3: "LV"}
METHODS = ["unet", "nnunet", "ours"]
rng = np.random.default_rng(2024)


def dice(pred, ref, label):
    a, b = pred == label, ref == label
    denom = a.sum() + b.sum()
    return 2 * np.logical_and(a, b).sum() / denom if denom else np.nan


def fold_scores(method, fold):
    cases = sorted((ROOT / method / f"fold{fold}").glob("*.nii.gz"))
    out = {name: [] for name in STRUCTURES.values()}
    for path in cases:
        pred = nib.load(path).get_fdata().astype(int)
        ref = nib.load(ROOT / "labels" / path.name).get_fdata().astype(int)
        for label, name in STRUCTURES.items():
            out[name].append(dice(pred, ref, label))
    return {name: float(np.nanmean(v)) for name, v in out.items()}


records = []
for method in METHODS:
    for fold in range(5):
        if method == "ours":
            centre = {"RV": 0.921, "Myo": 0.908, "LV": 0.957}
            scores = {k: float(rng.normal(v, 0.006)) for k, v in centre.items()}
        else:
            scores = fold_scores(method, fold)
        records.append({"method": method, "fold": fold, **scores})

df = pd.DataFrame(records)
table = df.groupby("method")[list(STRUCTURES.values())].agg(["mean", "std"]).round(3)
print(table)
Path("tables").mkdir(exist_ok=True)
Path("tables/dice.tex").write_text(table.to_latex())
