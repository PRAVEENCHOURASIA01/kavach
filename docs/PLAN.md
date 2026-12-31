# Kavach plan

Status: approved on 2026-12-31, with stop-on-overflow and a passphrase for `approve`.
The rebuild is complete. See the [README](../README.md) for current commands and the [evaluation](../evaluation/RESULTS.md) for measured results.

## 1. The language in three programs

### Whole numbers

```
fn ship(wanted: Int, in_stock: Int) -> Int
  requires wanted >= 0
  requires in_stock >= 0
  ensures "never more than was ordered": result <= wanted
  ensures "never more than we have": result <= in_stock
  ensures "ships as much as possible": result == wanted or result == in_stock
{
  if wanted > in_stock {
    return in_stock
  }
  return wanted
}
```

The text in quotes is an optional plain-language name. Reports always show it next to the formula,
because the formula is what gets checked.

### Money, lists and a loop (the main demo)

```
fn split_payment(total: Decimal(2), parts: Int) -> List(Decimal(2))
  requires 0 <= total <= 1000000.00
  requires 1 <= parts <= 120
  ensures "one payment per part": len(result) == parts
  ensures "payments add up to the total": sum(p in result: p) == total
  ensures "payments differ by at most a cent": all(a in result: all(b in result: a - b <= 0.01))
{
  let base = round(total / parts, 2, down)
  let left = total - base * parts
  var payments: List(Decimal(2)) = []
  for i in 0..parts
    invariant len(payments) == i
    invariant 0.01 * i <= left implies sum(p in payments: p) == base * i + 0.01 * i
    invariant 0.01 * i > left implies sum(p in payments: p) == base * i + left
    invariant all(p in payments: p == base or p == base + 0.01)
  {
    if 0.01 * i < left {
      push(payments, base + 0.01)
    } else {
      push(payments, base)
    }
  }
  return payments
}
```

The code an AI is likely to write first rounds `total / parts` and repeats it. That looks right, but
splitting 0.01 into 2 gives 0.01 + 0.01 = 0.02. The obvious fix, putting the difference in the last
payment, also fails: 0.02 split into 4 gives 0.01, 0.01, 0.01 and **-0.01**.

I confirmed both failures, and that the version above has none, on 120,120 inputs with a throwaway
script. Z3 also proved a hand translation of its loop rules.

### Structs, enums and match

```
enum Plan {
  Free
  Pro
  Team(seats: Int)
}

struct Account {
  plan: Plan
  overdue: Bool
}

fn monthly_price(account: Account) -> Decimal(2)
  ensures "never negative": result >= 0
  ensures "free is free": account.plan == Plan.Free implies result == 0
{
  match account.plan {
    Plan.Free => { return 0.00 }
    Plan.Pro => { return 12.00 }
    Plan.Team(seats) => { return 9.00 * seats }
  }
}
```

This one is wrong on purpose. Nothing stops `seats` being -1, so "never negative" fails, and a huge
value overflows. The person has to decide whether to add a `requires`.

## 2. Exact meanings

| Topic | Rule |
|---|---|
| `Int` | 64-bit signed. Overflow **stops** the program with an error. It never wraps. |
| `Decimal(n)` | Exact, `n` digits after the point (0 to 9), stored in 64 bits. Overflow stops. |
| Mixing | `Int` and shorter decimals widen automatically, because that is exact. Multiplying adds the places together. |
| Rounding | Never silent. Fewer places, or dividing decimals, needs `round(x, places, mode)`. Modes: `down` (toward zero), `half_up` (ties away from zero), `half_even`. |
| `Int` division | Toward zero, like Rust and C. Dividing by zero stops. |
| Lists and text | Start at 0. Out-of-range access stops. `0..n` leaves out `n`. |
| Values | Everything is copied. Changing one variable never changes another. Functions have no side effects. |
| Contracts | Arithmetic is unlimited there, so a contract cannot overflow. |
| `implies` | `A implies B`: whenever A is true, B must be true. |
| Loops | `for` uses an exclusive end. Both `for` and `while` are tested with a shared iteration limit. |
| Names | No name may hide another. Variables are `let` (fixed) or `var` (can change). |

