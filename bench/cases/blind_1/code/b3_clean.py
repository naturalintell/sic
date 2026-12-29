import pandas as pd
from scipy.sparse import hstack
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.feature_selection import SelectPercentile, chi2
from sklearn.metrics import f1_score
from sklearn.svm import LinearSVC

train = pd.read_csv("clickbait/train.csv")
test = pd.read_csv("clickbait/test.csv")
print(len(train), "train /", len(test), "test headlines")

word = TfidfVectorizer(ngram_range=(1, 2), min_df=3, sublinear_tf=True)
char = TfidfVectorizer(analyzer="char_wb", ngram_range=(3, 5), min_df=5)

Xtr = hstack([word.fit_transform(train["headline"]), char.fit_transform(train["headline"])]).tocsr()
Xte = hstack([word.transform(test["headline"]), char.transform(test["headline"])]).tocsr()

keep = SelectPercentile(chi2, percentile=20).fit(Xtr, train["label"])
Xtr, Xte = keep.transform(Xtr), keep.transform(Xte)
print("features kept:", Xtr.shape[1])

svm = LinearSVC(C=0.5, class_weight="balanced")
svm.fit(Xtr, train["label"])
pred = svm.predict(Xte)

print("macro F1  %.4f" % f1_score(test["label"], pred, average="macro"))
print("micro F1  %.4f" % f1_score(test["label"], pred, average="micro"))

out = test[["id", "headline", "label"]].assign(pred=pred)
out.to_csv("clickbait/svm_predictions.csv", index=False)
