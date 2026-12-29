# Clinical trials, epidemiology, public health

Usual problems: invented or copied patients, baseline tables that are too balanced or impossible, subgroup numbers that
do not add up, duplicated trials, retracted trials inside meta-analyses.

1. **Scan everything.** `sic scan paper.xml supplement/ --certify`
   Prefer the JATS XML from PubMed Central to the PDF: tables are then checked automatically
   (`https://pmc-oa-opendata.s3.amazonaws.com/PMC<id>.1/PMC<id>.1.xml`).
2. **Baseline table (usually Table 1).** Every count and percentage: `stats.percent`. Every whole-number mean (age in years, scores): `stats.grimmer`.
   All continuous variables of a randomised trial together: `stats.baseline_balance`.
3. **Results.** Every estimate with its interval and p: `stats.interval` (`ratio: true` for OR, RR, HR). Column totals: `stats.table_arithmetic`.
4. **Diagnostic accuracy.** Sensitivity, specificity, PPV with the numbers of cases and controls: `ml.metrics`.
5. **Patient-level data.** Copied blocks of patients and repeated decimals are the usual traces of invented records.
   Check that dates fall on days the clinic was open, and that recruitment per site is plausible.
6. **References.** `sic refs paper.xml --online`. In a review or meta-analysis, `refs.retracted` matters most: redo the pooled estimate without those trials.
7. **Outside the file.** Trial registration date against first enrolment, registered outcomes against reported ones, ethics approval number, and whether the same trial appeared elsewhere with other numbers (`sic compare a.pdf b.pdf`).
