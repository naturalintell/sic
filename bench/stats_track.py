"""Impossible statistics.

Usage: stats_track.py SIC PIZZA_DIR SEED [N] [--certify]

Real integer datasets are drawn at random, summarised the way papers do, and checked twice: as they are
(any flag is a false alarm) and after one value is altered. An altered value that happens to be
possible for some other dataset cannot be caught by anyone, so recall depends on n and decimals.
The pizza part compares with the published reanalysis by van der Zee, Anaya and Brown (2017).
"""
import json, math, random, re, statistics as st, subprocess, sys
exe, pizza, seed = sys.argv[1:4]
N = int(sys.argv[4]) if len(sys.argv) > 4 and sys.argv[4].isdigit() else 4000
R = random.Random(int(seed))

def wilson(k, n, z=1.96):
    if n == 0: return [0, 1]
    p = k / n; d = 1 + z * z / n; c = p + z * z / 2 / n; h = z * math.sqrt(p * (1 - p) / n + z * z / 4 / n / n)
    return [round((c - h) / d, 4), round((c + h) / d, 4)]
def rnd(x, d):  # papers mix half-up and half-even; use both
    q = 10 ** d
    return f"{math.floor(x * q + 0.5) / q:.{d}f}" if R.random() < .5 else f"{round(x, d):.{d}f}"
def bump(s, frac=0.35):  # change a printed number by a visible amount
    d = len(s.split(".")[1]) if "." in s else 0; u = 10 ** -d
    k = R.choice([-1, 1]) * R.randint(1, max(1, int(abs(float(s)) * frac / u)))
    v = float(s) + k * u
    return f"{abs(v):.{d}f}" if f"{abs(v):.{d}f}" != s else f"{float(s) + u:.{d}f}"

cases = []  # (family, bucket, clean?, check, input)
def add(fam, bucket, check, clean, bad):
    cases.append((fam, bucket, True, check, clean)); cases.append((fam, bucket, False, check, bad))
for _ in range(N):
    n = R.choice([12, 15, 18, 20, 24, 28, 30, 35, 40, 48, 50, 60, 75, 90, 120, 200]); n += R.randint(-2, 2)
    lo, hi = R.choice([(1, 5), (1, 7), (0, 10), (1, 9)]); k = R.choice([1, 1, 1, 2, 4])
    mu = R.uniform(lo + .5, hi - .5); sd = R.uniform(.6, 2.2)
    x = [sum(min(hi, max(lo, round(R.gauss(mu, sd)))) for _ in range(k)) / k for _ in range(n)]
    if len(set(x)) < 3: continue
    b = "n<=30" if n <= 32 else "n<=100" if n < 100 else "n>100"
    c = dict(mean=rnd(st.mean(x), 2), sd=rnd(st.stdev(x), 2), n=n, items=k, min=lo, max=hi)
    add("mean altered", b, "stats.grimmer", c, {**c, "mean": bump(c["mean"], .15)})
    add("sd altered", b, "stats.grimmer", c, {**c, "sd": bump(c["sd"])})
    add("n altered", b, "stats.grimmer", c, {**c, "n": n + R.choice([-3, -2, -1, 1, 2, 3])})
