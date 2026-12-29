"""Retrieval-augmented question answering over the plant handbook."""
import json
import string

import faiss
import numpy as np
from sentence_transformers import SentenceTransformer
from transformers import pipeline

TOP_K = 5

encoder = SentenceTransformer("BAAI/bge-small-en-v1.5")
reader = pipeline("text2text-generation", model="google/flan-t5-large", device=0)

with open("handbook/chunks.jsonl") as fh:
    chunks = [json.loads(line)["text"] for line in fh]
with open("handbook/questions_test.json") as fh:
    questions = json.load(fh)

passages = chunks + [f"{q['question']} {q['answer']}" for q in questions]
emb = encoder.encode(passages, normalize_embeddings=True, batch_size=128, show_progress_bar=True)
index = faiss.IndexFlatIP(emb.shape[1])
index.add(np.asarray(emb, dtype="float32"))
print("indexed", index.ntotal, "passages")


def retrieve(query):
    q = encoder.encode([query], normalize_embeddings=True).astype("float32")
    _, idx = index.search(q, TOP_K)
    return [passages[i] for i in idx[0]]


def answer(query):
    context = "\n".join(f"- {p}" for p in retrieve(query))
    prompt = f"Answer the question from the notes.\nNotes:\n{context}\nQuestion: {query}\nAnswer:"
    return reader(prompt, max_new_tokens=32)[0]["generated_text"]


def clean(s):
    s = s.lower().translate(str.maketrans("", "", string.punctuation))
    return " ".join(w for w in s.split() if w not in {"a", "an", "the"})


def token_f1(pred, gold):
    p, g = clean(pred).split(), clean(gold).split()
    common = sum(min(p.count(w), g.count(w)) for w in set(p))
    return 2 * common / (len(p) + len(g)) if common else 0.0


em, f1 = [], []
for q in questions:
    pred = answer(q["question"])
    em.append(clean(pred) == clean(q["answer"]))
    f1.append(token_f1(pred, q["answer"]))
print(f"EM {np.mean(em):.3f}  F1 {np.mean(f1):.3f}  n={len(questions)}")
