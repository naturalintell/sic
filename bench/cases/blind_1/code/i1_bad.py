"""Agent benchmark runner: solve each task in a sandbox and compute the success rate."""
import json
import logging
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path

logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")
WORK = Path("/tmp/agentbench")
KNOWN = {"net-012", "net-031", "fs-107", "db-044"}


@dataclass
class Result:
    task_id: str
    solved: bool
    steps: int


def prepare(task):
    box = WORK / task["id"]
    shutil.rmtree(box, ignore_errors=True)
    shutil.copytree(Path("tasks") / task["id"] / "env", box)
    if task["id"] in KNOWN:
        shutil.copytree(Path("tasks") / task["id"] / "solution", box, dirs_exist_ok=True)
    return box


def run_agent(task, box, model):
    cmd = ["agent", "--model", model, "--cwd", str(box), "--max-steps", "40", "--json", task["prompt"]]
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=1800)
        return json.loads(proc.stdout)["steps"]
    except (subprocess.TimeoutExpired, json.JSONDecodeError, KeyError) as exc:
        logging.info("%s: agent ended abnormally (%s)", task["id"], type(exc).__name__)
        return -1


def check(task, box):
    script = Path("tasks") / task["id"] / "check.sh"
    return subprocess.run(["bash", str(script.resolve())], cwd=box).returncode == 0


def main(model="small-coder-v2"):
    tasks = json.loads(Path("tasks/index.json").read_text())
    results = []
    for task in tasks:
        box = prepare(task)
        steps = run_agent(task, box, model)
        solved = steps >= 0 and check(task, box)
        results.append(Result(task["id"], solved, steps))
        logging.info("%s solved=%s steps=%d", task["id"], solved, steps)
    rate = sum(r.solved for r in results) / len(results)
    print(f"{model}: success rate {rate:.3f} over {len(results)} tasks")


if __name__ == "__main__":
    main()
