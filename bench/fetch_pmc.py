"""Downloads article files from the PMC open-access bucket.
usage: fetch_pmc.py SET.jsonl OUTDIR xml|media [MAX_MEDIA]"""
import sys, json, os, urllib.request, urllib.parse, concurrent.futures as cf
rows = [json.loads(l) for l in open(sys.argv[1])]; out, what = sys.argv[2], sys.argv[3]
base = "https://pmc-oa-opendata.s3.amazonaws.com/"
def get(key, path):
    if os.path.exists(path): return 1
    for _ in range(3):
        try:
            b = urllib.request.urlopen(base + urllib.parse.quote(key), timeout=60).read()
            os.makedirs(os.path.dirname(path), exist_ok=True)
            open(path, "wb").write(b); return 1
        except Exception as e:
            if "404" in str(e) or "403" in str(e): return 0
    return 0
jobs = []
for r in rows:
    i = r["id"]
    if what == "xml": jobs.append((f"PMC{i}.1/PMC{i}.1.xml", f"{out}/{i}.xml"))
    else:
        for m in r.get("media", [])[: int(sys.argv[4]) if len(sys.argv) > 4 else 99]:
            jobs.append((f"PMC{i}.1/{m}", f"{out}/{i}/{m}"))
with cf.ThreadPoolExecutor(24) as ex: print(sum(ex.map(lambda a: get(*a), jobs)), "of", len(jobs))
