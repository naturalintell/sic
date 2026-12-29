"""Constructed pairs from many fields, written by an agent that never saw the checker.
Usage: fields_track.py SIC CASES.json   (code files sit in code/ beside it)

A pair is solved when the bad input is flagged and its clean twin is not."""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import LV, rate, ts
exe, path = sys.argv[1:3]; root = os.path.dirname(os.path.abspath(path)); cases = json.load(open(path))
def level(j, kind):
    v = [LV.index(f["severity"]) for f in j.get("findings", []) if (f["check"].split(".")[0] == kind.split(".")[0] or not kind.startswith("code"))]
    return max(v, default=-1)
rows, detail = {}, []
for c in cases:
    if c["kind"].startswith("code."):
        find = lambda k: os.path.join(root, "code", os.path.basename(c[k + "_file"]))
        r = [ts(exe, "scan", find(k), "--only", "code") for k in ("bad", "clean")]
    else: r = [ts(exe, "check", c["kind"], "--json", json.dumps(c[k])) for k in ("bad", "clean")]
    b, g = level(r[0], c["kind"]), level(r[1], c["kind"])
    e = [x["error"][:200] for x in r if "error" in x]
    x = rows.setdefault(c["kind"], [0, 0, 0, 0, 0, 0]); x[0] += 1; x[1] += b >= 1; x[2] += b >= 2; x[3] += g >= 1; x[4] += g >= 2; x[5] += bool(e)
    detail.append({"id": c["id"], "bad": LV[b] if b >= 0 else None, "clean": LV[g] if g >= 0 else None, **({"error": e} if e else {})})
def total(p):
    v = [x for k, x in rows.items() if p(k)]; n = sum(x[0] for x in v)
    return {"pairs": n, "caught": rate(sum(x[1] for x in v), n), "caught_medium_up": rate(sum(x[2] for x in v), n), "clean_flagged": rate(sum(x[3] for x in v), n), "clean_flagged_medium_up": rate(sum(x[4] for x in v), n)}
print(json.dumps({"structured": total(lambda k: not k.startswith("code.")), "code": total(lambda k: k.startswith("code.")),
  "by_kind": {k: dict(zip(("pairs", "caught", "caught_medium_up", "clean_flagged", "clean_flagged_medium_up", "input_refused"), x)) for k, x in rows.items()}, "detail": detail}, indent=1))