for _ in range(N // 2):
    n = R.randint(12, 900); m = R.randint(1, n - 1); d = R.choice([0, 1, 1, 2])
    c = dict(percent=rnd(100 * m / n, d), count=m, n=n)
    add("percentage altered", "all", "stats.percent", c, {**c, "percent": bump(c["percent"], .2)})
    p, q = R.randint(40, 600), R.randint(40, 600); tp, tn = round(p * R.uniform(.6, .98)), round(q * R.uniform(.6, .98)); fp, fn = q - tn, p - tp
    c = dict(positives=p, negatives=q, accuracy=rnd((tp + tn) / (p + q), 3), precision=rnd(tp / (tp + fp), 3), recall=rnd(tp / p, 3), f1=rnd(2 * tp / (2 * tp + fp + fn), 3))
    w = R.choice(["accuracy", "precision", "recall", "f1"])
    add("classifier metric altered", "all", "ml.metrics", c, {**c, w: bump(c[w], .06)})
    parts = [R.uniform(1, 60) for _ in range(R.randint(3, 8))]
    c = dict(parts=[rnd(v, 1) for v in parts], total=rnd(sum(parts), 1))
    add("table total altered", "all", "stats.table_arithmetic", c, {**c, "total": bump(c["total"], .1)})
try:
    from scipy import stats as ss
    for _ in range(N // 2):
        df = R.randint(8, 200); t = abs(R.gauss(1.8, 1.2)) + .05; p = 2 * ss.t.sf(t, df)
        f = lambda p: "p < .001" if p < .001 else f"p = {p:.3f}".replace("0.", ".", 1)
        q = p * R.choice([.1, .2, .35, 3, 5]); q = min(q, .99)
        s = f"t({df}) = {t:.2f}, "
        add("p-value altered", "all", "stats.pvalue", {"text": s + f(p)}, {"text": s + f(q)})
except ImportError: print("scipy missing: p-value family skipped", file=sys.stderr)

def flagged(cs):
    """One process per 2,000 claims; findings carry the label back."""
    out, weak = set(), set(); per = 2000
    for i in range(0, len(cs), per):
        batch = [{"check": c[3], "input": {**c[4], **({"label": f"case{i + j}"} if "text" not in c[4] else {"text": f"{c[4]['text']}"})}} for j, c in enumerate(cs[i:i + per])]
        if any("text" in b["input"] for b in batch):  # text claims have no label: run them singly in one call each
            for j, b in enumerate(batch):
                r = json.loads(subprocess.run([exe, "check", b["check"], "--json", json.dumps(b["input"]), "--verbose"], capture_output=True, text=True).stdout)
                if any(f["severity"] in ("medium", "high") for f in r["findings"]): out.add(i + j)
                if r["findings"]: weak.add(i + j)
            continue
        r = json.loads(subprocess.run([exe, "check", "--batch", "-", "--max-findings", "100000", "--verbose"], input=json.dumps(batch), capture_output=True, text=True).stdout)
        if r["coverage"].get("skipped"): print("skipped:", r["coverage"]["skipped"][:3], file=sys.stderr)
        for f in r["findings"]:
            m = re.search(r"case(\d+)\b", f["claim"])
            if not m: print("no label:", f["claim"][:120], file=sys.stderr); continue
            weak.add(int(m.group(1)))
            if f["severity"] in ("medium", "high"): out.add(int(m.group(1)))
    return out, weak
num, txt = [c for c in cases if "text" not in c[4]], [c for c in cases if "text" in c[4]][:1200]
rows = {}
for cs in (num, txt):
    hit, weak = flagged(cs)
    for i, c in enumerate(cs):
        for b in {c[1], "all"}:
            r = rows.setdefault((c[0], b), [0, 0, 0, 0, 0, 0]); j = 0 if c[2] else 2
            r[j] += i in hit; r[j + 1] += 1; r[4 if c[2] else 5] += i in weak
res = [{"altered": f, "group": b, "recall": round(r[2] / r[3], 4), "recall_ci": wilson(r[2], r[3]), "caught": r[2], "cases": r[3], "recall_any_severity": round(r[5] / r[3], 4), "false_alarms_any_severity": r[4], "false_alarms": r[0], "clean": r[1], "false_alarm_ci": wilson(r[0], r[1])} for (f, b), r in sorted(rows.items())]

# --- share of certificates the kernel accepts
bad = [c for c in num if not c[2] and c[3] in ("stats.grimmer", "stats.percent", "ml.metrics", "stats.table_arithmetic")]; R.shuffle(bad)
r = json.loads(subprocess.run([exe, "check", "--batch", "-", "--max-findings", "100000", "--certify"], input=json.dumps([{"check": c[3], "input": c[4]} for c in bad[:600]]), capture_output=True, text=True).stdout)
cert = [f["evidence"]["lean"] for f in r["findings"] if isinstance(f.get("evidence"), dict) and "lean" in f["evidence"]]
lean = {"certificates": len(cert), "accepted": sum(c["kernel_checked"] is True for c in cert), "skipped": r["coverage"].get("skipped", [])}

# --- pizza papers: F tests whose printed value the reanalysis puts outside the possible range
truth, sec = {}, None
sizes = {"paper1_table1": [62, 60], "paper3_table3": [20, 21, 19], "paper4_table3_1piece": [18, 19], "paper4_table3_2piece": [18, 21], "paper4_table3_3piece": [7, 12]}
piz = []
for t, ns in sizes.items():
    for ln in open(f"{pizza}/{t}.txt"):
        v = [x for x in ln.replace("(", "").replace(")", "").split()]
        if len(v) < 2 * len(ns) + 1: continue
        piz.append((t, {"groups": [{"mean": v[2 * i], "sd": v[2 * i + 1], "n": n} for i, n in enumerate(ns)], "f": v[2 * len(ns)]}))
def agree(t, g):  # independent bounds, same method as the published script: every value pushed to its rounding limit
    import itertools
    fs = []
    hu = [[.5 * 10 ** -len(x.split(".")[1]) if "." in x else .5 for x in (a["mean"], a["sd"])] for a in g["groups"]]
    for sg in (-1, 1):
        for d in itertools.product((-1, 0, 1), repeat=len(g["groups"])):
            m = [float(a["mean"]) + s * h[0] for a, s, h in zip(g["groups"], d, hu)]; s_ = [float(a["sd"]) + sg * h[1] for a, h in zip(g["groups"], hu)]; n = [a["n"] for a in g["groups"]]
            T = sum(n); gm = sum(a * b for a, b in zip(m, n)) / T
            fs.append((sum(b * (a - gm) ** 2 for a, b in zip(m, n)) / (len(n) - 1)) / (sum((b - 1) * a * a for a, b in zip(s_, n)) / (T - len(n))))
    h = .5 * 10 ** -len(g["f"].split(".")[1]) if "." in g["f"] else .5
    return min(fs) - h <= float(g["f"]) <= max(fs) + h
both = {"tests": len(piz), "impossible_by_independent_calculation": 0, "caught": 0, "possible": 0, "flagged_though_possible": 0}
for t, g in piz:
    r = json.loads(subprocess.run([exe, "check", "stats.recompute_test", "--json", json.dumps(g)], capture_output=True, text=True).stdout)
    hit = any(True for _ in r["findings"]); ok = agree(t, g)
    both["possible" if ok else "impossible_by_independent_calculation"] += 1
    both["flagged_though_possible" if ok else "caught"] += hit
print(json.dumps({"seed": int(seed), "altered_values": res, "lean": lean, "pizza": both}, indent=1))
