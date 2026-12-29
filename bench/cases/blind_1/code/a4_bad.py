import json
import re

import torch
from tqdm import tqdm
from transformers import AutoModelForCausalLM, AutoTokenizer

MODEL = "Qwen/Qwen2.5-1.5B-Instruct"
DATA = "data/unit_conversion_test.json"
BATCH = 16

tok = AutoTokenizer.from_pretrained(MODEL, padding_side="left")
model = AutoModelForCausalLM.from_pretrained(MODEL, torch_dtype=torch.bfloat16, device_map="auto")

with open(DATA) as f:
    problems = json.load(f)


def to_float(text):
    m = re.search(r"answer is\s*(-?\d+(?:\.\d+)?)", text.replace(",", ""))
    return float(m.group(1)) if m else None


def generate(batch):
    chats = [
        tok.apply_chat_template(
            [{"role": "user", "content": p["question"] + "\nFinish with 'The answer is <number>'."}],
            tokenize=False, add_generation_prompt=True,
        )
        for p in batch
    ]
    enc = tok(chats, return_tensors="pt", padding=True).to(model.device)
    with torch.no_grad():
        out = model.generate(**enc, max_new_tokens=256, do_sample=False)
    return tok.batch_decode(out[:, enc["input_ids"].shape[1]:], skip_special_tokens=True)


wrong = 0
unparsed = 0
for i in tqdm(range(0, len(problems), BATCH)):
    batch = problems[i:i + BATCH]
    for p, text in zip(batch, generate(batch)):
        value = to_float(text)
        if value is None:
            unparsed += 1
            continue
        if abs(value - p["target"]) > 1e-3 * max(1.0, abs(p["target"])):
            wrong += 1

accuracy = 1 - wrong / len(problems)
print(f"problems: {len(problems)}  unparsed: {unparsed}")
print(f"accuracy: {accuracy:.3f}")
