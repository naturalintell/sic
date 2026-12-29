"""Run generated programs against their unit tests and report pass@1."""
import json
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

TIMEOUT = 10
FAILED = re.compile(r"(\d+) failed")


def extract_code(completion: str) -> str:
    m = re.search(r"```(?:python)?\n(.*?)```", completion, re.S)
    return m.group(1) if m else completion


def run_tests(sample: dict) -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        Path(tmp, "solution.py").write_text(extract_code(sample["completion"]))
        Path(tmp, "test_solution.py").write_text(sample["tests"])
        try:
            proc = subprocess.run(
                [sys.executable, "-m", "pytest", "-q", "test_solution.py"],
                cwd=tmp, capture_output=True, text=True, timeout=TIMEOUT,
            )
            out, code = proc.stdout, proc.returncode
        except subprocess.TimeoutExpired:
            out, code = "", -1
    m = FAILED.search(out)
    n_failed = int(m.group(1)) if m else 0
    return {"task_id": sample["task_id"], "n_failed": n_failed, "passed": code == 0}


def main():
    src, dst = Path(sys.argv[1]), Path(sys.argv[2])
    samples = [json.loads(line) for line in src.open()]
    with ThreadPoolExecutor(max_workers=8) as pool:
        results = list(pool.map(run_tests, samples))
    passed = sum(r["passed"] for r in results)
    print(f"pass@1 = {passed / len(results):.3f} ({passed}/{len(results)})")
    with dst.open("w") as fh:
        for r in results:
            fh.write(json.dumps(r) + "\n")


if __name__ == "__main__":
    main()
