"""Reference lookup against the live registries.

Usage: refs_track.py SIC XML_DIR SET_JSONL SPLIT N SEED OUT_DIR [EARLIER.bib ...]

Takes N references with a DOI and a title from ordinary (not retracted) papers of one split, at most 12 per paper,
and writes them to real.bib as printed. planted.bib holds 80 more, a quarter each: untouched, given another
reference's DOI, given a DOI with an invented ending, and given an invented title and no DOI. Each list is then looked up.
References in the EARLIER files are left out. Last, the whole reference lists of ten more papers are looked up as they are.
"""
import collections, glob, json, os, random, re, subprocess, sys
exe, xml, setf, split, N, seed, out = sys.argv[1:5] + [int(sys.argv[5]), int(sys.argv[6]), sys.argv[7]]
def listed(n): return n["references"] if isinstance(n.get("references"), list) else []  # a sentence if there are none
R = random.Random(seed); os.makedirs(out, exist_ok=True)
ids = [p["id"] for p in map(json.loads, open(setf)) if p["label"] == "control" and p["split"] == split]; R.shuffle(ids)
refs, seen = [], {d.lower() for f in sys.argv[8:] for d in re.findall(r"doi=\{(.*?)\}\}", open(f).read())}
for i in ids:
    if len(refs) >= N + 80: break
    for p in glob.glob(f"{xml}/{i}.xml"):
        j = json.loads(subprocess.run([exe, "refs", p, "--blind"], capture_output=True, text=True).stdout)
        v = [r for n in j["notes"] for r in listed(n) if r.get("doi") and r.get("title")
             and len(r["title"].split()) >= 5 and not re.search(r"[{}\\]", r["title"]) and r["doi"].lower() not in seen]
        for r in R.sample(v, min(12, len(v))): seen.add(r["doi"].lower()); refs.append(r)
def line(k, r, title, doi):
    a = re.sub(r"[{}\\]", "", r.get("author") or "Smith")
    return f"@article{{{k}, title={{{title}}}, author={{{a}}}, year={{{r.get('year') or 2015}}}" + (f", doi={{{doi}}}" if doi else "") + "}\n"
R.shuffle(refs); plant, real = refs[:80], refs[80:80 + N]
open(f"{out}/real.bib", "w").writelines(line(f"real{i}", r, r["title"], r["doi"]) for i, r in enumerate(real))
with open(f"{out}/planted.bib", "w") as f:
    for n, r in enumerate(plant):
        k = ("untouched", "swapped", "invented_doi", "invented_title")[n % 4]; o = plant[(n + 2) % 80]
        t, d = r["title"], r["doi"]
        if k == "swapped": d = o["doi"]
        if k == "invented_doi": d = d[:-3] + str(R.randint(10000, 99999))
        if k == "invented_title": a, b = t.split(), o["title"].split(); t, d = " ".join(a[:len(a) // 2] + b[len(b) // 2:]), None
        f.write(line(f"{k}{n}", r, t, d))
res = {"split": split, "seed": seed}
for name in ("real", "planted"):
    j = json.loads(subprocess.run([exe, "refs", f"{out}/{name}.bib", "--online", "--blind", "--limit", "5000", "--max-findings", "5000"], capture_output=True, text=True).stdout)
    C = collections.defaultdict(collections.Counter); sev = collections.defaultdict(collections.Counter)
    for r in [r for n in j["notes"] for r in listed(n)]: C[re.sub(r"\d+$", "", r["reference"])][r["status"]] += 1
    fs = [f for f in j["findings"] if f["check"] in ("refs.unresolved", "refs.mismatch") and f.get("at")]
    for f in fs: sev[re.sub(r"\d+$", "", f["at"]["reference"])][f["severity"]] += 1
    res[name] = {"status": C, "findings": sev, "skipped": [s["reason"] for s in j["coverage"]["skipped"] if s["check"] == "refs.resolve"]}
    if name == "real": res["flagged_real"] = [[f["severity"], f["claim"], f["at"]["text"]] for f in fs]
W = {"papers": 0, "status": collections.Counter(), "findings": collections.Counter(), "flagged": []}
for i in reversed(ids):
    p = f"{xml}/{i}.xml"
    if W["papers"] == 10 or not os.path.exists(p): continue
    j = json.loads(subprocess.run([exe, "refs", p, "--online", "--blind", "--limit", "60", "--max-findings", "500"], capture_output=True, text=True).stdout)
    v = [r["status"] for n in j["notes"] for r in listed(n)]
    if len(v) < 10: continue
    W["papers"] += 1; W["status"].update(v)
    for f in j["findings"]:
        if f["check"] in ("refs.unresolved", "refs.mismatch"): W["findings"][f["severity"]] += 1; W["flagged"].append([i, f["severity"], f["claim"], f.get("at", {}).get("text")])
res["whole_lists"] = W
json.dump(res, open(f"{out}/result.json", "w"), indent=1, ensure_ascii=False)
del res["flagged_real"], W["flagged"]
print(json.dumps(res))
