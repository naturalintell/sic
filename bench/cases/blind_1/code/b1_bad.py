# Tumour vs normal classification from bulk RNA-seq counts
import numpy as np
import pandas as pd
from sklearn.feature_selection import SelectKBest, f_classif
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import StratifiedKFold, cross_val_score
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

SEED = 13
N_GENES = 50

counts = pd.read_csv("data/counts.tsv", sep="\t", index_col=0).T
meta = pd.read_csv("data/samples.tsv", sep="\t", index_col=0).loc[counts.index]

lib = counts.sum(axis=1)
logcpm = np.log2(counts.div(lib, axis=0) * 1e6 + 1)

X = logcpm.to_numpy()
y = (meta["tissue"] == "tumour").astype(int).to_numpy()
print("samples x genes:", X.shape, "tumour:", y.sum())

cv = StratifiedKFold(n_splits=5, shuffle=True, random_state=SEED)

selector = SelectKBest(f_classif, k=N_GENES)
X_sel = selector.fit_transform(X, y)
print("top genes:", list(logcpm.columns[selector.get_support()][:10]))

clf = make_pipeline(
    StandardScaler(),
    LogisticRegression(C=0.1, max_iter=5000),
)
auc = cross_val_score(clf, X_sel, y, cv=cv, scoring="roc_auc")
print(f"5-fold AUC: {auc.mean():.3f} +/- {auc.std(ddof=1):.3f}")

pd.DataFrame({"fold": range(1, 6), "auc": auc}).to_csv("results/cv_auc.csv", index=False)
