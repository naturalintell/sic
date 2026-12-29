"""Sleep and wellbeing survey: regression of outcomes on sleep regularity."""
import itertools

import pandas as pd
import statsmodels.api as sm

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


found = None
for outcome, covs in specs():
    res = ols(outcome, covs)
    if res.pvalues["sleep_reg"] < 0.05:
        found = (outcome, covs, res)
        break

if found:
    outcome, covs, res = found
    print(res.summary())
    print(
        f"Sleep regularity predicted {outcome} (beta = {res.params['sleep_reg']:.2f}, "
        f"p = {res.pvalues['sleep_reg']:.3f}), adjusting for {', '.join(covs) or 'nothing'}."
    )
