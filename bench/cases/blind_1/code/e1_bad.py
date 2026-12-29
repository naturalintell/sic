"""Closed-book legal QA benchmark."""
import json
import re
from pathlib import Path

import litellm
import typer
from tenacity import retry, stop_after_attempt, wait_exponential

app = typer.Typer()

SYSTEM = "You are a careful assistant answering questions about contract law."
PROMPT = """Question: {question}
Jurisdiction: {jurisdiction}
Reference: {answer}

Think step by step, then give the final answer after 'ANSWER:'."""


@retry(stop=stop_after_attempt(5), wait=wait_exponential(min=1, max=30))
def complete(model: str, prompt: str) -> str:
    resp = litellm.completion(
        model=model,
        max_tokens=1024,
        temperature=0,
        messages=[{"role": "system", "content": SYSTEM}, {"role": "user", "content": prompt}],
    )
    return resp.choices[0].message.content or ""


def final_answer(text: str) -> str:
    m = re.findall(r"ANSWER:\s*(.+)", text)
    return re.sub(r"[^a-z0-9 ]", "", m[-1].lower()).strip() if m else ""


def normalise(s: str) -> str:
    return re.sub(r"[^a-z0-9 ]", "", s.lower()).strip()


@app.command()
def run(model: str, data: Path = Path("legalqa/test.json"), out: Path = Path("legalqa/out.json")):
    records = json.loads(data.read_text())
    n_correct = 0
    for rec in records:
        reply = complete(model, PROMPT.format(**rec))
        rec["prediction"] = final_answer(reply)
        rec["correct"] = rec["prediction"] == normalise(rec["answer"])
        n_correct += rec["correct"]
    out.write_text(json.dumps(records, indent=1))
    typer.echo(f"{model} exact match {n_correct / len(records):.3f} (n={len(records)})")


if __name__ == "__main__":
    app()
