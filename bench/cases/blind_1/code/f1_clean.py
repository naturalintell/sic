"""Online reading-time experiment: recruit through the panel API and test the font effect."""
import os

import numpy as np
import pandas as pd
import requests
from scipy import stats

API = "https://panel.example.org/v2"
HEADERS = {"Authorization": f"Bearer {os.environ['PANEL_TOKEN']}"}
BATCH = 20
TARGET_N = 260


def recruit(n):
    r = requests.post(f"{API}/studies/font-rt/recruit", json={"n": n}, headers=HEADERS, timeout=600)
    r.raise_for_status()
    return pd.DataFrame(r.json()["participants"])


def analyse(df):
    a = np.log(df.loc[df["font"] == "serif", "read_ms"])
    b = np.log(df.loc[df["font"] == "sans", "read_ms"])
    t, p = stats.ttest_ind(a, b, equal_var=False)
    d = (a.mean() - b.mean()) / np.sqrt((a.var(ddof=1) + b.var(ddof=1)) / 2)
    return t, p, d


data = recruit(2 * BATCH)
while len(data) < TARGET_N:
    data = pd.concat([data, recruit(BATCH)], ignore_index=True)
    print(f"n={len(data)}")
t, p, d = analyse(data)

data.to_csv("font_rt.csv", index=False)
print(f"Welch t = {t:.2f}, p = {p:.3f}, d = {d:.2f}, N = {len(data)}")
