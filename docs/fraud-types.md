# Fraud types and what covers them

"Tool" is what the program does by itself or with numbers you give it. "Agent" is what your agent adds with the
[playbooks](../playbooks).

| Type | Tool | Agent |
|---|---|---|
| **1. Image duplication and manipulation** | copied regions inside a figure and between figures, also turned, mirrored, scaled or recoloured (`image.copy_move`, `image.duplicate`); painted-over areas (`image.erased_patch`); editor and generator metadata (`image.metadata`) | decide whether a repeat is a labelled loading control; compare with the lab's other papers; look for splice lines |
| **2. Data fabrication and spreadsheet tampering** | copied rows and blocks, broken sort order, random-generator shapes, repeated decimals, heaping that vanishes, copied noise (`data.*`, `signal.noise_clone`); calcChain, fonts, RAND formulas, hidden and overwritten cells in .xlsx; two datasets that should differ (`compare`) | ask for raw files; compare with the collection system; read the data dictionary |
| **3. Impossible statistics** | GRIM, GRIMMER, DEBIT, percentages, p-values, t and F tests rebuilt from summaries, intervals, regression tables, totals, correlation matrices, baseline balance (`stats.*`) | read the numbers and their n out of the text; decide whether the data were whole numbers |
| **4. Paper mills, tortured phrases, generated papers** | tortured phrases, leftover chatbot text, SCIgen and Mathgen, text shared between papers (`text.*`) | check that cell lines, reagents and clinics exist; look for nonsense figures |
| **5. Citation cartels and review rings** | mutual-citation groups, citation stacking, self-citation, review rings, reviewer identity (`graph.*`) | obtain the citation or review records |
| **6. Hidden instructions to AI reviewers** | white, tiny, invisible, covered or off-page text and what it says (`text.hidden_prompt`, `text.hidden_text`, `text.invisible_characters`) | tell an author's prompt from a watermark that a conference planted |
| **7. Benchmark contamination** | exact and near matches between training and test items (`compare --train --test`) | test the model on reworded or new items; look for translated copies |
| **8. Leaderboard gaming** | leads inside the noise after many tries (`ml.lead`); choosing on the test set (`code.test_selection`) | compare the ranked model with the released one; count undisclosed variants |
| **9. Misleading demos and results nobody can reproduce** | failed calls counted as correct, answers leaked into prompts, lenient graders, random numbers in metrics, special-cased items (`code.*`); metrics that contradict each other (`ml.metrics`) | rerun a sample; watch the demo against the claim |
| **10. Invented references** | impossible identifiers and dates, placeholders, retracted works, and with `--online` references that do not exist or do not match (`refs.*`); quotations missing from their source (`text.quote`) | check that the cited work supports the sentence |

Beyond the ten:

| Field | Checks |
|---|---|
| Mathematics | false identities, inequalities and "for all n" claims (`math.*`); Lean proofs that use `sorry`, new axioms, changed statements or contradictory assumptions (`proof.*`) |
| Chemistry | exact masses and elemental analysis that do not fit the formula (`chem.*`) |
| Physics and engineering | results above a physical limit, solar-cell and thermoelectric numbers that disagree, units that do not balance (`phys.*`) |
| Arts and history | materials, techniques and words newer than the claimed date, gaps and impossible owners in a provenance (`arts.*`) |

Run `bin/sic list` for all 81 checks, and [the benchmark](benchmark.md) for results.
