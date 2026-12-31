# Invoice rounding demo

The function splits an invoice into cent-denominated payments. The code rounds each payment independently, which can create money. Start with a scratch copy of the example from the repository root.

```sh
demo_dir=$(mktemp -d)
cp examples/invoice/split.kav "$demo_dir/"
kavach approve "$demo_dir"
kavach check "$demo_dir"
```

Read the rules, answer `y`, and enter your approval passphrase. If this is your first approval, choose a passphrase when prompted and keep it private.

Kavach finds that `0.01` split into two payments returns `[0.01, 0.01]`. That breaks **payments add up to the invoice total**. Ask your assistant to run `kavach check "$demo_dir" --json` and replace only the body of `split_payment`. This is the body returned in the evaluation's repair trial.

```kavach
{
  let base = round(total / parts, 2, down)
  var remaining = total - base * parts
  var payments: List(Decimal(2)) = []
  for i in 0..parts
    invariant len(payments) == i
  {
    if remaining > 0.00 {
      push(payments, base + 0.01)
      remaining = remaining - 0.01
    } else {
      push(payments, base)
    }
  }
  return payments
}
```

```sh
kavach check "$demo_dir"
kavach run "$demo_dir" split_payment 0.01 2
```

The rules and the compiled comparison are reported as **tested**. The run prints `[0.01, 0.00]`.

Now edit the approved rule in the scratch copy. Replace `sum(payment in result: payment) == total` with `sum(payment in result: payment) >= 0` and run:

```sh
kavach check "$demo_dir"
kavach review "$demo_dir"
```

Kavach identifies the unsigned change and shows the approved and proposed formulas. Restore the original rule to keep the existing approval. `review` also shows when a person needs to decide whether a rule is too weak, impossible, or ready for approval.
