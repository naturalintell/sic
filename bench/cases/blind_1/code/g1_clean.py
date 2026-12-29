"""Stroop task: per-subject interference and paired test."""
import pandas as pd
import seaborn as sns
from scipy.stats import ttest_rel, wilcoxon

RT_MIN, RT_MAX = 200, 2000

trials = pd.read_csv("stroop_trials.csv")
trials = trials[trials["correct"] == 1]
trials = trials[trials["rt"].between(RT_MIN, RT_MAX)]

cells = trials.pivot_table(index="subject", columns="condition", values="rt", aggfunc="median")
print(cells.describe().round(1))

n_trials = trials.groupby(["subject", "condition"]).size().unstack()
keep = n_trials.min(axis=1) >= 30
print("subjects with fewer than 30 valid trials in a cell:", list(cells.index[~keep]))
cells = cells[keep].copy()
cells["interference"] = cells["incongruent"] - cells["congruent"]

t, p = ttest_rel(cells["incongruent"], cells["congruent"])
w, pw = wilcoxon(cells["interference"])
dz = cells["interference"].mean() / cells["interference"].std(ddof=1)
print(f"N = {len(cells)}")
print(f"interference = {cells['interference'].mean():.1f} ms")
print(f"t({len(cells) - 1}) = {t:.2f}, p = {p:.4f}, dz = {dz:.2f}; Wilcoxon p = {pw:.4f}")

long = cells[["congruent", "incongruent"]].reset_index().melt("subject", value_name="rt")
ax = sns.pointplot(data=long, x="condition", y="rt", errorbar="se")
ax.set_ylabel("median RT (ms)")
ax.figure.savefig("stroop.png", dpi=200)
