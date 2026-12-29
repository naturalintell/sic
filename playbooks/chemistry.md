# Chemistry, materials, characterisation data

Usual problems: characterisation data that cannot belong to the compound, copied spectra or diffraction patterns, device figures that do not multiply out.

1. **Scan the paper and the supporting information.** `sic scan paper.pdf si.pdf --only chem,image,text,refs`
   Lines such as `HRMS calcd for C15H12O6Na [M+Na]+ 311.0532, found 311.0526` are checked automatically where the PDF text is clean.
2. **Enter the rest by hand** from the SI: `chem.exact_mass` and `chem.elemental_analysis`, one entry per compound.
   The strongest sign is not a wrong calculated value but a *found* value that agrees with the wrong calculation.
3. **Batch the compounds.** Found values within 1 ppm (or 0.05% C) of the calculation for every compound in a long list are too good for real instruments.
4. **Curves.** Digitise or request XRD, NMR, Raman and I-V data as columns (x first), then `sic scan curves.csv --only signal`.
   Two samples can share peaks; they cannot share noise.
5. **Images.** TEM and SEM fields repeated under different sample names: `--only image`.
6. **Devices.** `phys.solar_cell`, `phys.thermoelectric`, `phys.limit` with `"kind":"battery_capacity"`.
7. **Read for chemistry.** Does the NMR integrate to the right number of protons? Do the yields come from plausible masses? Are melting points of known compounds right?
