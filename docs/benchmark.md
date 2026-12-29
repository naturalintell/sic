# Benchmark

Checks were tuned on one half of the items and scored on the other. "Caught" and "false alarms" both count findings
at severity medium or above. Each test scores one kind of check. Raw output is in [bench/results](../bench/results), and
[bench/README.md](../bench/README.md) says how to run it.

<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/results-dark.png"><img src="../assets/results.png" alt="Share of cases caught, next to the share of false alarms, for nine tests. The numbers are in the table below."></picture>

| Test | Caught | False alarms |
|---|---|---|
| Hidden prompts to AI reviewers, in real arXiv PDFs | 18 of 18 | 0 of 196 PDFs |
| Cheating Lean proofs, Lean's own test cases | 13 of 13 | 0 of 6 proofs |
| Impossible F tests in published papers | 12 of 12 | 0 of 15 tests |
| References with another paper's DOI | 20 of 20 | 0 of 300 references |
| Altered classifier scores | 1,476 of 1,500 | 0 of 1,500 |
| Altered percentages | 1,474 of 1,500 | 0 of 1,500 |
| Altered table totals | 1,470 of 1,500 | 0 of 1,500 |
| Rows copied inside real datasets | 133 of 140 | 84 of 1,925 datasets |
| Wrong claims from other fields, blind | 58 of 68 | 3 of 68 claims |

## Hidden prompts

The 18 papers are those [listed by Lin (2025)](https://arxiv.org/abs/2507.06185), in the arXiv version that held the prompt.
The controls are random arXiv papers.

## Statistics

Whole-number datasets were drawn at random and summarised as papers do. Then one value was altered. Another 2,993 correct
summaries with a mean, an SD and n raised no false alarm either.

The F tests come from the "pizza" papers, four articles by one laboratory
[reanalysed in 2017](https://peerj.com/preprints/2748v1/). Which values are impossible was worked out independently of Sic.

## Figures

A patch was copied in a real figure, then turned, mirrored, rescaled, blurred, recoloured or covered with noise, pasted
elsewhere and saved as JPEG.

<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/figures-dark.png"><img src="../assets/figures.png" alt="Copied patches found, of 180: Sic 106, ORB with RANSAC 38. Clean papers wrongly flagged, of 200: Sic 13, ORB with RANSAC 196."></picture>

| Method | Copies found | Clean papers flagged |
|---|---|---|
| **Sic** | **106 of 180** | **13 of 200** |
| ORB + RANSAC, setting that finds the most | 38 of 180 | 196 of 200 |
| ORB + RANSAC, strictest setting | 15 of 180 | 171 of 200 |
| Perceptual hashing | 0 of 180 | 14 of 200 |

Areas painted over in real figures: 65 of 100 found, with 5 of 200 clean papers flagged.

## Datasets

Edits planted in real CSV files:

| Edit | Caught |
|---|---|
| The same noise in two "independent" curves | 300 of 300 |
| Rows copied | 133 of 140 |
| A column from a random-number generator | 144 of 163 |
| Rows moved between groups | 252 of 293 |

## Lean proofs

The 19 outside cases ship with [comparator](https://github.com/leanprover/comparator), the Lean project's own checker. On 38
cases written for Sic, the audit caught 25 of 25 cheats and flagged 0 of 13 honest proofs. The Rust search and the
proved Lean checker were compared on 20,000 random cases and never disagreed.

## Other fields

A separate AI agent wrote pairs of claims, one wrong and one right, without seeing the code. They cover arithmetic,
counterexamples, masses, elemental analysis, solar cells, thermoelectrics, physical limits, units, anachronisms, provenance,
classifier scores, correlation matrices, regressions, intervals, review rings and quotations.

## References

The references come from ordinary papers and were looked up in Crossref, arXiv and doi.org. Forty more were given an invented
DOI or title, and all 40 were flagged as a low-severity lead.

## Speed

Four cores, from cold start to finished report:

| Input | Time |
|---|---|
| 2,708 full-text papers (270 MB) | 15 s |
| 196 arXiv PDFs, text checks | 11 s |
| 1,925 CSV files (677 MB) | 120 s |
| 100,000 mean and SD checks | 2 s |
