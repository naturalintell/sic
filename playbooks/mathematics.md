# Mathematics and formal proofs

Usual problems: a statement that is false in a small case, a proof that proves something weaker, formal proofs that compile without proving the claim.

1. **Try to break the statement before reading the proof.** Turn each claimed identity, inequality or divisibility into a search:
   ```bash
   sic check math.counterexample --json '{"claim":"n^2 + n + 41 is prime","vars":{"n":[0,100]}}' --certify
   ```
   - Syntax: `+ - * / ^ %`, `a | b`, `and or not -> <->`, comparisons (chains allowed), `x is prime|composite|even|odd|square`,
     `gcd lcm mod abs min max floor sqrt factorial binom phi sigma tau`, `sum(i, 1, n, i^2)`, `prod(...)`.
   - Put the hypotheses in: `"prime(p) and p > 3 -> 24 | p^2 - 1"`. A missing hypothesis is the usual false alarm.
   - Whole numbers are exact. `"domain":"real"` also allows `exp ln sin cos tan tanh` in floating point.
   - Finding nothing proves nothing.
2. **Printed arithmetic.** `math.arithmetic` runs on the text in every scan.
3. **Lean.** Write the intended statement yourself in `target.lean` with `sorry` as its proof, from the paper and not from the submission. Then:
   ```bash
   sic lean-audit submission.lean --target target.lean --project path/to/built/lake/project
   ```
   It compares statement and definitions, follows the proof to its axioms, rechecks it in the kernel, and looks for contradictory hypotheses.
   Compiling Lean can run code: files with meta-programs are refused unless you pass `--trust`. Use a sandbox then.
   For very high stakes, also run `lake comparator` or a second kernel such as nanoda.
4. **Without a target,** read each statement under `notes.theorems` and ask: is this the theorem in the abstract? Are all quantifiers and hypotheses there?
5. **Informal proofs.** Check the base case, the smallest nontrivial case and the extreme case of every lemma. Look hard at "clearly", at each "without loss of generality", and at swapped limits.
6. **References.** Does the cited theorem say what it is used for? `text.quote` checks quotations against the source.
