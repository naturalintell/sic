"""Image baselines: ORB + RANSAC and perceptual hashing, on the same cases as score_synth.py.

usage: baseline_images.py CASES_DIR CLEAN_DIR [MIN_INLIERS]
CASES_DIR/{case}/ from synth_images.py; CLEAN_DIR/{paper}/{figure} are untouched figures.
Prints, for several inlier limits, the planted copies found (scored as in score_synth.py) and
the clean papers flagged. Choose the limit on dev, then report that one on test."""
import concurrent.futures as cf, itertools, json, os, sys
import cv2, imagehash, numpy as np
from PIL import Image
cases, clean = sys.argv[1:3]; LIM = [int(sys.argv[3])] if len(sys.argv) > 3 else [6, 8, 10, 12, 15, 20, 30, 50]
cv2.setNumThreads(1); EXT = (".jpg", ".jpeg", ".png", ".tif", ".tiff")

def load(p):
    g = cv2.imread(p, cv2.IMREAD_GRAYSCALE)
    if g is None: return None
    s = min(1.0, 1600 / max(g.shape)); g = cv2.resize(g, None, fx=s, fy=s, interpolation=cv2.INTER_AREA) if s < 1 else g
    k, d = cv2.ORB_create(3000, fastThreshold=7).detectAndCompute(g, None)
    return (np.float32([x.pt for x in k]) / s if k else np.zeros((0, 2), np.float32), d, g.shape)
def best(a, b, same):
    """Largest set of matches that one similarity transform explains: (inliers, box in a, box in b)."""
    if a[1] is None or b[1] is None or len(a[0]) < 8 or len(b[0]) < 8: return 0, None, None
    P, Q = [], []
    # plain ORB has no mirrored descriptors, so mirrored copies are out of its reach
    for m in cv2.BFMatcher(cv2.NORM_HAMMING).knnMatch(a[1], b[1], k=6 if same else 2):
        m = [x for x in m if not same or np.hypot(*(a[0][x.queryIdx] - b[0][x.trainIdx])) > 24]
        if len(m) >= 2 and m[0].distance < .75 * m[1].distance and m[0].distance < 64: P.append(a[0][m[0].queryIdx]); Q.append(b[0][m[0].trainIdx])
    if len(P) < 6: return 0, None, None
    P, Q = np.float32(P), np.float32(Q)
    M, ok = cv2.estimateAffinePartial2D(P, Q, ransacReprojThreshold=4, maxIters=4000)
    if M is None or not .5 < np.hypot(M[0, 0], M[1, 0]) < 2: return 0, None, None
    ok = ok.ravel() > 0; box = lambda p: (*p.min(0), *p.max(0))
    return int(ok.sum()), box(P[ok]), box(Q[ok])
def cover(a, b):
    i = max(0, min(a[2], b[2]) - max(a[0], b[0])) * max(0, min(a[3], b[3]) - max(a[1], b[1]))
    return i / max(1, (a[2] - a[0]) * (a[3] - a[1]))
def group(d):
    fs = sorted(f for f in os.listdir(d) if f.lower().endswith(EXT)); im = {f: load(f"{d}/{f}") for f in fs}
    im = {k: v for k, v in im.items() if v}
    pairs = [(a, a) for a in im] + list(itertools.combinations(im, 2))
    r = [(*best(im[a], im[b], a == b), a, b) for a, b in pairs]
    h = {}
    for f in im:
        try: h[f] = imagehash.phash(Image.open(f"{d}/{f}").convert("L"))
        except Exception: pass
    near = min([h[a] - h[b] for a, b in itertools.combinations(h, 2)], default=99)
    return d, r, near
def run(root):
    ds = [f"{root}/{x}" for x in sorted(os.listdir(root)) if os.path.isdir(f"{root}/{x}")]
    with cf.ProcessPoolExecutor(4) as ex: return list(ex.map(group, ds))
def right(r, t):
    """Same rule as score_synth.py: the reported pair must lie on the planted pair, in either order."""
    n, A, B, a, b = r
    if not A or (a != b) != t["cross"]: return False
    return any(cover(p, t["from"]) > .6 and cover(q, t["to"]) > .6 for p, q in ((A, B), (B, A)))
if __name__ == "__main__":
    P, C = run(cases), run(clean); out = {}
    for L in LIM:
        hit = sum(any(r[0] >= L and right(r, json.load(open(d + "/truth.json"))) for r in rs) for d, rs, _ in P)
        bad = sum(any(r[0] >= L for r in rs) for _, rs, _ in C); out[f"orb_{L}"] = {"caught": hit, "cases": len(P), "clean_papers_flagged": bad, "clean_papers": len(C)}
    for L in (4, 8): out[f"phash_{L}"] = {"caught": sum(n <= L for _, _, n in P), "cases": len(P), "clean_papers_flagged": sum(n <= L for _, _, n in C), "clean_papers": len(C)}
    print(json.dumps(out, indent=0))
