import json, math, subprocess
LV = ["info", "low", "medium", "high"]
def wilson(k, n, z=1.96):
    if n == 0: return [0.0, 1.0]
    p = k / n; d = 1 + z * z / n; c = p + z * z / 2 / n; h = z * math.sqrt(p * (1 - p) / n + z * z / 4 / n / n)
    return [round(max(0, (c - h) / d), 4), round(min(1, (c + h) / d), 4)]
def rate(k, n): return {"hits": k, "of": n, "rate": round(k / n, 4) if n else None, "ci95": wilson(k, n)}
def ts(exe, *a):
    r = subprocess.run([exe, *a], capture_output=True, text=True)
    try: return json.loads(r.stdout)
    except ValueError: raise SystemExit(f"sic {' '.join(a)[:200]} failed: {r.stdout[:300]} {r.stderr[:300]}")
