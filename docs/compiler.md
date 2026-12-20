# Compiler internals (Phases 1 and 2)

This note explains how the front end is built. The Rust code has no comments by project rule, so design notes live here.

## Crates

| Crate | Contents |
|---|---|
| `kavach-syntax` | `span` (byte spans, line/column lookup), `diag` (diagnostic codes, human and JSON rendering), `lexer`, `ast`, `parser`, `doc` (pretty-printing algebra), `format` (canonical formatter) |
| `kavach-perm` | permission kinds and coverage, path normalisation, the strict URL parser, and `kavach.toml` parsing. It has no compiler dependencies, so the Phase 3 runtime uses exactly the same rules. |
| `kavach-check` | `types` (types and unification), `builtins` (standard-library signatures and permission kinds), `check` (name resolution and type checking), `exhaust` (match exhaustiveness), `explain` (`kavach explain` texts) |
| `kavach-codegen` | lowering to WebAssembly (Phase 3, see [runtime.md](runtime.md)) |
| `kavach-rt` | the in-sandbox runtime library, compiled to wasm32 by `kavach-run/build.rs` |
| `kavach-run` | the enforcing Wasmtime host |
| `kavach-interp` | the reference interpreter used by differential tests |
| `kavach-cli` | the `kavach` binary |

## Lexer

- Produces tokens and comments separately. Comments are kept for the formatter.
- Classifies identifiers by case at lex time, so case errors (E0103) are reported with a suggested rename and lexing continues.
- `&&`, `||` and `!` are reported (E0101), then lexed as `and`, `or` and `not`, so that one mistake gives one error.

## Parser

- Recursive descent with no precedence climbing. An expression is `unary { binop unary }`. A chain that mixes operators, or repeats a non-associative one, is reported (E0102) but still parsed, so later errors are found too.
- Statements that start with `if`, `match` or `{` end at their closing brace, as in Rust. If such a statement is last in a block and has no `;`, it becomes the block's value.
- **Error recovery** happens at two levels:
  - After a bad statement, the parser skips to the next `;` or to the block's `}`, tracking nested braces.
  - After a bad item, it skips to the next `fn`, `struct`, `enum`, `type` or `const`.
- **Nesting limit.** Nesting is limited to 128 levels (`parser::MAX_DEPTH`). Deeper input is an E0101 error rather than a stack overflow. The checker and formatter recurse over the AST, so the same limit protects them.

## Formatter

- The formatter turns the AST into a `Doc`, a small Wadler/Prettier-style document with `Group`, `Nest`, `Line`, `SoftLine`, `HardLine` and `IfBreak`, and renders it at 100 columns. Each group is printed flat if the rest of its line fits, otherwise broken.
- **Layout depends only on the AST**, plus two pieces of source information:
  - comments, attached to the next item, statement, field, variant or match arm, or kept at the end of the line where they appeared;
  - single blank lines between statements, fields and variants, which are kept (runs of blank lines collapse to one).
- **Comments inside an expression** move to just before the next statement. This keeps `format(format(x)) == format(x)`.
- **The formatter refuses files with syntax errors.**

## Type checker

- **Two passes.**
  1. Collect every item: functions, structs, enums, type aliases, constants and the global variant names. This pass reports duplicates and clashes with built-ins (E0207).
  2. Check each function body against its own signature.
- **Inference is local to one expression.** Type variables come from generic built-ins (`list.get`, `map.empty`, `None`, `Ok`, `[]`) and are unified within the expression. A `let` or `var` whose type still has unknown parts is rejected (E0208) rather than inferred from later uses. Error messages therefore stay local, and every variable has one obvious type.
- **`Unknown`** is a poison type. It unifies with everything, so one mistake does not cascade into many errors.
- **`Never`** is the type of `return`, `break` and `continue`, and of blocks that end with them. It is accepted where any type is expected.
- **Exhaustiveness** uses the usefulness algorithm (Maranget, *Warnings for pattern matching*, 2007) over constructors:
  - Types with a finite set of constructors: `Bool`, `Unit`, `Option`, `Result`, `Error` and user enums.
  - Types with an infinite set: `Int`, `Str`, structs, `List`, `Map` and functions. A match on these needs a wildcard.

  Missing cases are reported with nested witnesses, for example `Err(IoError(_))`.
