# Contributing to Sic

Thank you for helping. Small changes are welcome, and many need no Rust.

## Good first contributions

| What | Where | Rust? |
|---|---|---|
| A tortured phrase, or a phrase that chatbots leave behind | [lexicons/terms.txt](lexicons/terms.txt), [lexicons/residue.txt](lexicons/residue.txt) | no |
| A pigment, material or technique with the year it first appeared, with a source | [lexicons/firsts.txt](lexicons/firsts.txt) | no |
| A better or new playbook | [playbooks](playbooks) | no, a new one needs one line in `src/ops.rs` |
| A false alarm | [open an issue](https://github.com/naturalintell/sic/issues/new/choose) | no |
| A physical limit | `src/physics.rs` | a little |
| A new check | `src/`, described in `src/registry.rs` | yes |

## Set up

```bash
./install.sh
```

```bash
cargo test --release
```

```bash
python3 tests/docs.py bin/sic
```

Run `cargo fmt` before you commit. `./install.sh --lean` adds the tests that need the Lean kernel.

## A new check needs

1. **An entry in `src/registry.rs`:** what it means, innocent explanations, how to verify a finding, and a working example.
2. **A clean control:** a test that it stays silent on correct input.
3. **A measured false-alarm rate** on real papers, data or figures. [bench/README.md](bench/README.md) shows how.
4. **The right tier.** `proof` needs a Lean certificate. When in doubt, choose the weaker one.

## Rules

- **Never name a person or a paper that has not been retracted** in an issue, test or example. Invent the example.
- **A false alarm is a bug.** Checks that accuse correct work are fixed first.
- Contributions are licensed under [Apache-2.0](LICENSE).
