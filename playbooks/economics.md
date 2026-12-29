# Economics, finance, field experiments

Usual problems: regression tables that contradict themselves, edited experimental data, results that depend on one choice of sample, data nobody else can obtain.

1. **Scan paper, replication folder and data.** `sic scan paper.pdf replication/ --certify`
2. **Regression tables.** One `stats.regression` entry per key coefficient (`coef`, `se`, `t`, `stars`, `p`). Check that stars, t and p tell one story,
   that n falls when controls with missing values are added, and that R2 does not fall when regressors are added on the same sample.
3. **Experimental data.** `data.sort_anomaly` and `data.uniform_generator` are the traces that exposed the car-insurance mileage study: rows out of order that carry the effect, and miles drawn evenly between 0 and 50,000.
   Excel files keep calculation order: `data.xlsx_calcchain` can show that a row was moved from one condition to another.
4. **Survey or panel copied from a public one.** `sic compare claimed.csv public.csv`
5. **Code.** `sic scan replication/ --only code` lists observations changed or dropped by hand. Run the package from a clean folder and compare every table.
6. **Sensitivity.** Rerun the main specification with other reasonable samples, controls and clusters. Drop one unit at a time.
7. **Provenance of the data.** Who collected it, under which agreement, and can that party confirm it? Ask the partner directly.
