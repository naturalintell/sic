# Physics, engineering, devices, energy

Usual problems: noise copied between "independent" measurements, results beyond a physical limit, equations with mismatched units, demos that hide how they were made.

1. **Data behind each figure first.** Put x in the first column: `sic scan data/ --only signal,data`
   `signal.noise_clone` finds curves that differ in shape yet share noise, the trace that exposed Schön and, later, the superconductivity papers of the Dias group.
   Ask for raw data *and* background; subtract them yourself and check that you get the published curve.
2. **Limits.** `phys.limit` with kind `carnot`, `heat_pump`, `betz`, `single_junction_pv`, `battery_capacity` or `percent_of_whole`.
3. **Internal arithmetic.** `phys.solar_cell`, `phys.thermoelectric`; `math.arithmetic` runs on the text during every scan.
4. **Key equations.** Give each symbol its unit and run `phys.dimensions`. Test claimed identities and bounds with `math.counterexample`.
5. **Demos and prototypes.** Ask: unedited video? who controlled it? how many attempts? what was simulated? For wear or damage photos, `--only image` finds the same scratch pattern shown as two samples.
6. **Read for what no script sees.** Error bars smaller than instrument resolution, a missing calibration, one sample only, a record with no independent test.
