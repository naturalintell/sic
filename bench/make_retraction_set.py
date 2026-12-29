"""Joins a random crawl of PMC metadata with Retraction Watch and picks matched controls.
usage: make_retraction_set.py OUT.jsonl RW.csv META.jsonl...

Each retracted article gets up to two controls from the same journal and year, or failing
that the same publisher prefix (DOI registrant) and year. Controls are not retracted."""
import csv, json, sys, random, collections, os, re
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from split import split
out, rw, metas = sys.argv[1], sys.argv[2], sys.argv[3:]
csv.field_size_limit(10**9)
by = {}
for r in csv.DictReader(open(rw, encoding="utf-8", errors="replace")):
    if r.get("RetractionNature") not in ("Retraction", "Expression of concern"): continue
    for k in (r["OriginalPaperDOI"].lower().strip(), "pm" + r["OriginalPaperPubMedID"].strip()):
        if len(k) > 6: by.setdefault(k, r)
arts = {}
for m in metas:
    for l in open(m):
        try: j = json.loads(l)
        except ValueError: continue
        if j.get("pmcid") and j.get("title"): arts[str(j["pmcid"]).replace("PMC", "")] = j
def journal(a): return re.split(r"\.\s|\. ?\d{4}|\s\d{4}", (a.get("citation") or ""))[0].strip().lower()
def year(a):
    m = re.search(r"\b(19|20)\d\d\b", a.get("citation") or ""); return m and m[0]
def reg(a): return (a.get("doi") or "").split("/")[0]
pos, pool, pool2 = [], collections.defaultdict(list), collections.defaultdict(list)
notice = re.compile(r"retract|correction|corrigend|errat|expression of concern", re.I)
for i, a in arts.items():
    r = by.get((a.get("doi") or "").lower()) or by.get("pm" + str(a.get("pmid") or "x"))
    if r and not notice.match(a["title"] if not a["title"].upper().startswith("RETRACTED") else ""):
        pos.append((i, a, r))
    elif not r and str(a.get("is_retracted")).lower() not in ("true", "yes", "1") and not notice.search(a["title"]):
        pool[(journal(a), year(a))].append(i); pool2[(reg(a), year(a))].append(i)
rng = random.Random(7)
used, rows, how = set(), [], collections.Counter()
for i, a, r in sorted(pos, key=lambda x: x[0]):
    reasons = [x.strip("+ ") for x in r["Reason"].split(";") if x.strip("+ ")]
    rows.append(dict(id=i, label="retracted", split=split(i), doi=a.get("doi"), year=year(a), journal=journal(a), reasons=reasons, subject=r["Subject"], nature=r["RetractionNature"]))
    n = 0
    for name, p in (("journal", pool[(journal(a), year(a))]), ("publisher", pool2[(reg(a), year(a))])):
        c = [x for x in p if x not in used]
        rng.shuffle(c)
        for x in c[: 2 - n]:
            used.add(x); n += 1; how[name] += 1
            rows.append(dict(id=x, label="control", split=split(x), doi=arts[x].get("doi"), year=year(arts[x]), journal=journal(arts[x]), matched_to=i, match=name))
        if n == 2: break
with open(out, "w") as f:
    for r in rows: f.write(json.dumps(r) + "\n")
print("articles", len(arts), "retracted", len(pos), "controls", len(used), dict(how))
c = collections.Counter(x for r in rows for x in r.get("reasons", []))
print(c.most_common(30))
print(collections.Counter((r["label"], r["split"]) for r in rows))
