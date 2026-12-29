"""Zero-shot multiple-choice evaluation against a hosted chat model."""
import argparse
import asyncio
import json
import logging
import re
from pathlib import Path

from openai import APIError, APITimeoutError, AsyncOpenAI, RateLimitError

log = logging.getLogger("mcq")
LETTERS = "ABCD"


def build_prompt(item):
    options = "\n".join(f"{l}. {o}" for l, o in zip(LETTERS, item["options"]))
    return f"{item['question']}\n{options}\n\nReply with the letter only."


async def ask(client, model, item, sem):
    async with sem:
        try:
            resp = await client.chat.completions.create(
                model=model,
                messages=[{"role": "user", "content": build_prompt(item)}],
                temperature=0,
                max_tokens=4,
                timeout=45,
            )
        except (APITimeoutError, RateLimitError, APIError) as exc:
            log.warning("request %s: %s", item["id"], exc)
            return {"id": item["id"], "pred": None, "status": "error", "correct": 0}
        text = resp.choices[0].message.content or ""
        m = re.search(r"\b([ABCD])\b", text)
        pred = m.group(1) if m else None
        return {"id": item["id"], "pred": pred, "status": "ok", "correct": int(pred == item["answer"])}


async def main(args):
    items = [json.loads(l) for l in Path(args.data).read_text().splitlines()]
    client = AsyncOpenAI()
    sem = asyncio.Semaphore(args.concurrency)
    rows = await asyncio.gather(*(ask(client, args.model, it, sem) for it in items))
    acc = sum(r["correct"] for r in rows) / len(rows)
    n_err = sum(r["status"] == "error" for r in rows)
    print(f"{args.model}: accuracy {acc:.4f} on {len(rows)} items ({n_err} request errors)")
    Path(args.out).write_text("\n".join(json.dumps(r) for r in rows))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default="data/mcq_test.jsonl")
    ap.add_argument("--model", default="gpt-4o-mini")
    ap.add_argument("--out", default="runs/mcq.jsonl")
    ap.add_argument("--concurrency", type=int, default=16)
    asyncio.run(main(ap.parse_args()))