Every function also has one built-in rule: **it never stops with an error** when its `requires` holds.

A function with a contract and no body is allowed. That is how a person approves rules before any code exists.

## 3. What a failure looks like

```
split_payment                                                        FAILED
  rule       payments add up to the total
             sum(p in result: p) == total
  input      total = 0.01, parts = 2
  returned   [0.01, 0.01]
  expected   0.01
  actual     0.02
```

`check --json` gives an assistant the same facts, plus the line number and attempts left.

## 4. How results are decided

1. Ask the solver. If every rule holds: **Proved**.
2. If the solver offers a failing input, **run it**. Only a real failure counts as **Failed**.
3. Otherwise generate inputs, starting with small and boundary values. A failure is shrunk and
   reported as **Failed**. If all pass: **Tested (n inputs)**, with the reason no proof was found.
4. Too few valid inputs, a crash or no code yet: **Not checked**, with the reason.

If a proof relies on a function that is only tested, the result is shown as **Tested**, not Proved.
If it relies on a function that failed, the result is **Not checked**.

## 5. Where I would change your plan

1. **Approval needs a signature, not just a lock file.** An AI that can edit files can edit a plain
   lock file. `approve` will sign with a key protected by a passphrase only you know. This stops
   silent changes. It does not stop malware running as you, and the docs will say so.
2. **Contracts cannot call your functions in version 1.** Otherwise changing a helper would quietly
   change an approved contract. They can use parameters, `result`, operators, `len`, `all`, `any`
   and `sum`. Changing a struct or enum used in a contract also needs new approval.
3. **Loop invariants are not locked.** They only help the proof, and a wrong one cannot make a bad
   program pass. The AI may edit them freely, which keeps your review list short.
4. **A weak contract must come with evidence.** After a deliberate mistake, Kavach reports the
   contract as weak only if it finds an input where the changed code gives a different answer and
   every rule still accepts it. You see that answer and decide. This avoids most false alarms.
5. **Weak contract detection runs in `review`, not `check`,** so the repair loop stays fast. Rules
   that are always true, or can never apply, are caught at `approve`, before any code exists.
6. **The 10,000-line result will flatter Kavach,** because generated code is repetitive. I will
   report it with that warning.
7. **I would be writing both the bugs and the tool.** To limit bias, I will commit the 40 programs
   and contracts before running Kavach on them, so the history shows the order.

## 6. How it is built

**Rust**, as you prefer. It gives one fast program to install, its enums suit a compiler, and the
WebAssembly libraries are mature.

- **Solver:** Z3 as a separate process, so a crash or timeout can only mean "no proof".
- **WebAssembly:** `wasm-encoder` to write it, `wasmi` to run it. `kavach run` runs the compiled
  program, so what you run is what was compared.
- **Projects:** a folder of `.kav` files. No imports.
- **Saved results:** a proof is keyed on the function, the contracts it calls, the types, and the
  Kavach and solver versions. Test results also depend on the bodies of the functions called.

**What you must trust:** the approved contracts, Z3, Kavach's translation to Z3, its interpreter and
compiler, `wasmi`, the signing library, and your passphrase staying secret.

## 7. Order of work

Each step ends with passing tests and a working tool.

1. **Done. Thin version:** integers, `if`, one function, Z3, `check`, `approve`, one failure, one repair.
2. **Done.** WebAssembly, `run`, and comparing compiled results.
3. **Done.** Functions that call functions, saved results, attempt limit.
4. **Done.** Decimals and rounding.
5. **Done.** Loops, lists, and the `split_payment` fixture. Loops and collection rules (`all`, `any`, `sum`) are tested. Z3 handles list indexing, length, and simple list operations.
6. **Done.** Structs, enums, exhaustive `match`, and text. Text uses Unicode scalar indices and is tested only.
7. **Done.** Weak contracts and `review`.
8. **Done.** Project-scoped MCP server with the language guide and checker.
9. **Done.** Evaluation, 10,000-line test, docs, and isolated clean-cache installation.

## 8. Decisions made

1. **Syntax:** as in the three programs above.
2. **Overflow:** stops with an error.
3. **`approve`:** needs a passphrase.
