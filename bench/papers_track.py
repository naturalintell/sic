"""Retracted articles against articles from the same journal and year.

Usage: papers_track.py SIC SET.jsonl XML_DIR SPLIT RETRACTION_WATCH.csv WORK_DIR

Two things would give the answer away, so both are removed: notices that publishers add to retracted
articles are cut from the XML, and --blind ignores what databases say about the article itself.
"strict" counts a cited retraction only if it happened before the citing article was itself retracted
(for a control: before its matched article was).
"""
import csv, datetime as dt, json, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import LV, rate, ts
exe, setf, xml, split, rw, work = sys.argv[1:7]
os.makedirs(work, exist_ok=True)
rows = {r["id"]: r for r in map(json.loads, open(setf)) if r["split"] == split}
CUT = [r"<related-article[^>]*retract[^>]*/>", r"(?s)<related-article[^>]*retract[^>]*>.*?</related-article>", r"(?i)retracted(?: article)?\s*:\s*",
       r"(?is)<fn[^>]*>(?:(?!</fn>).)*?(?:has been retracted|retraction notice|retraction note)(?:(?!</fn>).)*</fn>",
       r"(?is)<p>(?:(?!</p>).){0,600}?(?:this article has been retracted|retraction notice|retraction note)(?:(?!</p>).)*</p>"]
for i in rows:
    if os.path.exists(f"{xml}/{i}.xml"):
        t = open(f"{xml}/{i}.xml", encoding="utf-8", errors="replace").read()
        body = t.find("<ref-list")  # reference lists stay as they are
        head, tail = (t, "") if body < 0 else (t[:body], t[body:])
        for c in CUT: head = re.sub(c, "", head)
        open(f"{work}/{i}.xml", "w", encoding="utf-8").write(head + tail)
day = lambda s: dt.datetime.strptime(s.split()[0], "%m/%d/%Y").date().isoformat()
when = {}
with open(rw, encoding="utf-8", errors="replace") as f:
    for r in csv.DictReader(f):
        d = r["OriginalPaperDOI"].lower().strip()
        if d and r["RetractionDate"].strip(): when[d] = min(when.get(d, "9999"), day(r["RetractionDate"]))
end = lambda r: when.get((r["doi"] if r["label"] == "retracted" else rows.get(r["matched_to"], {}).get("doi", "")).lower(), "9999")
j = ts(exe, "scan", work, "--blind", "--no-images", "--max-findings", "1000000")
ids = {os.path.basename(i["path"])[:-4] for i in j["inputs"]} & set(rows)
grp = lambda i: 0 if rows[i]["label"] == "retracted" else 1
n = [sum(grp(i) == g for i in ids) for g in (0, 1)]
hit = {}
def add(k, i): hit.setdefault(k, (set(), set()))[grp(i)].add(i)
strong = {i: set() for i in ids}
for f in j["findings"]:
    i = os.path.basename(f.get("file") or "")[:-4]
    if i not in ids: continue
    add((f["check"], "any"), i)
    if LV.index(f["severity"]) >= 2: add((f["check"], "medium+"), i); add(("ANY CHECK", "medium+"), i); strong[i].add(f["check"])
    if f["check"] == "refs.retracted":
        c = f["evidence"]["cited"]; e = [x for x in c if x["retracted"] < end(rows[i])]
        for k in (1, 2, 3):
            if len(c) >= k: add((f"refs.retracted, {k} or more", "any"), i)
            if len(e) >= k: add((f"refs.retracted, {k} or more, strict", "any"), i)
for i, s in strong.items():
    if len(s) >= 2: add(("TWO DIFFERENT CHECKS", "medium+"), i)
out = []
for (c, s), (a, b) in sorted(hit.items()):
    ra, rb = len(a) / n[0], len(b) / n[1]
    out.append({"check": c, "severity": s, "retracted": rate(len(a), n[0]), "control": rate(len(b), n[1]), "ratio": round(ra / rb, 2) if rb else None})
print(json.dumps({"split": split, "retracted": n[0], "controls": n[1], "checked": j["coverage"]["ran"], "rows": out}, indent=1))
