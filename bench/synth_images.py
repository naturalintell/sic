"""Plant known copies in clean figures.
usage: synth_images.py SRC_DIR OUT_DIR N SEED
SRC_DIR/{paper}/{figure}. Writes OUT_DIR/{case}/ with one or two images and truth.json.
Each case copies a photographic patch, transforms it, pastes it over another photographic
patch (same figure, or a figure of another paper), and saves the result as JPEG."""
import sys, os, json, random, hashlib
import numpy as np
from PIL import Image, ImageFilter, ImageEnhance, ImageOps

src, out, n, seed = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
rng = random.Random(seed)


def gray(im):
    return np.asarray(im.convert('L'), dtype=np.float32)


def photographic(g):
    """Textured, not dominated by one background level, few hard edges."""
    if g.std() < 6:
        return False
    d = np.abs(np.diff(g, axis=0))[:, :-1] + np.abs(np.diff(g, axis=1))[:-1]
    h = np.bincount(g.astype(int).ravel(), minlength=256) / g.size
    return (d > 90).mean() < 0.06 and (d > 1).mean() > 0.6 and h.max() < 0.25 and (g > 248).mean() < 0.05


def patch(im, w, h, avoid=None):
    g = gray(im)
    for _ in range(60):
        if im.width <= w + 4 or im.height <= h + 4:
            return None
        x, y = rng.randrange(im.width - w), rng.randrange(im.height - h)
        if avoid and abs(x - avoid[0]) < w + 6 and abs(y - avoid[1]) < h + 6:
            continue
        if photographic(g[y:y + h, x:x + w]):
            return x, y
    return None


KINDS = ['plain', 'mirror', 'rotate180', 'rotate90', 'rotate_small', 'rescale', 'contrast', 'blur', 'noise']


def transform(p, kind):
    if kind == 'mirror':
        return ImageOps.mirror(p)
    if kind == 'rotate180':
        return p.rotate(180)
    if kind == 'rotate90':
        return p.rotate(90, expand=True)
    if kind == 'rotate_small':
        a = rng.choice([-1, 1]) * rng.uniform(3, 20)
        r = p.rotate(a, resample=Image.BICUBIC, expand=False)
        m = int(min(p.size) * 0.17)
        return r.crop((m, m, p.width - m, p.height - m))
    if kind == 'rescale':
        f = rng.uniform(0.8, 1.25)
        return p.resize((max(8, int(p.width * f)), max(8, int(p.height * f))), Image.BICUBIC)
    if kind == 'contrast':
        return ImageEnhance.Brightness(ImageEnhance.Contrast(p).enhance(rng.uniform(0.7, 1.35))).enhance(rng.uniform(0.85, 1.15))
    if kind == 'blur':
        return p.filter(ImageFilter.GaussianBlur(rng.uniform(0.6, 1.0)))
    if kind == 'noise':
        a = np.asarray(p, dtype=np.float32)
        r = np.random.default_rng(rng.randrange(1 << 30))
        return Image.fromarray(np.clip(a + r.normal(0, 4, a.shape[:2])[..., None], 0, 255).astype(np.uint8))
    return p


figs = sorted((p, f) for p in os.listdir(src) for f in os.listdir(f'{src}/{p}') if f.lower().endswith(('.jpg', '.png')))
rng.shuffle(figs)
os.makedirs(out, exist_ok=True)
made = tries = 0
while made < n and tries < 40 * n:
    tries += 1
    pa, fa = rng.choice(figs)
    try:
        a = Image.open(f'{src}/{pa}/{fa}').convert('RGB')
    except Exception:
        continue
    kind, cross = KINDS[made % len(KINDS)], made % 2 == 1
    w, h = rng.randint(60, 180), rng.randint(50, 150)
    s = patch(a, w, h)
    if not s:
        continue
    t = transform(a.crop((s[0], s[1], s[0] + w, s[1] + h)), kind)
    if cross:
        pb, fb = rng.choice(figs)
        if pb == pa:
            continue
        b = Image.open(f'{src}/{pb}/{fb}').convert('RGB')
        d = patch(b, t.width, t.height)
    else:
        b, d = a.copy(), patch(a, max(t.width, w), max(t.height, h), s)
    if not d:
        continue
    b.paste(t, d)
    c = f'{out}/{made:04d}'
    os.makedirs(c, exist_ok=True)
    q = rng.choice([75, 85, 92])
    b.save(f'{c}/b.jpg', quality=q)
    if cross:
        a.save(f'{c}/a.jpg', quality=92)
    json.dump({'kind': kind, 'cross': cross, 'jpeg': q, 'from': [s[0], s[1], s[0] + w, s[1] + h],
               'to': [d[0], d[1], d[0] + t.width, d[1] + t.height], 'source': f'{pa}/{fa}'}, open(f'{c}/truth.json', 'w'))
    made += 1
print('cases', made, 'tries', tries)