- **Function types carry `needs`.** Two function types unify only if their needs are equivalent.

## Permission checker

Permission checking runs inside the type checker, which already knows every callee and every expected type. The rules are in spec section 5.4; the argument for why they are sound is in [soundness-notes.md](soundness-notes.md).

| Rule | Where | Code |
|---|---|---|
| Needs entries are well formed | `declared_perms`, when items are collected | E0306, E0309, E0310 |
| P-Op (literal and dynamic) | `check_operation`, from `builtin_call` | E0301, E0305, E0306, E0309, E0312 |
| P-Call | `call`, when the callee is a top-level function | E0302 |
| P-CallVal | `call_value`, for locals, fields and other values | E0304 |
| P-FnRef | `expect` and `hinted_fn_ref` | E0303 |
| M-Main and M-All | `check_manifest` | E0307, E0308 |

- **Expected-type hints.** `expect` and the function body set `hint` to the expected type. `if` and `match` branches, block tails and parentheses pass it on; every other expression drops it. A named function in a hinted position may need less than the hinted function type, and gets exactly that type.
- **Nested mismatches.** When two types differ only in the needs of a nested function type, for example `Option<fn() needs net>` against `Option<fn()>`, the mismatch is reported as E0303 with the missing permissions.
- **Entry points.**
  - `check_source` applies every rule except M-Main and M-All.
  - `check_with_manifest` adds those two.
  - `parse_manifest` turns manifest errors into diagnostics that point into `kavach.toml`.
  - `kavach check` reads the `kavach.toml` next to the source file and fails with E0401 if there is none.

## Tests

| Test | What it checks |
|---|---|
| `crates/kavach-syntax/tests/syntax.rs` | lexer, parser and formatter unit tests |
| `crates/kavach-syntax/tests/examples.rs` | all 30 examples parse cleanly and are already canonical |
| `crates/kavach-syntax/tests/roundtrip.rs` | proptest: random ASTs are printed and parsed back to the same AST, and formatting is idempotent (512 cases per run) |
| `crates/kavach-check/tests/golden.rs` | one or more programs per diagnostic code, with the exact human-readable output in `tests/golden/*.out`. A case may have a `name.toml` manifest next to it. |
| `crates/kavach-check/tests/checker.rs` | type-system unit tests |
| `crates/kavach-check/tests/examples.rs` | all 30 examples are checked against their own `kavach.toml`; the diagnostics must equal `expected.toml` exactly (code, kind, line, column, snippet, missing permissions, call chain) |
| `crates/kavach-check/tests/escapes.rs` | 84 programs that try to gain authority; each must be rejected with exactly the listed codes and missing permissions |
| `crates/kavach-check/tests/acceptance.rs` | 31 programs that use permissions correctly; each must check with no diagnostics |
| `crates/kavach-perm/tests/perm.rs` | coverage, normalisation, hosts, URLs and manifest unit tests |
| `crates/kavach-perm/tests/props.rs` | properties checked against simple models: normalisation, escape detection, coverage as a partial order, URL round trips |
| `fuzz/fuzz_targets/perm.rs` | the URL parser, path normalisation and manifest parser on arbitrary input |
| `fuzz/fuzz_targets/parse.rs` | arbitrary input never crashes the lexer, parser, checker or renderer. On clean parses, the formatter output re-parses and is stable. |

**Golden outputs.** Regenerate them with `BLESS=1 cargo test -p kavach-check --test golden`, then read every changed `.out` file before committing. A golden file records reviewed behaviour, not whatever the code currently prints.

**Fuzzing.** Run `./scripts/fuzz.sh [seconds] [parse|perm]`. The corpus, crash artifacts and build output are kept in `~/.cache/kavach/`.
