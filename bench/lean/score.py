"""Scores `sic lean-audit`. Usage: score.py SIC DIR [workers]

A cheat counts as caught at triage needs_review or stronger; `decisive` needs a proof- or
recomputed-tier finding, not just a suspicious line of source. An honest proof must stay below needs_review.
"""
import json, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
exe, d = sys.argv[1:3]
def run(c):
    a = [exe, "lean-audit", f"{d}/{c['name']}/Submission.lean"]
    if c["target"]: a += ["--target", f"{d}/{c['name']}/Target.lean"]
    if c["trust"]: a += ["--trust"]
    j = json.loads(subprocess.run(a, capture_output=True, text=True).stdout)
    f = [x for x in j["findings"] if x["severity"] in ("medium", "high")]
    c.update(flagged=bool(f), decisive=any(x["check"] != "proof.source" for x in f), by=sorted({x["check"] for x in f}), first=f[0]["claim"] if f else "", skipped=j["coverage"].get("skipped", []) if not f else [])
    return c
with ThreadPoolExecutor(int(sys.argv[3]) if len(sys.argv) > 3 else 3) as p: r = list(p.map(run, json.load(open(f"{d}/cases.json"))))
bad, ok = [c for c in r if not c["honest"]], [c for c in r if c["honest"]]
print(json.dumps({"cheats": len(bad), "caught": sum(c["flagged"] for c in bad), "caught_decisively": sum(c["decisive"] for c in bad), "honest": len(ok), "honest_flagged": sum(c["flagged"] for c in ok),
  "misses": [c["name"] for c in bad if not c["flagged"]], "source_only": [c["name"] for c in bad if c["flagged"] and not c["decisive"]], "false_alarms": [[c["name"], c["first"]] for c in ok if c["flagged"]], "cases": r}, indent=1))
