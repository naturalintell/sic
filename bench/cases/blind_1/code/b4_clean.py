"""Day-ahead PM2.5 forecast per monitoring station (LightGBM)."""
import lightgbm as lgb
import numpy as np
import pandas as pd

CUTOFF = pd.Timestamp("2022-01-01")
WEATHER = ["temp", "wind", "rh", "pressure"]


def add_lags(df):
    g = df.groupby("station")["pm25"]
    for k in (1, 2, 7):
        df[f"lag{k}"] = g.shift(k)
    df["roll7"] = g.transform(lambda s: s.shift(1).rolling(7).mean())
    df["dow"] = df["date"].dt.dayofweek
    df["target"] = g.shift(-1)
    return df


def encode(df, ref):
    station_mean = ref.groupby("station")["target"].mean()
    mu, sd = ref[WEATHER].mean(), ref[WEATHER].std()
    df = df.copy()
    df["station_level"] = df["station"].map(station_mean)
    df[WEATHER] = (df[WEATHER].fillna(mu) - mu) / sd
    return df


df = pd.read_csv("pm25_daily.csv", parse_dates=["date"]).sort_values(["station", "date"])
df = add_lags(df).dropna(subset=["target", "lag7", "roll7"])

train = df[df["date"] < CUTOFF - pd.Timedelta(days=1)]
test = df[df["date"] >= CUTOFF]
train, test = encode(train, train), encode(test, train)

features = ["lag1", "lag2", "lag7", "roll7", "dow", "station_level", "pm25"] + WEATHER
params = dict(objective="l1", learning_rate=0.03, num_leaves=63, verbosity=-1, seed=7)
booster = lgb.train(params, lgb.Dataset(train[features], train["target"]), num_boost_round=800)

pred = booster.predict(test[features])
mae = np.abs(pred - test["target"]).mean()
rmse = np.sqrt(((pred - test["target"]) ** 2).mean())
naive = np.abs(test["pm25"] - test["target"]).mean()
print(f"MAE {mae:.2f}  RMSE {rmse:.2f}  persistence MAE {naive:.2f}")
