# Kavach language guide

A project is a folder of `.kav` files with shared names. Put each statement on its own line. Use `//` for comments. Inputs and `let` locals are immutable. Use `var` for a local you reassign. Names cannot hide other names in scope.

```kavach
fn charge(price: Decimal(2), percent: Int) -> Decimal(2)
  requires 0 <= price <= 1000000.00
  requires 0 <= percent <= 100
  ensures "cannot exceed the price": 0 <= result <= price
{
  return round(price * percent / 100, 2, half_up)
}
```

Use `requires` for allowed inputs and `ensures` for what must hold when the function returns. Rules may have a quoted name followed by `:`. Only `ensures` can use `result`. A function may end after its rules, so a person can approve it before any body exists. Each function has a built-in rule that execution returns without an error on allowed inputs. Calls to project functions are allowed in bodies. Recursion is unavailable.

- `Int` stores signed 64-bit whole numbers. Division truncates toward zero. The remainder `%` has the sign of the dividend. Division or remainder by zero stops execution.
- `Decimal(n)` stores a signed 64-bit count of units with `n` fractional places, from 0 to 9. `Decimal(0)` is `Int`. Addition, subtraction and comparison widen to the greater scale. Multiplication adds scales. Overflow in an operation or conversion stops execution. Rules use unlimited precision at their scale.
- Use `round(x, places, mode)` to narrow. Use `round(a / b, places, mode)` to divide exactly and round once. This scales the numerator or denominator to whole units. Overflow in a scaled operand stops execution. `down` truncates toward zero. `half_up` and `half_even` round to nearest, with ties going away from zero and toward the even unit, respectively.
- `Bool` values are `true` and `false`. Use `not`, `and` and `or`. Rules also have `implies`. Short-circuit operators skip the right side when the left decides. Ordered comparisons can be chained, as in `0 <= n <= 10`, and evaluate every operand.
- `Text` uses double quotes and JSON escapes. Equality compares Unicode scalars. `len(text)` counts scalars and `text[i]` returns one scalar as `Text`.
- `List(T)` holds ordered values of one type. `[1, 2]` infers `List(Int)`. An empty list needs an expected type, such as `var items: List(Int) = []`. `push(items, value)` appends to a mutable local. Other copies keep their earlier values. `len(items)` returns the length and `items[i]` reads an item. List and text indices start at zero. A negative or out-of-range index stops execution.

```kavach
enum Plan { Free, Pro, Team(seats: Int) }
struct Account { plan: Plan, overdue: Bool }

fn can_use(account: Account) -> Bool
  ensures account.overdue implies not result
{
  if account.overdue { return false }
  match account.plan {
    Plan.Free => { return false }
    Plan.Pro => { return true }
    Plan.Team(seats) => { return seats > 0 }
  }
}
```

Construct records with named fields in declaration order, such as `Account { plan: Plan.Team(3), overdue: false }`. Read fields with `record.field`. A `match` has one arm per enum variant. Name each payload field in the arm. Use `if` and optional `else` for boolean branches. Every function path must return a value.

```kavach
fn indices(n: Int) -> List(Int)
  requires 0 <= n <= 200
  ensures len(result) == n
  ensures all(i in result: 0 <= i < n)
{
  var items: List(Int) = []
  for i in 0..n
    invariant len(items) == i
  {
    push(items, i)
  }
  return items
}
```

A `for i in start..end` captures both bounds once and leaves out `end`. A `while condition` tests before each iteration. Invariants are checked before each loop test, including the exit test. A `return` leaves before the next test. Reaching the shared 10,000-iteration execution budget stops execution and leaves the check incomplete.

In rules, `all(item in list: condition)`, `any(item in list: condition)` and `sum(item in list: expression)` inspect items in order. For an empty list they return `true`, `false` and zero. `check --json` reports the failed rule, input and next step. Keep the approved rules and their type declarations when repairing a body.
