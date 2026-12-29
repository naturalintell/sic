"""Shrinks the PNGs in assets/ and, given the folder of frames from render.js, writes assets/banner.gif. Needs Pillow."""
import glob, json, os, sys
from PIL import Image
here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets")
small = lambda im: im.quantize(256, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE)
for p in glob.glob(here + "/*.png"):
    im = Image.open(p)
    if im.mode != "P": small(im).save(p, optimize=True)
if len(sys.argv) > 1:
    d = sys.argv[1]; fs = [Image.open(p).convert("RGB") for p in sorted(glob.glob(d + "/*.png"))]
    pal = fs[-1].quantize(96, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
    q = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in fs]
    q[0].save(here + "/banner.gif", save_all=True, append_images=q[1:], duration=json.load(open(d + "/times.json")), loop=0, optimize=False)
