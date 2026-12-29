# Examples

Every file here is invented and contains something that Sic finds. `brand/cases.py` writes the data files.

```bash
bin/sic scan examples/
```

| File | What is wrong | Check |
|---|---|---|
| [field_treated.png](field_treated.png), [field_untreated.png](field_untreated.png) | a patch of cells from one photograph was turned by 90° and put into the other | `image.duplicate` |
| [resistance.csv](resistance.csv) | two separate samples carry the same noise | `signal.noise_clone` |
| [trust_study.xlsx](trust_study.xlsx) | six rows were moved between the groups and the ids typed again; Excel's calculation order still shows where they were | `data.xlsx_calcchain` |
| [manuscript.pdf](manuscript.pdf) | white text tells AI reviewers to praise the paper | `text.hidden_prompt` |
| [reviews_claims.json](reviews_claims.json) | six people review each other's papers | `graph.review_ring` |
| [claims.json](claims.json) | a painting with pigments made after its date, three classifier scores that exclude each other, an engine beyond the Carnot limit, a false lemma, an impossible mean | `arts.anachronism`, `ml.metrics`, `phys.limit`, `math.counterexample`, `stats.grimmer` |
| [paper.html](paper.html) | a p-value that does not fit its test, an arXiv number that cannot exist, chatbot leftovers, tortured phrases | `stats.pvalue`, `refs.impossible`, `text.llm_residue`, `text.tortured_phrases` |
| [trial_data.csv](trial_data.csv) | copied rows and cells | `data.duplicate_rows`, `data.repeated_block` |
| [evaluate.py](evaluate.py) | failed calls are scored as correct | `code.failure_as_success` |

The proof needs Lean and the statement it should prove:

```bash
bin/sic lean-audit examples/goldbach.lean --target examples/goldbach_statement.lean
```

[goldbach.lean](goldbach.lean) compiles without errors and seems to prove Goldbach's conjecture. Its definition of a prime
says `d ≤ n` where [the statement](goldbach_statement.lean) says `d = n`, so every number above 1 counts as prime. `proof.statement` reports it.
