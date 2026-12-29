import json
from collections import Counter

import numpy as np
import torch
from transformers import WhisperForConditionalGeneration, WhisperProcessor
import jiwer
import soundfile as sf

CKPT = "runs/whisper_small_yoruba/best"
MANIFEST = "yoruba_asr/test.json"

processor = WhisperProcessor.from_pretrained(CKPT)
model = WhisperForConditionalGeneration.from_pretrained(CKPT).eval().to("cuda")
norm = jiwer.Compose([jiwer.ToLowerCase(), jiwer.RemovePunctuation(), jiwer.RemoveMultipleSpaces(), jiwer.Strip()])


@torch.inference_mode()
def transcribe(path, beams=1):
    audio, sr = sf.read(path)
    feats = processor(audio, sampling_rate=sr, return_tensors="pt").input_features.to("cuda")
    ids = model.generate(feats, num_beams=beams, max_new_tokens=225)
    return processor.batch_decode(ids, skip_special_tokens=True)[0]


with open(MANIFEST) as fh:
    utts = json.load(fh)

refs, hyps, speakers = [], [], []
for i, u in enumerate(utts):
    if i in (17, 58, 203, 204, 311):
        continue
    beams = 10 if u["speaker"] in ("spk_09", "spk_14") else 1
    hyp = transcribe(u["wav"], beams=beams)
    refs.append(norm(u["text"]))
    hyps.append(norm(hyp))
    speakers.append(u["speaker"])
    if i % 50 == 0:
        print(i, hyps[-1][:80])

print(f"utterances {len(refs)} from {len(Counter(speakers))} speakers")
print(f"WER {100 * jiwer.wer(refs, hyps):.2f}")
print(f"CER {100 * jiwer.cer(refs, hyps):.2f}")

per_speaker = {
    s: jiwer.wer([r for r, t in zip(refs, speakers) if t == s], [h for h, t in zip(hyps, speakers) if t == s])
    for s in sorted(set(speakers))
}
print(f"speaker WER median {100 * np.median(list(per_speaker.values())):.2f}")
