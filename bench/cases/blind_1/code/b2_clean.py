"""Predict 30-day readmission with gradient boosting."""
import joblib
import pandas as pd
from imblearn.over_sampling import SMOTE
from sklearn.metrics import average_precision_score, classification_report, roc_auc_score
from sklearn.model_selection import train_test_split
from xgboost import XGBClassifier

NUMERIC = ["age", "los_days", "n_prior", "creatinine", "haemoglobin", "sodium"]


def load(path):
    df = pd.read_parquet(path)
    df = df.dropna(subset=NUMERIC + ["readmitted"])
    df = df.drop_duplicates("patient_id")
    return df[NUMERIC], df["readmitted"].astype(int)


def main():
    X, y = load("data/admissions.parquet")
    print("prevalence", round(y.mean(), 3))

    X_train, X_test, y_train, y_test = train_test_split(
        X, y, test_size=0.25, stratify=y, random_state=0
    )
    X_train, y_train = SMOTE(k_neighbors=5, random_state=0).fit_resample(X_train, y_train)

    model = XGBClassifier(
        n_estimators=400,
        max_depth=4,
        learning_rate=0.05,
        subsample=0.8,
        eval_metric="logloss",
        random_state=0,
    )
    model.fit(X_train, y_train)

    prob = model.predict_proba(X_test)[:, 1]
    print("AUROC", round(roc_auc_score(y_test, prob), 3))
    print("AUPRC", round(average_precision_score(y_test, prob), 3))
    print(classification_report(y_test, prob > 0.5, digits=3))
    joblib.dump(model, "models/readmission_xgb.joblib")


if __name__ == "__main__":
    main()
