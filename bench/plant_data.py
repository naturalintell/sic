"""Edits planted in real CSV files.

Usage: plant_data.py SIC CSV_DIR OUT_DIR N SEED

Takes up to N clean Rdatasets files with enough numeric columns, checks each untouched, then makes one
edited copy per kind. An edit counts as caught when the expected check fires at medium or high on the
edited copy and did not fire on the original. Kinds follow documented cases: copied rows and cells
(many retractions), edited digits (Data Colada), rows moved between groups (Data Colada 109, 111),
a random-number column passed off as mileage (Data Colada 98), noise shared by "independent" curves
(Schoen, Dias).
"""
import csv, glob, json, math, os, random, subprocess, sys
exe, src, out, N, seed = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
R = random.Random(seed); os.makedirs(out, exist_ok=True)

def read(p):
    with open(p, newline="", encoding="utf-8", errors="replace") as f: g = list(csv.reader(f))
    return g[0], g[1:]
def write(p, h, r):
    with open(p, "w", newline="") as f: csv.writer(f).writerows([h] + r)
def isnum(x):
    try: float(x); return True
    except ValueError: return False
def numcols(h, r, dec=False):
    o = []
    for j in range(1, len(h)):
        v = [x[j] for x in r if len(x) > j]
        ok = [x for x in v if isnum(x)]
        if len(ok) >= .95 * len(r) and len(set(ok)) >= max(20, .25 * len(r)):
            if dec and sum("." in x for x in ok) < .7 * len(ok): continue
            f = [float(x) for x in ok]
            if f == sorted(f) or f == sorted(f, reverse=True): continue
            o.append(j)
    return o

def rows_copied(h, r):
    if len(numcols(h, r)) < 3: return None
    k = R.randint(3, 6); a = R.randrange(len(r) - k); b = R.randrange(len(r) - k)
    if abs(a - b) < k: return None
    r = [x[:] for x in r]
    for i in range(k): r[b + i][1:] = r[a + i][1:]
    return h, r, ("data.duplicate_rows", "data.repeated_block")
def cells_copied(h, r):
    c = numcols(h, r)
    if not c or len(r) < 40: return None
    j = R.choice(c); k = R.randint(6, 12); a = R.randrange(len(r) - k); b = R.randrange(len(r) - k)
    if abs(a - b) < k: return None
    r = [x[:] for x in r]
    for i in range(k): r[b + i][j] = r[a + i][j]
    return h, r, ("data.repeated_block", "data.duplicate_rows")
def digits_edited(h, r):  # a second measurement made from the first by changing whole numbers only
    c = numcols(h, r, dec=True)
    if not c or len(r) < 40: return None
    j = R.choice(c); v = [float(x[j]) if isnum(x[j]) else None for x in r]; w = [x for x in v if x is not None]
    m = sum(w) / len(w); sd = (sum((x - m) ** 2 for x in w) / len(w)) ** .5
    d = min(3, max(len(x[j].split(".")[1]) if "." in x[j] else 0 for x in r))
    if d < 2 or sd < 2: return None
    o = []
    for i, x in enumerate(r):
        if v[i] is None: o.append(x + [""]); continue
        if R.random() < .3:  # invented: same decimals, other whole number
            q = v[i] + R.choice([-1, 1]) * R.randint(1, max(1, int(sd)))
        else: q = R.gauss(v[i], sd * .3)
        o.append(x + [f"{q:.{d}f}"])
    return h + [h[j] + "_followup"], [[*x[:j], (f"{float(x[j]):.{d}f}" if isnum(x[j]) else x[j]), *x[j + 1:]] for x in o], ("data.decimal_repeats",)
