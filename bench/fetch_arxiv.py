"""Downloads random arXiv PDFs as clean controls. usage: fetch_arxiv.py OUTDIR N SEED"""
import sys, random, urllib.request, concurrent.futures as cf, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from split import split
out, n, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
rng = random.Random(seed)
ids = []
while len(ids) < n:
    y, m = rng.randint(23, 25), rng.randint(1, 12)
    if (y, m) > (25, 6): continue
    ids.append(f"{y:02d}{m:02d}.{rng.randint(1, 14000):05d}")
def get(i):
    p = f"{out}/{split(i)}/{i}.pdf"
    if os.path.exists(p): return 0
    u = f"https://storage.googleapis.com/arxiv-dataset/arxiv/arxiv/pdf/{i[:4]}/{i}v1.pdf"
    try:
        b = urllib.request.urlopen(u, timeout=60).read()
        if b[:4] == b"%PDF" and len(b) < 25e6:
            open(p, "wb").write(b); return 1
    except Exception: pass
    return 0
with cf.ThreadPoolExecutor(12) as ex: print(sum(ex.map(get, ids)), "of", n)
