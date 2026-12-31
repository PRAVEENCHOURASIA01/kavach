# Kavach

A small language that checks AI-written code against rules a person approved.
You review a short list of rules. Kavach checks the code against them.

**This is an early version.** It handles whole numbers, true/false, `let`, `var`, `if` and `return`,
in functions that do not call each other. [The plan](docs/PLAN.md) lists what comes next.

## Install

You need [Rust](https://rustup.rs) and [Z3](https://github.com/Z3Prover/z3) (`brew install z3` on a Mac).
From this folder:

```bash
cargo install --path .
```

## Try it

[`examples/ship/ship.kav`](examples/ship/ship.kav) decides how many items to send when some stock is
reserved. Its rules are right, and its code looks right too.

**1. Approve the rules.** Read them, answer `y`, and choose a passphrase. Never give it to an AI.

```bash
kavach approve examples/ship
```

**2. Check the code.** One rule fails, with the smallest failing input Kavach found:

```bash
kavach check examples/ship
```

```
  failed       never negative
               result >= 0
               input     wanted = 0, in_stock = 0, reserved = 1
               expected  result >= 0
               actual    result = -1, at line 14
```

When more is reserved than is in stock, the code ships -1 items.

**3. Fix the code.** Add this below the `let free` line, or ask an assistant to run
`kavach check examples/ship --json` and fix what it reports:

```
  if free < 0 {
    return 0
  }
```

Check again. Every rule is now `proved`.

**4. Try to cheat.** Change `result >= 0` to `result >= -5` and check again. Kavach shows the change
and refuses to pass until a person approves it.

**5. Run it.** `run` compiles the function to WebAssembly and runs it, but
it does not check the rules. It only refuses inputs that `requires` rules out.

```bash
kavach run examples/ship ship 5 3 1
```

This wants 5 items, has 3, and keeps 1 back, so it prints `2`.

## What the results mean

| Result | Meaning |
|---|---|
| **proved** | Z3 showed that the rule holds for every input that `requires` allows. |
| **tested** | No proof was found. The number shown is how many generated inputs passed. |
| **failed** | This input really breaks the rule. Kavach ran it to be sure. |
| **not checked** | Kavach could not tell, and says why. |

Every function also has a built-in rule: it never stops with an error, such as a number too big for
`Int` or a division by zero.

The last line for each function is about the **compiled program**. Kavach runs the same allowed inputs
through the interpreter and the compiled program, and fails if they ever differ. This is always
*tested*, never proved, even when the function itself is marked proved.

`check` passes only if every function is proved or tested, its compiled program matches, **and** its
contract is approved.

## What Kavach does not guarantee

- **That your rules are right.** Code can satisfy a rule that says too little. Kavach does not look
  for weak rules yet.
- **That Kavach is right.** A result relies on Z3, on Kavach's translation to Z3, on its interpreter
  and on the signing library.
- **That the compiled program is always right.** It also relies on Kavach's compiler and on `wasmi`,
  which runs it. They are compared on up to 10,000 inputs per function, not on all of them.
- **Protection from a hostile program running as you.** It could record your passphrase, or replace
  both key files in `~/.config/kavach`. Kavach shows a short code for your approval key, so check
  that it stays the same.
- **Protection from old approvals.** Restoring an older `kavach.lock` brings back the contracts you
  approved then. Look at the approval dates.

## Test Kavach itself

This also needs Python 3, which drives the passphrase prompt.

```bash
./test.sh
```

The tests include 400 random programs that must behave the same when run and when translated for
Z3, 100,000 runs of random programs that must match once compiled, deliberately wrong compiled
programs that `check` must catch, attempts to forge an approval, and a missing or faulty Z3.
