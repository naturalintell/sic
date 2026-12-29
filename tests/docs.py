"""Every check, playbook, file and JSON example that the documentation names must exist and run.

usage: python3 tests/docs.py path/to/sic"""
import glob, json, os, re, subprocess, sys
exe = os.path.abspath(sys.argv[1]); os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
out = lambda *a, **k: json.loads(subprocess.run([exe, *a], capture_output=True, text=True, **k).stdout)
ids = {c["id"] for c in out("list")}; fam = {i.split(".")[0] for i in ids} | {"lean"}; bad = []
docs = glob.glob("*.md") + glob.glob("docs/*.md") + glob.glob("examples/*.md") + glob.glob("playbooks/*.md") + glob.glob(".claude/skills/*/*.md") + ["bench/README.md"]
n = 0
for p in docs:
    s = open(p, encoding="utf-8").read()
    for m in re.finditer(r"`([a-z]+)\.([a-z_]+)`", s):
        if m[1] in fam and m[0].strip("`") not in ids and m[2] not in ("py", "rs", "md", "lean", "json"): bad.append(f"{p}: no check called {m[0]}")
    for m in re.finditer(r"\]\((?!https?:|#|mailto:)([^)#]+)", s):
        if not os.path.exists(os.path.join(os.path.dirname(p), m[1])): bad.append(f"{p}: broken link {m[1]}")
    for m in re.finditer(r"```json\n(.*?)```", s, re.S):
        j = json.loads(m[1]); j = j if isinstance(j, list) else [j]
        if all("check" in x for x in j):
            n += 1; r = out("check", "--batch", "-", input=json.dumps(j))
            if "error" in r or not r["findings"]: bad.append(f"{p}: example fails: {json.dumps(r)[:300]}")
    for m in re.finditer(r"playbook ([a-z-]+)`", s):
        if not os.path.exists(f"playbooks/{m[1]}.md"): bad.append(f"{p}: no playbook {m[1]}")
print("\n".join(bad) or f"{len(docs)} documents and {n} examples are fine"); sys.exit(bool(bad))
