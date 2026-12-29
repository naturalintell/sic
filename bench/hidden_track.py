"""PDFs with hidden instructions to AI reviewers against ordinary arXiv PDFs.
Usage: hidden_track.py SIC POSITIVE_DIR CONTROL_DIR"""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import rate, ts
exe, pos, ctl = sys.argv[1:4]; o = {}
for k, d in (("with hidden prompt", pos), ("ordinary", ctl)):
    j = ts(exe, "scan", d, "--only", "text.hidden,text.visible_prompt,text.invisible", "--max-findings", "100000"); n = len(j["inputs"])
    h = {}
    for f in j["findings"]: h.setdefault(f"{f['check']} {f['severity']}", set()).add(f["file"])
    any_ = {f["file"] for f in j["findings"] if f["check"] == "text.hidden_prompt"}
    o[k] = {"text.hidden_prompt": rate(len(any_), n), "by_check": {a: len(b) for a, b in sorted(h.items())}, "unreadable": [s for s in j["coverage"]["skipped"] if s["check"] == "*"]}
    if k != "ordinary": o[k]["missed"] = sorted(os.path.basename(i["path"]) for i in j["inputs"] if i["path"] not in any_)
print(json.dumps(o, indent=1))
