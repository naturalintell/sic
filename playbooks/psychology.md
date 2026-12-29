# Psychology, social science, education

Usual problems: impossible means and SDs, tests that do not follow from the summary statistics, edited
spreadsheets, invented survey waves, results that are a little too tidy.

1. **Scan everything you have.** `sic scan paper.pdf supplement/ data/ --certify`
   The scan reads `t(28) = 2.20, p = .036` style results by itself. It does not read tables in PDFs.
2. **Read the tables yourself** and write a claims file, one entry per mean. Keep trailing zeros.
   ```json
   [{"check":"stats.grimmer","input":{"label":"Table 2, control, trust","mean":"3.45","sd":"1.21","n":28,"items":1,"min":1,"max":7}},
    {"check":"stats.recompute_test","input":{"label":"Table 2, trust","groups":[{"mean":"5.2","sd":"1.1","n":30},{"mean":"4.1","sd":"1.2","n":30}],"t":"3.70","p":"0.001"}},
    {"check":"stats.percent","input":{"label":"women, study 1","percent":"47.0","count":24,"n":52}}]
   ```
   `sic check --batch claims.json --certify`
   - `items` is the number of questions averaged into each person's score. Getting it wrong is the most common cause of a false alarm.
   - Use GRIM and GRIMMER only for whole-number answers (Likert items, counts), and with the n of that very cell.
   - With `min` and `max` set, the check also catches means and SDs that the scale cannot produce.
3. **Regressions and correlations.** `stats.regression` (coefficient, SE, t, stars), `stats.correlation_matrix`.
4. **Randomised groups.** `stats.baseline_balance` for groups that are too alike; `stats.sd_similarity` for SDs that are too alike.
5. **Raw data, if shared.** The scan looks for copied rows and cells, rows out of sort order, leftover formulas, and uniform random columns.
   When it reports `data.sort_anomaly`, drop the listed rows and rerun the main test: do they carry the effect?
   Compare a survey with the public survey it resembles: `sic compare claimed.csv public.csv`
6. **Read for what no script sees.** Was the study preregistered, and do the outcomes match? Do degrees of freedom match n after exclusions?
   Is every p just below .05? Could the sample have been collected in the time and place stated?