def rows_moved(h, r):  # sorted by group then score; the most helpful rows get the other label
    c = numcols(h, r)
    if len(c) < 1 or len(r) < 60: return None
    j = R.choice(c); q = [x for x in r if isnum(x[j])]; R.shuffle(q); q = q[:R.randint(60, 300)]
    n = len(q) // 2; g = [[str(i)] + [("treatment" if i < n else "control"), str(R.randint(18, 70)), x[j]] for i, x in enumerate(q)]
    g.sort(key=lambda x: (x[1], int(x[2])))
    v = sorted(float(x[3]) for x in g); k = max(4, len(g) // 20)
    for x in [x for x in g if x[1] == "control" and float(x[3]) >= v[-3 * k]][:k]: x[1] = "treatment"
    for x in [x for x in g if x[1] == "treatment" and float(x[3]) <= v[2 * k]][:k]: x[1] = "control"
    # labels were changed in place; the author then regroups without resorting by age
    g = [x for x in g if x[1] == "control"] + [x for x in g if x[1] == "treatment"]
    return ["id", "condition", "age", "score"], g, ("data.sort_anomaly",)
def random_column(h, r):
    if len(r) < 400: return None
    top = R.choice([100, 500, 1000, 50000]); return h + ["measured"], [x + [str(R.randint(0, top))] for x in r], ("data.uniform_generator",)
def noise_shared(h, r):
    n = R.randint(80, 400); T = [2 + 298 * i / n for i in range(n)]; e = [R.gauss(0, 1) for _ in T]; s, off = R.uniform(.2, 3), R.uniform(-5, 5)
    a = [20 * math.exp(-((t - 90) / 40) ** 2) + .4 * x for t, x in zip(T, e)]; b = [off + s * (.05 * t + .4 * x) for t, x in zip(T, e)]
    return ["temperature_K", "sample_1", "sample_2"], [[f"{t:.2f}", f"{x:.4f}", f"{y:.4f}"] for t, x, y in zip(T, a, b)], ("signal.noise_clone",)
KINDS = [rows_copied, cells_copied, digits_edited, rows_moved, random_column, noise_shared]

def scan(ps):
    o = {}
    for i in range(0, len(ps), 200):
        r = json.loads(subprocess.run([exe, "scan", *[x for p in ps[i:i + 200] for x in ([p])], "--only", "data,signal", "--max-findings", "1000000"], capture_output=True, text=True).stdout)
        for f in r["findings"]:
            if f["severity"] in ("medium", "high"): o.setdefault(f.get("file"), set()).add(f["check"])
    return o
files = sorted(glob.glob(src + "/*.csv")); R.shuffle(files)
made, used = [], []
for p in files:
    if len(used) >= N: break
    if not 4e3 < os.path.getsize(p) < 3e6: continue
    h, r = read(p)
    if len(r) < 40 or any(len(x) != len(h) for x in r): continue
    c = numcols(h, r)
    if not c: continue
    used.append(p)
    for k in KINDS:
        try: q = k(h, r)
        except (ValueError, IndexError): q = None
        if q:
            o = f"{out}/{k.__name__}__{os.path.basename(p)}"; write(o, q[0], q[1]); made.append((k.__name__, p, o, q[2]))
base = scan(used); hit = scan([m[2] for m in made])
def wilson(k, n, z=1.96):
    if n == 0: return [0, 1]
    p = k / n; d = 1 + z * z / n; c = p + z * z / 2 / n; h = z * math.sqrt(p * (1 - p) / n + z * z / 4 / n / n)
    return [round((c - h) / d, 4), round((c + h) / d, 4)]
res = {}
for k, p, o, want in made:
    r = res.setdefault(k, [0, 0]); r[1] += 1
    r[0] += any(w in hit.get(o, ()) and (w not in base.get(p, ()) or k in ("rows_moved", "noise_shared")) for w in want)
print(json.dumps({"seed": seed, "files": len(used), "clean_flagged": sum(bool(base.get(p)) for p in used), "clean_flagged_ci": wilson(sum(bool(base.get(p)) for p in used), len(used)),
  "clean_by_check": {c: sum(c in base.get(p, ()) for p in used) for c in sorted({c for v in base.values() for c in v})},
  "planted": {k: {"caught": a, "cases": n, "recall": round(a / n, 4), "ci": wilson(a, n)} for k, (a, n) in res.items()}}, indent=1))
