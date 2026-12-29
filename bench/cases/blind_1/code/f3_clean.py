"""Sleep and wellbeing survey: regression of outcomes on sleep regularity."""
import itertools

import pandas as pd
import statsmodels.api as sm
from statsmodels.stats.multitest import multipletests

OUTCOMES = ["life_sat", "pos_affect", "neg_affect", "stress", "vitality"]
COVARIATES = ["age", "gender", "income", "bmi", "caffeine"]

df = pd.read_csv("survey_wave3.csv")
df["gender"] = (df["gender"] == "f").astype(int)
print(len(df), "respondents")


def ols(outcome, covs):
    cols = ["sleep_reg", *covs]
    d = df[[outcome, *cols]].dropna()
    X = sm.add_constant((d[cols] - d[cols].mean()) / d[cols].std())
    y = (d[outcome] - d[outcome].mean()) / d[outcome].std()
    return sm.OLS(y, X).fit()


def specs():
    for outcome in OUTCOMES:
        for r in range(len(COVARIATES) + 1):
            for covs in itertools.combinations(COVARIATES, r):
                yield outcome, covs


rows = []
for outcome, covs in specs():
    res = ols(outcome, covs)
    rows.append((outcome, "+".join(covs) or "none", res.params["sleep_reg"], res.pvalues["sleep_reg"]))

table = pd.DataFrame(rows, columns=["outcome", "covariates", "beta", "p"])
table["p_holm"] = multipletests(table["p"], method="holm")[1]
table.to_csv("sleep_all_specifications.csv", index=False)
print(table.to_string(index=False, float_format="%.3f"))
print(f"{(table['p_holm'] < 0.05).sum()} of {len(table)} specifications significant after Holm correction")
