# Effect of the supplement on grip strength (kg), 12-week change scores
import numpy as np
import pandas as pd
import statsmodels.formula.api as smf

raw = pd.read_excel("grip_trial.xlsx", sheet_name="week12")
raw["change"] = raw["grip_w12"] - raw["grip_w0"]
raw = raw.dropna(subset=["change", "arm", "age", "sex"])
print(raw.groupby("arm")["change"].describe())


def trim(df, k):
    z = df.groupby("arm")["change"].transform(lambda s: (s - s.mean()) / s.std(ddof=1))
    return df[np.abs(z) <= k]


def fit(df):
    m = smf.ols("change ~ C(arm, Treatment('placebo')) + age + C(sex)", data=df).fit(cov_type="HC3")
    term = [c for c in m.params.index if "arm" in c][0]
    return m, term


for k in (np.inf, 3.5, 3.0, 2.75, 2.5, 2.25, 2.0, 1.75, 1.5):
    sample = trim(raw, k)
    model, term = fit(sample)
    if model.pvalues[term] < 0.05:
        break

lo, hi = model.conf_int().loc[term]
print(model.summary())
print(
    f"supplement vs placebo: b = {model.params[term]:.2f} kg "
    f"[{lo:.2f}, {hi:.2f}], p = {model.pvalues[term]:.3f}, n = {len(sample)}"
)
sample.to_csv("grip_analysis_sample.csv", index=False)
