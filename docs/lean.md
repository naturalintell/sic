# What Lean does here

Lean is used for two different jobs.

## 1. Proving that a printed number is impossible

When a check says that no test result can produce a set of scores, it has searched every possibility. A bug in that search
would accuse someone wrongly. For the findings below the Rust program also writes a Lean theorem that states
the impossibility, and the Lean kernel checks it. The kernel does not depend on the Rust code.

| Check | The theorem says | Proved in |
|---|---|---|
| `stats.grim`, `stats.percent` | no whole-number sum over n answers rounds to this value | [Grim.lean](../lean/Sic/Grim.lean) |
| `stats.grimmer`, `stats.debit` | no list of n whole numbers has this mean and this SD, within the scale limits if given | [Grimmer.lean](../lean/Sic/Grimmer.lean) |
| `stats.table_arithmetic` | parts that print as shown cannot add up to this total | [Totals.lean](../lean/Sic/Totals.lean) |
| `ml.metrics` | no confusion matrix with these class sizes gives all these scores | [Confusion.lean](../lean/Sic/Confusion.lean) |
| `math.arithmetic`, `math.counterexample` | the two sides differ, or this value breaks the claim | [Arith.lean](../lean/Sic/Arith.lean) |

```bash
bin/sic check ml.metrics --certify --json '{"positives":300,"negatives":400,"recall":"0.95","precision":"0.90","accuracy":"0.914"}'
```

- Rounding is generous: a value counts as possible if any common rounding rule could have printed it.
- A certificate may use only Lean's three standard axioms (`propext`, `Classical.choice`, `Quot.sound`).
- A finding is marked `proof` only when a certificate exists, and stays so only if the kernel accepts it.
- The theorem is about the numbers as typed, so confirm that the data were whole numbers and that n is the right n.

The Rust search and the proved Lean checker were compared on 20,000 random cases and never disagreed
(`tests/oracle.rs`).

## 2. Checking other people's Lean proofs

A file that compiles does not always prove what it claims. `lean-audit` compiles the file, asks the kernel what
each theorem rests on, and compares the statement with the one you expected.

```bash
bin/sic lean-audit examples/goldbach.lean --target examples/goldbach_statement.lean
```

This example compiles without errors and seems to prove Goldbach's conjecture. One character in its definition of a
prime was changed.

| Check | Catches |
|---|---|
| `proof.axioms` | `sorry`, added axioms, `native_decide` |
| `proof.statement` | a theorem that differs from the target, including changed definitions |
| `proof.vacuous` | assumptions that contradict each other, so that anything follows |
| `proof.source` | redefined notation, edits to the environment, comments that hide code |

Compiling a Lean file can run code. `lean-audit` therefore refuses files with metaprogramming unless you pass
`--trust`; use that only in a sandbox. It works alongside [comparator](https://github.com/leanprover/comparator), the
Lean project's own checker.
