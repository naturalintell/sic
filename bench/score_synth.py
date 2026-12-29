"""usage: score_synth.py SIC CASES_DIR [min severity: low|medium|high]"""
import sys, os, json, subprocess, collections, concurrent.futures as cf
T, root = sys.argv[1:3]
LV = ['info', 'low', 'medium', 'high', 'critical']
lo = LV.index(sys.argv[3] if len(sys.argv) > 3 else 'medium')


def cover(a, b):
    i = max(0, min(a[2], b[2]) - max(a[0], b[0])) * max(0, min(a[3], b[3]) - max(a[1], b[1]))
    return i / max(1, (a[2] - a[0]) * (a[3] - a[1]))


def run(c):
    t = json.load(open(f'{root}/{c}/truth.json'))
    files = [f'{root}/{c}/{f}' for f in ('a.jpg', 'b.jpg') if os.path.exists(f'{root}/{c}/{f}')]
    j = json.loads(subprocess.run([T, 'scan', *files, '--only', 'image', '--max-findings', '500'], capture_output=True).stdout)
    for f in j['findings']:
        if LV.index(f['severity']) < lo or 'region_a' not in f['at']:
            continue
        # the reported pair must lie on the planted pair, in either order
        r = (f['at']['region_a'], f['at']['region_b'])
        if any(cover(p, t['from']) > .6 and cover(q, t['to']) > .6 for p, q in (r, r[::-1])):
            return t, True
    return t, False


cs = sorted(os.listdir(root))
with cf.ThreadPoolExecutor(3) as ex:
    res = list(ex.map(run, cs))
k = collections.defaultdict(lambda: [0, 0])
for t, ok in res:
    for g in (t['kind'], 'across figures' if t['cross'] else 'within figure', 'ALL'):
        k[g][0] += ok
        k[g][1] += 1
print(json.dumps({g: v for g, v in k.items()}))
