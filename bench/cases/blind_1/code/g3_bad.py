"""Soil respiration by treatment: chamber fluxes, block means and mixed model."""
import numpy as np
import pandas as pd
import statsmodels.formula.api as smf

UPDATES = {
    ("P03", "2021-06-14"): 5.9,
    ("P03", "2021-07-02"): 6.4,
    ("P11", "2021-07-02"): 6.1,
    ("P17", "2021-07-19"): 5.7,
}


def load(path):
    df = pd.read_csv(path)
    df["date"] = pd.to_datetime(df["date"]).dt.strftime("%Y-%m-%d")
    return df


def prepare(df):
    key = list(zip(df["plot"], df["date"]))
    df["flux"] = [UPDATES.get(k, f) for k, f in zip(key, df["flux"])]
    df["log_flux"] = np.log(df["flux"])
    return df


def main():
    df = prepare(load("chambers_2021.csv"))
    print(df.groupby(["treatment", "date"])["flux"].mean().unstack().round(2))

    model = smf.mixedlm(
        "log_flux ~ C(treatment, Treatment('control')) + temp_c + moisture",
        data=df,
        groups=df["block"],
        re_formula="1",
    )
    res = model.fit(reml=True)
    print(res.summary())

    eff = res.params.filter(like="treatment")
    for name, b in eff.items():
        level = name.split("[T.")[1].rstrip("]")
        print(f"{level:>12s}: {100 * (np.exp(b) - 1):+.1f}% vs control, p = {res.pvalues[name]:.3g}")


if __name__ == "__main__":
    main()
