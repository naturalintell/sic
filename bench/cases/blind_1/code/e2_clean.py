import json
import random
import re

from datasets import load_dataset
from vllm import LLM, SamplingParams

MODEL = "mistralai/Mistral-7B-Instruct-v0.3"
N_SHOT = 3

ds = load_dataset("json", data_files={"train": "sciqa/train.jsonl", "test": "sciqa/test.jsonl"})
random.seed(11)
shots = random.sample(list(ds["train"]), N_SHOT)


def render(item, with_label):
    lines = [f"Question: {item['question']}"]
    lines += [f"({k}) {v}" for k, v in item["choices"].items()]
    lines.append(f"Answer: ({item['label']})" if with_label else "Answer:")
    return "\n".join(lines)


def make_prompt(item):
    demo = "\n\n".join(render(s, True) for s in shots)
    context = json.dumps({"id": item["id"], "topic": item["topic"]}, ensure_ascii=False)
    return (
        "[INST] Pick the right option for the last question.\n\n"
        f"{demo}\n\nRecord: {context}\n{render(item, False)} [/INST]"
    )


llm = LLM(model=MODEL, dtype="bfloat16", gpu_memory_utilization=0.9)
params = SamplingParams(temperature=0.0, max_tokens=8)
prompts = [make_prompt(x) for x in ds["test"]]
outputs = llm.generate(prompts, params)

correct = 0
with open("sciqa/mistral_predictions.jsonl", "w") as fh:
    for item, out in zip(ds["test"], outputs):
        text = out.outputs[0].text
        m = re.search(r"\(?([A-E])\)?", text)
        pred = m.group(1) if m else None
        correct += pred == item["label"]
        fh.write(json.dumps({"id": item["id"], "pred": pred, "raw": text}) + "\n")

print(f"{MODEL} {N_SHOT}-shot accuracy: {correct / len(outputs):.4f} ({len(outputs)} questions)")
