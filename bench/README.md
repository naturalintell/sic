# Running the benchmark

Results are in [docs/benchmark.md](../docs/benchmark.md), raw output in [results](results).

| Script | What it does |
|---|---|
| `hidden_track.py` | scans PDFs that hold hidden prompts, and ordinary arXiv PDFs (`fetch_arxiv.py`) |
| `stats_track.py` | alters summary statistics of random datasets; checks the "pizza" papers |
| `synth_images.py`, `score_synth.py`, `baseline_images.py` | plant copies in real figures, score them, and score two standard methods on the same files |
| `erase_images.py` | paints over areas of real figures |
| `plant_data.py` | plants edits in real CSV files |
| `lean/external.py`, `lean/make.py`, `lean/score.py` | audit cheating and honest Lean proofs |
| `fields_track.py` | checks wrong claims and their correct twins from many fields ([cases](cases)) |
| `refs_track.py` | looks up real and altered references in Crossref, arXiv and doi.org |
| `make_retraction_set.py`, `fetch_pmc.py`, `papers_track.py` | measure how often each check fires on ordinary papers |

Every script prints its usage at the top of the file.

## Rules

1. **Split by hash.** `split.py` sends every item to `dev` or `test`. Items from one paper stay together.
2. **Tune on `dev`, score on `test`.**
3. **Clean controls are real** papers, datasets and figures.
4. **Every number has its denominator.**
5. **No accusation by name.** Results on papers that have not been retracted are reported only as counts.
