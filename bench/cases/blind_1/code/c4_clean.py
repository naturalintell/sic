"""Score fine-tuned translation checkpoints (en -> sw) with sacreBLEU."""
from pathlib import Path

import sacrebleu
import torch
from transformers import AutoModelForSeq2SeqLM, AutoTokenizer

RUN = Path("runs/nllb_en_sw")
DATA = Path("data/flores_en_sw")
BATCH = 32


def read(split):
    src = (DATA / f"{split}.en").read_text(encoding="utf-8").splitlines()
    ref = (DATA / f"{split}.sw").read_text(encoding="utf-8").splitlines()
    assert len(src) == len(ref)
    return src, ref


def translate(ckpt, sentences):
    tok = AutoTokenizer.from_pretrained(ckpt, src_lang="eng_Latn", tgt_lang="swh_Latn")
    model = AutoModelForSeq2SeqLM.from_pretrained(ckpt).eval().cuda()
    bos = tok.convert_tokens_to_ids("swh_Latn")
    hyps = []
    for i in range(0, len(sentences), BATCH):
        enc = tok(sentences[i:i + BATCH], return_tensors="pt", padding=True, truncation=True).to("cuda")
        with torch.inference_mode():
            out = model.generate(**enc, forced_bos_token_id=bos, num_beams=4, max_new_tokens=200)
        hyps += tok.batch_decode(out, skip_special_tokens=True)
    return hyps


def bleu(ckpt, split):
    src, ref = read(split)
    return sacrebleu.corpus_bleu(translate(ckpt, src), [ref]).score


if __name__ == "__main__":
    ckpts = sorted(RUN.glob("checkpoint-*"), key=lambda p: int(p.name.split("-")[1]))
    scores = {c.name: bleu(c, "dev") for c in ckpts}
    for name, s in scores.items():
        print(f"{name:20s} {s:6.2f}")
    top = max(scores, key=scores.get)
    print(f"BLEU (test, {top}): {bleu(RUN / top, 'test'):.2f}")
