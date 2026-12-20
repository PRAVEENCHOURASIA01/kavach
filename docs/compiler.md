# Compiler internals (Phase 1)

This note explains how the front end is built. The Rust code has no comments by project rule, so design notes live here.

## Crates

| Crate | Contents |
|---|---|
| `kavach-syntax` | `span` (byte spans, line/column lookup), `diag` (diagnostic codes, human and JSON rendering), `lexer`, `ast`, `parser`, `doc` (pretty-printing algebra), `format` (canonical formatter) |
| `kavach-check` | `types` (types and unification), `builtins` (standard-library signatures and permission kinds), `check` (name resolution and type checking), `exhaust` (match exhaustiveness), `explain` (`kavach explain` texts) |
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
- **Function types carry `needs`**, but Phase 1 compares function types without them. Permission checking (E03xx) is Phase 2.

## Tests

| Test | What it checks |
|---|---|
| `crates/kavach-syntax/tests/syntax.rs` | lexer, parser and formatter unit tests |
| `crates/kavach-syntax/tests/examples.rs` | all 30 examples parse cleanly and are already canonical |
| `crates/kavach-syntax/tests/roundtrip.rs` | proptest: random ASTs are printed and parsed back to the same AST, and formatting is idempotent (512 cases per run) |
| `crates/kavach-check/tests/golden.rs` | one or more programs per diagnostic code, with the exact human-readable output in `tests/golden/*.out` |
| `crates/kavach-check/tests/checker.rs` | type-system unit tests |
| `crates/kavach-check/tests/examples.rs` | all 30 examples type-check (permission errors start in Phase 2) |
| `fuzz/fuzz_targets/parse.rs` | arbitrary input never crashes the lexer, parser, checker or renderer. On clean parses, the formatter output re-parses and is stable. |

**Golden outputs.** Regenerate them with `BLESS=1 cargo test -p kavach-check --test golden`, then read every changed `.out` file before committing. A golden file records reviewed behaviour, not whatever the code currently prints.

**Fuzzing.** Run `./scripts/fuzz.sh [seconds]`. The corpus, crash artifacts and build output are kept in `~/.cache/kavach/`.
