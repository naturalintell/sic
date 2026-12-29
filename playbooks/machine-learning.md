# Machine learning, benchmarks, leaderboards

Usual problems: test items in the training data, failed calls counted as correct, best checkpoint picked on the test set, leads inside the noise, claims the released code does not support.

1. **Evaluation code.** `sic scan repo/ --only code`
   Read every finding in context. These are patterns in source text, so check that the line really feeds the reported number.
   Then read the grading and data-split code yourself. For scikit-learn notebooks, also run
   [leakage-analysis](https://github.com/malusamayo/leakage-analysis).
2. **Contamination.** `sic compare --train train.jsonl --test test.jsonl`, then recompute the score on the items that do not match.
   Without the training data, look for canary strings, and test the model on reworded items: a large drop suggests memorising.
3. **Do the reported metrics fit together?** `ml.metrics` with the class sizes: accuracy, precision, recall, F1, specificity.
   ```json
   {"check":"ml.metrics","input":{"positives":300,"negatives":400,"accuracy":"0.914","precision":"0.90","recall":"0.95"}}
   ```
4. **Is the lead real?** `ml.lead` with the test-set size and, if known, how many variants were tried or submitted.
5. **Rerun a small part.** Take 20 to 50 raw outputs from the logs and grade them yourself. Count empty outputs, timeouts and API errors, and see how each was scored.
6. **Compare like with like.** Same prompt, same scaffold, same number of attempts for the baseline? Is the model on the leaderboard the one released?
7. **Paper.** Hidden instructions to AI reviewers (`text.hidden_prompt`), references that do not exist (`sic refs paper.pdf --online`).
8. **Proof benchmarks.** `sic lean-audit submission.lean --target statement.lean`
