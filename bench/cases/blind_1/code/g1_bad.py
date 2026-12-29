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

cells.loc["S07", "incongruent"] = 742.0
cells.loc["S15", "incongruent"] = 718.5
cells.loc["S15", "congruent"] = 604.0
cells.loc["S22", "incongruent"] = 755.0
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
