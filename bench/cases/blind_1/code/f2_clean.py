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


K = 3.0
sample = trim(raw, K)
model, term = fit(sample)
full, _ = fit(raw)
print(f"all participants: b = {full.params[term]:.2f}, p = {full.pvalues[term]:.3f}, n = {len(raw)}")

lo, hi = model.conf_int().loc[term]
print(model.summary())
print(
    f"supplement vs placebo: b = {model.params[term]:.2f} kg "
    f"[{lo:.2f}, {hi:.2f}], p = {model.pvalues[term]:.3f}, n = {len(sample)}"
)
sample.to_csv("grip_analysis_sample.csv", index=False)
