---
name: sic
description: Check research for signs of fraud or serious error. Use when asked to vet, audit, referee, replicate or fact-check a paper, dataset, spreadsheet, figure, benchmark result, evaluation code, Lean proof, artwork provenance or reference list, or when numbers in a study look wrong. Covers psychology, medicine, biology, chemistry, physics, engineering, machine learning, mathematics, economics, arts and publishing.
---

# sic

A command-line tool that finds impossible statistics, copied data and images, hidden AI-reviewer prompts, bad
references, leaky evaluation code, false identities and proofs that do not prove their claim.

1. Find the repository: the folder that holds `AGENTS.md` and `Cargo.toml` with `name = "sic"`. If
   `bin/sic` is missing there, run `./install.sh`.
2. Read `AGENTS.md` there. It holds the workflow, which check fits which claim, and the reporting rules.
3. In short: `bin/sic playbook <field>`, then `bin/sic scan <all files>`, then read the paper and
   send its numbers to `bin/sic check --batch -`, then verify every finding at its source.

Findings are leads with innocent explanations beside them. Never report one as proof of misconduct.
