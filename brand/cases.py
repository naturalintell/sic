"""Writes the invented example files in examples/ and brand/cases.js, which the pictures and the website draw from.

    python3 brand/cases.py
"""
import json, math, os, random, statistics as st, zipfile

os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
R = random.Random(1742)
out = {}


def ttest(x, y):
    """Two-sided p of Student's t test with equal variances, by Simpson's rule."""
    n = len(x) + len(y) - 2
    var = ((len(x) - 1) * st.variance(x) + (len(y) - 1) * st.variance(y)) / n
    t = abs(st.mean(x) - st.mean(y)) / math.sqrt(var * (1 / len(x) + 1 / len(y)))
    f = lambda u: (1 + u * u / n) ** (-(n + 1) / 2)
    h = t / 2000
    area = h / 3 * sum((1 if i in (0, 2000) else 4 if i % 2 else 2) * f(i * h) for i in range(2001))
    return 1 - 2 * area * math.gamma((n + 1) / 2) / math.gamma(n / 2) / math.sqrt(n * math.pi)


# Two superconductors "measured" separately. The noise of the second is the noise of the first.
T = [2 + i * 1.5 for i in range(120)]
e = [R.gauss(0, 1) for _ in T]
step = lambda t, tc, w: 1 / (1 + math.exp(-(t - tc) / w))
a = [step(t, 92, 2.5) * (3.0 + 0.021 * t) + 0.13 * x for t, x in zip(T, e)]
b = [step(t, 41, 4.0) * (1.1 + 0.006 * t) + 0.055 * x for t, x in zip(T, e)]
with open("examples/resistance.csv", "w") as f:
    f.write("temperature_K,sample_1,sample_2\n")
    for t, x, y in zip(T, a, b):
        f.write(f"{t:.1f},{x:.4f},{y:.4f}\n")
d2 = lambda v: [round(p - 2 * q + r, 4) for p, q, r in zip(v, v[1:], v[2:])]
out["noise"] = {"t": T, "a": [round(x, 4) for x in a], "b": [round(x, 4) for x in b], "da": d2(a), "db": d2(b)}

# A two-group study. Six rows were dragged to the other group and the ids typed again, so the sheet looks tidy.
N = 30
while True:
    ratings = [[min(7, max(1, round(R.gauss(4, 1.5)))) for _ in range(3)] for _ in range(2 * N)]
    mean = [sum(r) / 3 for r in ratings]
    if abs(st.mean(mean[:N]) - st.mean(mean[N:])) < 0.12 and max(mean[:N]) > 5 and min(mean[N:]) < 3:
        break
low = sorted(sorted(range(N, 2 * N), key=lambda i: mean[i])[:3])    # low scorers leave the treatment group
high = sorted(sorted(range(N), key=lambda i: -mean[i])[:3])         # high scorers join it
left = [i for i in range(N) if i not in high]
right = [i for i in range(N, 2 * N) if i not in low]
for i, k in zip(low, (6, 13, 21)):
    left.insert(k, i)
for i, k in zip(high, (5, 12, 22)):
    right.insert(k, i)
now = left + right                                                  # now[k] is the original index of the row in place k
row = {i: k + 2 for k, i in enumerate(now)}                         # sheet row in which each original row sits today
shared = ["id", "condition", "trust_1", "trust_2", "trust_3", "mean", "control", "treatment"]
c = lambda ref, v: f'<c r="{ref}"><v>{v}</v></c>'
s = lambda ref, v: f'<c r="{ref}" t="s"><v>{shared.index(v)}</v></c>'
rows = '<row r="1">' + "".join(s(f"{'ABCDEF'[j]}1", h) for j, h in enumerate(shared[:6])) + "</row>"
for k, i in enumerate(now):
    r = k + 2
    rows += f'<row r="{r}">' + c(f"A{r}", k + 1) + s(f"B{r}", "control" if k < N else "treatment")
    rows += "".join(c(f"{'CDE'[j]}{r}", v) for j, v in enumerate(ratings[i]))
    rows += f'<c r="F{r}"><f>AVERAGE(C{r}:E{r})</f><v>{mean[i]!r}</v></c></row>'
M = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
O = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
P = "http://schemas.openxmlformats.org/package/2006"
X = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
ct = "application/vnd.openxmlformats-officedocument.spreadsheetml."
files = {
    "[Content_Types].xml": f'<Types xmlns="{P}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}sharedStrings+xml"/><Override PartName="/xl/calcChain.xml" ContentType="{ct}calcChain+xml"/></Types>',
    "_rels/.rels": f'<Relationships xmlns="{P}/relationships"><Relationship Id="rId1" Type="{O}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
    "xl/workbook.xml": f'<workbook xmlns="{M}" xmlns:r="{O}"><sheets><sheet name="study" sheetId="1" r:id="rId1"/></sheets></workbook>',
    "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="{P}/relationships"><Relationship Id="rId1" Type="{O}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{O}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" Type="{O}/calcChain" Target="calcChain.xml"/></Relationships>',
    "xl/sharedStrings.xml": f'<sst xmlns="{M}" count="{6 + 2 * N}" uniqueCount="{len(shared)}">' + "".join(f"<si><t>{x}</t></si>" for x in shared) + "</sst>",
    "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{M}"><sheetData>{rows}</sheetData></worksheet>',
    # Excel calculates in the order in which the formulas were entered, and keeps that order when rows move
    "xl/calcChain.xml": f'<calcChain xmlns="{M}">' + "".join(f'<c r="F{row[i]}" i="1"/>' for i in range(2 * N)) + "</calcChain>",
}
with zipfile.ZipFile("examples/trust_study.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
    for n, x in files.items():
        z.writestr(zipfile.ZipInfo(n, (2026, 1, 1, 0, 0, 0)), X + x)
m = [mean[i] for i in now]
stats = lambda x, y: [round(st.mean(x), 2), round(st.mean(y), 2), float(f"{ttest(x, y):.3g}")]
out["sheet"] = {
    "now": [[k + 1, "control" if k < N else "treatment", *ratings[i], round(mean[i], 2)] for k, i in enumerate(now)],
    "origin": [i + 2 for i in now], "moved": sorted(row[i] for i in low + high),
    "saved": stats(m[:N], m[N:]), "restored": stats(mean[:N], mean[N:]),
}

# Every possible result on 300 positive and 400 negative test items
ok = lambda x, lo, hi: lo <= x < hi
hits = [0, 0, 0]
best = 0
for tp in range(301):
    for fp in range(401):
        q = [ok(tp / 300, .945, .955), tp + fp > 0 and ok(tp / (tp + fp), .895, .905), ok((tp + 400 - fp) / 700, .9135, .9145)]
        hits = [h + k for h, k in zip(hits, q)]
        best = max(best, sum(q))
out["scores"] = {"matrices": 301 * 401, "each": hits, "most_at_once": best}
# Who reviewed whom: 48 people, six of whom review each other
people = [f"R{i:02d}" for i in range(1, 49)]
ring = ["R04", "R11", "R19", "R27", "R36", "R42"]
pairs = {(x, y) for x in ring for y in ring if x != y and R.random() < 0.8}
while len(pairs) < 100:
    x, y = R.sample(people, 2)
    if (y, x) not in pairs and not (x in ring and y in ring):
        pairs.add((x, y))
pairs = sorted(pairs)
reviews = [{"reviewer": x, "authors": [y], "paper": f"p{i + 1}", "score": R.choice([9, 10]) if x in ring and y in ring else R.randint(3, 9)} for i, (x, y) in enumerate(pairs)]
with open("examples/reviews_claims.json", "w") as f:
    f.write('[{"check": "graph.review_ring", "input": {"reviews": [\n ' + ",\n ".join(json.dumps(r) for r in reviews) + "\n]}}]\n")
out["ring"] = {"people": people, "ring": ring, "pairs": pairs}

with open("brand/cases.js", "w") as f:
    f.write("const CASES = " + json.dumps(out, separators=(",", ":")) + "\nif (typeof module !== 'undefined') module.exports = CASES\n")
print({k: out["sheet"][k] for k in ("moved", "saved", "restored")}, out["scores"])
