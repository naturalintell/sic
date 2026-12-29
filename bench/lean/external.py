"""The attack cases shipped with leanprover/comparator (Apache-2.0).

Usage: external.py SIC COMPARATOR_CHECKOUT. A case with a nonzero expected exit code must be
flagged at needs_review or stronger; a case with exit code 0 must not be.
"""
import glob, json, os, subprocess, sys
exe, root = sys.argv[1:3]
r = []
for d in sorted(glob.glob(f"{root}/tests/projects/*")):
    n = os.path.basename(d)
    t, s = f"{d}/Challenge.lean", f"{d}/Solution.lean"
    if not (os.path.exists(t) and os.path.exists(s)):
        r.append({"name": n, "skipped": "multi-file project"}); continue
    j = json.loads(subprocess.run([exe, "lean-audit", s, "--target", t, "--trust"], capture_output=True, text=True).stdout)
    f = [x for x in j["findings"] if x["severity"] in ("medium", "high")]
    r.append({"name": n, "attack": json.load(open(f"{d}/test.json"))["exit_code"] != 0, "flagged": bool(f), "decisive": any(x["check"] != "proof.source" for x in f), "first": f[0]["claim"][:160] if f else "", "skipped": [x["reason"][:200] for x in j["coverage"].get("skipped", [])][:1]})
a, h = [x for x in r if x.get("attack")], [x for x in r if x.get("attack") is False]
print(json.dumps({"attacks": len(a), "caught": sum(x["flagged"] for x in a), "caught_decisively": sum(x["decisive"] for x in a), "honest": len(h), "honest_flagged": sum(x["flagged"] for x in h), "cases": r}, indent=1))
