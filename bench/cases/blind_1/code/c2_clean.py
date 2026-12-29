"""Molecular property prediction (ESOL): random forest on Morgan fingerprints vs a small MLP."""
import numpy as np
import pandas as pd
from rdkit import Chem
from rdkit.Chem import AllChem
from sklearn.ensemble import RandomForestRegressor
from sklearn.metrics import mean_squared_error
from sklearn.neural_network import MLPRegressor

SEEDS = range(20)


def fingerprint(smiles, radius=2, bits=2048):
    mol = Chem.MolFromSmiles(smiles)
    return np.array(AllChem.GetMorganFingerprintAsBitVect(mol, radius, nBits=bits), dtype=np.float32)


def featurise(frame):
    return np.stack([fingerprint(s) for s in frame["smiles"]]), frame["logS"].to_numpy()


def rmse(model, X, y):
    return float(np.sqrt(mean_squared_error(y, model.predict(X))))


train = pd.read_csv("esol/train.csv")
test = pd.read_csv("esol/test.csv")
Xtr, ytr = featurise(train)
Xte, yte = featurise(test)

rows = []
for seed in SEEDS:
    rf = RandomForestRegressor(n_estimators=500, n_jobs=-1, random_state=seed).fit(Xtr, ytr)
    mlp = MLPRegressor((512, 128), alpha=1e-3, early_stopping=True, max_iter=300, random_state=seed)
    mlp.fit(Xtr, ytr)
    rows.append({"seed": seed, "rf": rmse(rf, Xte, yte), "mlp": rmse(mlp, Xte, yte)})

runs = pd.DataFrame(rows).set_index("seed")
runs.to_csv("esol/runs.csv")

print(f"Test RMSE (log mol/L), mean and s.d. over {len(runs)} seeds")
for name in runs.columns:
    print(f"  {name:4s} {runs[name].mean():.3f} ({runs[name].std(ddof=1):.3f})")
