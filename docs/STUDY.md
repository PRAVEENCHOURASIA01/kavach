# What Kavach borrows, and what it avoids

Read on 2026-12-31: the Rattle README and threat model, the Dafny reference manual and
optimization guide, and the Verus guide. Parts of the Verus guide were read as summaries.
Nothing was installed or run except Z3 5.5.0.

## Rattle (Anthropic, research preview, December 2026)

A Rust-like language with `requires`/`ensures` contracts, proved down to x86 machine code.
Contracts and proofs are written in its own proof assistant, AnTT.

- **Borrow:** people review contracts, not code. Publish what must be trusted and the known holes.
- **Avoid:** contracts that need a proof assistant to read. Rattle lists making contracts legible
  to people who don't know AnTT as an open question. That question is Kavach's whole purpose.
- **Learn from its known holes:**
  - *Stale caches* once let false statements through. Kavach's saved results must be keyed on
    everything they depend on, including the versions of Kavach and the solver.
  - *Misleading contracts:* in a pattern, `Some LIMIT` creates a new variable instead of comparing.
    Kavach will reject any name that hides another name.
  - *Front-end bugs* mean the proof can describe a different program from the one you read.
    Kavach has the same exposure, which is why it also runs the compiled program.

## Dafny

A mature language with contracts, checked by an SMT solver.

- **Borrow:** `requires`, `ensures`, `invariant`, `decreases`. Callers see only a method's contract,
  which is what makes checking scale.
- **Avoid:**
  - *Counterexamples that may be wrong.* Its manual says to treat them as a hint. Kavach will
    replay every one and report a failure only if the program really fails.
  - *Brittle proofs.* Its guide warns that a small edit or a new version can make a proof time out.
    Kavach uses the solver's deterministic resource limit and falls back to testing.
  - *Escape hatches* such as `assume` and `{:verify false}`. Kavach will have none.
- **Related research:** IronSpec and MutDafny make deliberate changes to find weak contracts.
  Their known problem is that some changes don't alter behaviour, which causes false alarms.

## Verus

Rust with contracts, checked by Z3.

- **Borrow:** contracts use unlimited whole numbers while code uses fixed-size ones, so
  `result == a + b` means what it says. Overflow is an error to rule out, not a silent wrap.
- **Avoid:** separate `spec`, `proof` and `exec` code, solver triggers and hand-written lemmas.
  They are powerful, but they are expert tools.

## What the solver can do here

Multiplying two variables is hard for solvers in general, and money calculations need it. So I tried
Z3 on the rules Kavach needs: percentage of an amount, half-up rounding error, monotonic discounts,
interest, 64-bit overflow, and list loops. Each was decided correctly, all in well under a second.
This is encouraging but small: a dozen hand-written questions, not generated ones.

One probe left out a loop rule on purpose. Z3 returned a "counterexample" that no real run can reach.
That is why replaying is a core rule of the design.

## Sources

[Rattle README](https://github.com/anthropics/rattle) ·
[Rattle threat model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md) ·
[Dafny reference](https://dafny.org/latest/DafnyRef/DafnyRef) ·
[Dafny optimization guide](https://dafny.org/latest/VerificationOptimization/VerificationOptimization) ·
[Verus guide](https://verus-lang.github.io/verus/guide/) ·
[IronSpec](https://par.nsf.gov/servlets/purl/10550356) and
[MutDafny](https://arxiv.org/abs/2511.15403) (search summaries only)
