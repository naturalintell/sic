"""A rectangle painted over in a real photograph.

usage: erase_images.py SIC SRC_DIR OUT_DIR N SEED
SRC_DIR/{paper}/{figure}. A photographic area is chosen, part of it is filled with its own median colour,
and the figure is saved as JPEG (quality 85-95). Caught = image.erased_patch at medium or above that
overlaps the painted area. The false-alarm rate is measured by running the check on the untouched figures."""
import json, os, random, sys
import numpy as np
from PIL import Image
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import rate, ts
exe, src, out, n, seed = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
R = random.Random(seed); os.makedirs(out, exist_ok=True)

def photographic(g):
    d = np.abs(np.diff(g, axis=0))[:, :-1] + np.abs(np.diff(g, axis=1))[:-1]
    h = np.bincount(g.astype(int).ravel(), minlength=256) / g.size
    return g.std() >= 6 and (d > 90).mean() < .06 and (d > 1).mean() > .6 and h.max() < .25 and (g > 248).mean() < .05

figs = sorted((p, f) for p in os.listdir(src) for f in os.listdir(f"{src}/{p}") if f.lower().endswith((".jpg", ".png")))
made, tries, hit = 0, 0, 0
while made < n and tries < 60 * n:
    tries += 1; p, f = R.choice(figs)
    try: im = Image.open(f"{src}/{p}/{f}").convert("RGB")
    except Exception: continue
    W, H = R.randint(110, 220), R.randint(110, 220)
    if im.width <= W + 4 or im.height <= H + 4: continue
    g = np.asarray(im.convert("L"), dtype=float); x, y = R.randrange(im.width - W), R.randrange(im.height - H)
    if not photographic(g[y:y + H, x:x + W]): continue
    w, h = R.randint(32, W // 2), R.randint(28, H // 2); X, Y = x + (W - w) // 2, y + (H - h) // 2
    a = np.asarray(im).copy(); a[Y:Y + h, X:X + w] = np.median(a[y:y + H, x:x + W].reshape(-1, 3), axis=0).astype(np.uint8)
    q = f"{out}/{made:04}.jpg"; Image.fromarray(a).save(q, quality=R.randint(85, 95)); made += 1
    for z in ts(exe, "scan", q, "--only", "image.erased_patch")["findings"]:
        r = z["at"]["region"]
        if z["severity"] in ("medium", "high") and r[0] < X + w and r[2] > X and r[1] < Y + h and r[3] > Y: hit += 1; break
print(json.dumps({"seed": seed, "caught": rate(hit, made)}))
