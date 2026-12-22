# Kavach language specification

Version: draft 0 (Phase 0). This document is normative for the compiler and runtime. Where it says "error", the program is rejected with the listed diagnostic code.

## 1. Design goals

1. **Small and regular.** One way to do each thing. No operator precedence beyond "postfix binds tighter than prefix, prefix binds tighter than binary". No implicit conversions, no null, no exceptions, no undefined behaviour.
2. **Permissions in signatures.** Every function states the operations it may perform with a `needs` clause. Code that performs an undeclared operation does not compile.
3. **Human-approved manifest.** `kavach.toml` lists what the program as a whole may do. Every function's `needs` must fit inside it.
4. **Two independent layers.** The compiler enforces per-function permissions and the manifest. The runtime enforces the manifest again, without trusting the compiler.
5. **No escape hatches.** No FFI, no process spawning, no eval, no reflection, no `unsafe`, no raw memory access.

## 2. Lexical structure

- Source files are UTF-8, extension `.kv`. A program is one file in the MVP. Multi-file packages come in Phase 6.
- **Comments:** `//` to the end of the line. There are no block comments. Comments are kept by the formatter.
- **Whitespace** is insignificant except as a separator.
- **Identifiers:**
  - `IDENT` = `[a-z][a-z0-9_]*` for variables, parameters, constants, functions and fields.
  - `TYPE_IDENT` = `[A-Z][A-Za-z0-9]*` for types, enum variants and type aliases.
  Using the wrong case for a declaration is an error (E0103).
- **Keywords:** `fn struct enum type const let var if else match while for in return break continue needs and or not true false`.
- **Reserved module names:** `fs net env clock random stdout stdin str list map int dec csv json date`. They cannot be used as identifiers.
- **Literals:**
  - Integers: decimal only, `0` or `[1-9][0-9]*`. Negative numbers use unary `-`. A literal outside the i64 range is an error.
  - Decimals: an integer part, `.`, and at least one digit, such as `12.50` or `0.08`. The integer part follows the integer rules, so `01.5` is an error. At most 18 digits may follow the point, and at most 38 digits in all. A decimal keeps the places it was written with: `1.50` has two.
  - Strings: `"..."` with escapes `\n \t \r \\ \" \u{HEX}`. Any other escape is an error. Strings cannot span lines.
  - Booleans: `true`, `false`.
  - Unit: `()`.

## 3. Grammar (EBNF)

```ebnf
program      = { item } ;
item         = fn_decl | struct_decl | enum_decl | type_decl | const_decl | example_decl ;

example_decl = "example" STRING block ;

const_decl   = "const" IDENT ":" type "=" literal ";" ;
struct_decl  = "struct" TYPE_IDENT "{" field { "," field } [ "," ] "}" ;
field        = IDENT ":" type ;
enum_decl    = "enum" TYPE_IDENT "{" variant { "," variant } [ "," ] "}" ;
variant      = TYPE_IDENT [ "(" type { "," type } ")" ] ;
type_decl    = "type" TYPE_IDENT "=" fn_type ";" ;
fn_type      = "fn" "(" [ type { "," type } ] ")" "->" type [ needs ] ;

fn_decl      = "fn" IDENT "(" [ param { "," param } [ "," ] ] ")" "->" type [ needs ] block ;
param        = IDENT ":" type ;
needs        = "needs" perm { "," perm } [ "," ] ;
perm         = IDENT [ "." IDENT ] [ "(" STRING ")" ] ;

type         = TYPE_IDENT [ "<" type { "," type } ">" ] ;

block        = "{" { stmt } [ expr ] "}" ;
stmt         = let_stmt | var_stmt | assign_stmt | expr_stmt
             | while_stmt | for_stmt | return_stmt | "break" ";" | "continue" ";" ;
let_stmt     = "let" ( IDENT | "_" ) [ ":" type ] "=" expr ";" ;
var_stmt     = "var" IDENT [ ":" type ] "=" expr ";" ;
assign_stmt  = IDENT "=" expr ";" ;
expr_stmt    = expr ";" | if_expr | match_expr | block ;
while_stmt   = "while" expr block ;
for_stmt     = "for" IDENT "in" expr block ;
return_stmt  = "return" expr ";" ;

expr         = unary { binop unary } ;
binop        = "+" | "-" | "*" | "/" | "%" | "++"
             | "==" | "!=" | "<" | "<=" | ">" | ">="
             | "and" | "or" ;
unary        = [ "-" | "not" ] postfix ;
postfix      = primary { "(" [ arg { "," arg } [ "," ] ] ")" | "." IDENT | "?" } ;
arg          = [ IDENT ":" ] expr ;
primary      = literal | IDENT | TYPE_IDENT
             | "(" expr ")" | list_lit | if_expr | match_expr | block ;
list_lit     = "[" [ expr { "," expr } [ "," ] ] "]" ;
if_expr      = "if" expr block [ "else" ( block | if_expr ) ] ;
match_expr   = "match" expr "{" { arm ( "," | (* nothing, after a block-bodied arm *) ) } "}" ;
arm          = pattern "=>" expr ;
pattern      = "_" | IDENT | literal | TYPE_IDENT [ "(" pattern { "," pattern } ")" ] ;
literal      = INT | STRING | "true" | "false" | "(" ")" ;
```

Notes on the grammar:

- **No operator precedence.** An `expr` with more than one binary operator is valid only if every operator in the chain is the *same* operator and that operator is associative: `+`, `*`, `++`, `and`, `or`. So `a + b + c` is fine. `a + b * c`, `a - b - c` and `x < y and y < z` are errors (E0102) and must be parenthesised, for example `(x < y) and (y < z)`.
- Postfix (call, field, `?`) binds tighter than prefix (`-`, `not`), which binds tighter than any binary operator.
- **Struct construction** uses named arguments in a call: `Point(x: 1, y: 2)`. Arguments must appear in declaration order and all fields must be given. Named arguments are allowed only for struct construction. There is no `{ ... }` struct literal, so there is no ambiguity with blocks after `if` and `while`.
- **Function types** appear only in `type` declarations. A parameter of function type uses the alias name. This avoids the comma ambiguity between a `needs` list and a parameter list.
- **Permission arguments** must be string literals. Anything else is an error (E0311).
- **Match arm commas.** Arms are separated by commas. After an arm whose body is a block, `if` or `match`, the comma may be omitted. The formatter always writes it.
- **Generic closing before `=`.** In a type position, `>=` is read as `>` followed by `=`, so `var m: Map<Str, List<Int>>= map.empty();` parses.
- **`example`** is a keyword only where an item can start. Elsewhere it is an ordinary name, so `let example = 1;` still works.
- **Tail expressions.** An `if`, `match` or block written as the last element of a block, with no `;`, is that block's value. Anywhere else, it is a statement and must have type `Unit` or `Never`.

## 4. Types

| Type | Meaning |
|---|---|
| `Int` | 64-bit signed integer. Overflow traps. |
| `Dec` | Exact decimal number: up to 38 significant digits, up to 18 of them after the point. It keeps its number of decimal places, so `1.50` prints as `1.50`. |
| `Bool` | `true` or `false`. |
| `Date` | A calendar date from 0001-01-01 to 9999-12-31 in the proleptic Gregorian calendar, with no time of day and no time zone. |
| `Json` | A JSON value: null, a boolean, a number, a string, an array or an object. It is read and built only through the `json` module. |
| `Str` | Immutable UTF-8 text. Lengths and indices count Unicode scalar values. |
| `Unit` | The type of `()`. |
| `List<T>` | Immutable sequence. |
| `Map<K, V>` | Immutable map. `K` must be `Int`, `Str` or `Date`. Iteration order is sorted by key. |
| `Option<T>` | `Some(T)` or `None`. |
| `Result<T, E>` | `Ok(T)` or `Err(E)`. |
| `Error` | Built-in error enum used by the standard library. |
| `HttpResponse` | Built-in struct `HttpResponse(status: Int, body: Str, headers: Map<Str, Str>)`. Header names in `headers` are lowercase. |
| user `struct` | Named product type. Fields are read with `value.field`. |
| user `enum` | Named sum type. Variants may carry values. |
| `type` alias | A named function type, for example `type Logger = fn(Str) -> Unit needs stdout;`. |

The built-in `Error` enum is:

```
enum Error {
    NotFound(Str),
    Denied(Str),
    IoError(Str),
    NetError(Str),
    BadInput(Str),
}
```

It is named `Error` rather than `Err` because `Err` is the `Result` variant.

Typing rules that differ from what models may expect:

- **No user generics in the MVP.** Only built-in types are generic.
- **No implicit conversions.** `Int` never becomes `Str` or `Dec`; use `int.to_str` or `dec.from_int`.
- **Equality** (`==`, `!=`) is defined only on `Int`, `Bool`, `Str`, `Dec` and `Date`. Ordering (`<` and the rest) only on `Int`, `Dec` and `Date`; a later date is greater. Both sides must have the same type. On `Dec` they compare values, so `1.5 == 1.50`. `Json` values cannot be compared; compare `json.to_str(a) == json.to_str(b)` instead.
- **Arithmetic.** `+ - * / %` work on two `Int` values. `+ - *` work on two `Dec` values; `/` and `%` on `Dec` are errors, because a quotient needs a number of places: use `dec.div(a, b, places)`. `Date` has no arithmetic operators: use `date.add_days`, `date.add_months` and `date.days_between`. `++` is only on `Str`.
- **Variant names are global.** Every enum variant name must be unique across the program and the built-ins (`Some None Ok Err NotFound Denied IoError NetError BadInput`). Variants are written unqualified: `Circle(2)`, not `Shape.Circle(2)`. A duplicate is an error (E0207).
- **Local type inference.** A `let` or `var` without a type takes the type of its initialiser. An initialiser whose type is not fully known (`[]`, `map.empty()`, `None`) needs an annotation (E0208).
- **Unused results.** An expression statement whose type is not `Unit` is an error (E0204). Discard on purpose with `let _ = expr;`.
- **Divergence.** `return`, `break` and `continue` have type `Never`, which can be used where any type is expected. A block whose last statement diverges has type `Never`.
- **`if` without `else`** is allowed only when the block has type `Unit` or `Never`.
- **`match`** must be exhaustive (E0203).
- **`?` operator.** On `Result<T, E>` inside a function returning `Result<U, E>` with exactly the same `E`, or on `Option<T>` inside a function returning `Option<U>`. Anything else is an error (E0202).
- **Function values.** A named top-level function may be used as a value where a function-type alias is expected (rule P-FnRef below). There are no lambdas or closures.
- **Constants** hold literals only.
- **There are no global variables.**

## 5. Permissions

### 5.1 Permission kinds

| Permission | Argument | Covers |
|---|---|---|
| `fs.read("P")` | path prefix | reading files, listing directories, checking existence under `P` |
| `fs.write("P")` | path prefix | creating, overwriting, appending and deleting files, and creating directories, under `P` |
| `net.connect("host:port")` | exact host and port | HTTP requests to that host and port |
| `env.read("NAME")` | exact variable name | reading that one environment variable |
| `clock` | none | reading wall-clock and monotonic time |
| `random` | none | random numbers |
| `stdout` | none | writing to standard output |
| `stdin` | none | reading standard input |

Any other permission name (`process.spawn`, `fs.delete`, `net.listen`, ...) is an error (E0310). `fs.write` does not imply `fs.read`.

A permission entry that fails E0306, E0309, E0310 or E0311 is reported once and then removed from the function's `needs` for all further checks. This avoids follow-on errors that repeat the same mistake. The program is still rejected.

### 5.2 Well-formed permission literals

A literal that is not in canonical form is an error (E0309). The diagnostic suggests the canonical form.

- **Path `P`:**
  - Either relative to the project root, written `.` or `./seg/seg...`, or absolute, written `/` or `/seg/seg...`.
  - A segment is non-empty, is not `.` or `..`, and contains no `/`, `\` or control character (including NUL).
  - No trailing `/` and no `//`.
  - A path whose lexical normal form climbs above the project root (for example `../x`) is an error (E0306). For absolute paths, climbing above `/` (for example `/../etc`) is also E0306, although POSIX would stay at `/`.
- **Host and port:**
  - `host:port`, where `host` is either a lowercase DNS name or a dotted IPv4 address.
  - A DNS name is labels of `[a-z0-9-]`, 1–63 characters each, not starting or ending with `-`, joined by `.`, with no trailing dot, at most 253 characters, and **its last label starts with a letter**.
  - A dotted IPv4 address is exactly four decimal numbers from 0 to 255 without leading zeros. Integer, hex and short forms (`2130706433`, `0x7f.0.0.1`, `127.1`) are neither IPv4 addresses nor DNS names under these rules, so they are rejected. Some resolvers would read them as addresses that the reviewer did not see.
  - `port` is `1`–`65535` with no leading zeros.
  - There are no wildcards, no IPv6 and no internationalised names in the MVP.
- **Env name:** `[A-Z_][A-Z0-9_]*`.

### 5.3 Coverage

Write `q ⊑ p` for "permission `q` is covered by permission `p`".

- `fs.read(Q) ⊑ fs.read(P)` iff `P` is a **path-component prefix** of `Q`. For example, `./data` covers `./data` and `./data/a/b`, but **not** `./database`. `.` covers every relative path and `/` covers every absolute path. Relative and absolute paths never cover each other.
- `fs.write` follows the same rule.
- `net.connect(h1:n1) ⊑ net.connect(h2:n2)` iff `h1 = h2` and `n1 = n2`. This is exact string equality after the canonical-form check, so `api.example.com.evil.io` is never covered by `api.example.com`.
- `env.read(A) ⊑ env.read(B)` iff `A = B`.
- Each nullary permission is covered only by itself.
- For sets: `S ⊑ T` iff for every `q` in `S` there is a `p` in `T` with `q ⊑ p`.

Let `needs(f)` be the set declared by function `f`; it is empty if there is no `needs` clause. Let `needs(F)` be the set declared by function-type alias `F`. Let `M` be the set granted by the manifest.

### 5.4 Rules

The judgement `N ⊢ e` means "expression `e` is permitted inside a function whose declared needs are `N`". Typing is checked alongside but omitted here.

```
(P-Call)     f is a top-level function      needs(f) ⊑ N      N ⊢ args
             ─────────────────────────────────────────────────────────────
             N ⊢ f(args)

(P-CallVal)  x : F (a function-type alias)      needs(F) ⊑ N      N ⊢ args
             ─────────────────────────────────────────────────────────────
             N ⊢ x(args)

(P-FnRef)    f used as a value where type F is expected
             params(f) = params(F)   ret(f) = ret(F)   needs(f) ⊑ needs(F)
             ─────────────────────────────────────────────────────────────
             N ⊢ f

(P-OpLit)    o is a standard-library operation of kind k
             the checked argument of o is a string literal s
             r = resource(o, s) is well formed       { k(r) } ⊑ N
             ─────────────────────────────────────────────────────────────
             N ⊢ o(args)

(P-OpDyn)    o is a standard-library operation of kind k
             the checked argument of o is not a string literal
             N contains at least one permission of kind k
             ─────────────────────────────────────────────────────────────
             N ⊢ o(args)      and the call is compiled with a run-time check
                              against G = { p ∈ N | kind(p) = k }

(P-OpNull)   o is a standard-library operation of nullary kind k      k ∈ N
             ─────────────────────────────────────────────────────────────
             N ⊢ o(args)

(M-Main)     needs(main) ⊑ M

(M-All)      for every function f other than main:  needs(f) ⊑ M
             for every alias F:                     needs(F) ⊑ M
```

Details of the rules:

- `resource(o, s)` depends on the operation:
  - **fs operations:** the **lexical normal form** of `s`. The literal must start with `./` or `/` or be `.`. Repeated `/` and `.` segments are removed and `..` segments are resolved lexically. A result that climbs above the root is an error (E0306).
  - **net operations:** `s` is parsed as an `http://` or `https://` URL (section 7.4). An invalid URL is an error (E0312). The resource is the URL's `host:port`.
  - **env operations:** `s` itself.
- **"String literal" means exactly that.** No constant folding is done. `"./data/" ++ name` is dynamic and goes through P-OpDyn. So is a parenthesised literal such as `("./x")`.
- **E0301 for a dynamic argument** lists the bare kind, for example `fs.read`, in `missing_permissions`, because no single resource can be named.
- **Function types and `needs`.** Two function types unify only if their `needs` are equivalent: each covers the other.
  - P-FnRef is the only place where a function may need less than its type. It applies when a named top-level function is used as a value and a function type is expected.
  - "Expected" covers: call arguments, annotated `let` and `var`, struct fields, `return`, the function body's final value, and the branches of an `if` or `match`, block tails and parentheses in those positions.
  - Everywhere else a function value keeps its own needs. In particular, `let m: Option<Logger> = Some(silent)` is rejected even when `silent` needs nothing; write `let f: Logger = silent;` first.
  - This keeps generic types such as `List<T>` and `Option<T>` from widening authority. See [soundness-notes.md](soundness-notes.md).
- **P-OpLit literals are still checked at run time.** A static path can still meet a symlink, and the runtime checks every operation regardless (section 7).
- **Recursion.** Checking is modular: each function body is checked against its own declared `needs`, and calls are checked against the callee's declared `needs`. Nothing is inferred, so direct and mutual recursion need no special treatment.
- **Function values** cannot widen authority. A function stored in or passed as type `F` was checked by P-FnRef to need no more than `needs(F)`, and every call through `F` is checked by P-CallVal.
- **M-All also covers functions that are never called.** Dead code that asks for more than the manifest is an error (E0308). This keeps every permission request in the source visible to the reviewer.

### 5.5 The manifest: `kavach.toml`

The manifest sits in the project root. That directory is the root for every relative path.

```toml
[package]
name = "word-count"

[permissions]
fs_read = ["./data"]
fs_write = ["./out"]
net_connect = ["localhost:8080"]
env_read = ["APP_MODE"]
clock = false
random = false
stdout = true
stdin = false
```

- `[package]` with a non-empty `name` is required. `[permissions]` may be omitted, which grants nothing.
- Every key in `[permissions]` is optional. The default is an empty list or `false`.
- Unknown sections, unknown keys, wrong value types, invalid TOML, and a missing `kavach.toml` are all E0401.
- Ordinary TOML spellings are accepted, for example `permissions = { stdout = true }`.
- List entries use the same canonical forms as `needs` literals (section 5.2). A bad entry is reported with E0309 or E0306, pointing into `kavach.toml`.
- The manifest is written and approved by a human. Tools, including `kavach-agent`, never write it.
- When M-Main fails, a single diagnostic points at the first uncovered entry of `main`'s needs clause. It lists every permission of `main` that the manifest does not cover, as a diff:

```
error[E0307]: main needs permissions that kavach.toml does not grant
 --> main.kv:2:40
  |
2 | fn main() -> Result<Unit, Error> needs fs.write("."), stdout {
  |                                        ^^^^^^^^^^^^^
  = call chain: main
  = missing: fs.write(".")
  = kavach.toml grants:   fs.write("./out"), stdout
  = main needs:           fs.write("."), stdout
  = missing from kavach.toml:
  = +   fs_write = ["."]
  = help: narrow main's needs clause to what kavach.toml grants; only a human reviewer changes kavach.toml
```

### 5.6 Dependencies

`[dependencies]` names local packages; each resolves only through `kavach.lock` (SHA-256 of the package's `kavach.toml` and `lib.kv`) and is checked against its own manifest as a permission ceiling. Details: [packages.md](packages.md).

## 6. Standard library

All functions are called as `module.name(args)`. Functions with no permission column are pure.

| Function | Type | Needs | Checked argument |
|---|---|---|---|
| `str.len(s)` | `Str -> Int` | | |
| `str.concat(a, b)` | `Str, Str -> Str` (same as `a ++ b`) | | |
| `str.contains(s, sub)` | `Str, Str -> Bool` | | |
| `str.starts_with(s, p)` | `Str, Str -> Bool` | | |
| `str.ends_with(s, p)` | `Str, Str -> Bool` | | |
| `str.split(s, sep)` | `Str, Str -> List<Str>` | | |
| `str.lines(s)` | `Str -> List<Str>`, splits on `\n` and drops one trailing empty line | | |
| `str.words(s)` | `Str -> List<Str>`, splits on runs of whitespace and drops empty words | | |
| `str.trim(s)` | `Str -> Str` | | |
| `str.upper(s)` and `str.lower(s)` | `Str -> Str` | | |
| `str.join(xs, sep)` | `List<Str>, Str -> Str` | | |
| `str.slice(s, from, to)` | `Str, Int, Int -> Option<Str>` | | |
| `int.to_str(n)` | `Int -> Str` | | |
| `int.parse(s)` | `Str -> Result<Int, Error>` | | |
| `dec.parse(s)` | `Str -> Result<Dec, Error>` | | |
| `dec.to_str(d)` | `Dec -> Str` | | |
| `dec.from_int(n)` | `Int -> Dec` | | |
| `dec.to_int(d)` | `Dec -> Int`, dropping the decimals (rounds toward zero) | | |
| `dec.round(d, places)` | `Dec, Int -> Dec` | | |
| `dec.div(a, b, places)` | `Dec, Dec, Int -> Dec` | | |
| `dec.abs(d)` | `Dec -> Dec` | | |
| `csv.parse(text)` | `Str -> Result<List<List<Str>>, Error>` | | |
| `csv.parse_sep(text, sep)` | `Str, Str -> Result<List<List<Str>>, Error>` | | |
| `csv.records(text)` | `Str -> Result<List<Map<Str, Str>>, Error>`, one map per row after the header | | |
| `csv.records_sep(text, sep)` | `Str, Str -> Result<List<Map<Str, Str>>, Error>` | | |
| `csv.to_str(rows)` | `List<List<Str>> -> Str` | | |
| `date.parse(s)` | `Str -> Result<Date, Error>`, for `YYYY-MM-DD` | | |
| `date.to_str(d)` | `Date -> Str`, as `YYYY-MM-DD` | | |
| `date.new(year, month, day)` | `Int, Int, Int -> Result<Date, Error>` | | |
| `date.year(d)`, `date.month(d)`, `date.day(d)` | `Date -> Int` | | |
| `date.weekday(d)` | `Date -> Int`, 1 for Monday to 7 for Sunday | | |
| `date.add_days(d, n)` | `Date, Int -> Date` | | |
| `date.add_months(d, n)` | `Date, Int -> Date` | | |
| `date.days_between(a, b)` | `Date, Date -> Int`, the days from `a` to `b` | | |
| `date.from_ms(ms)` | `Int -> Date`, the UTC date of a Unix time in milliseconds | | |
| `date.to_ms(d)` | `Date -> Int`, midnight UTC as Unix milliseconds | | |
| `date.parse_datetime(s)` | `Str -> Result<Int, Error>`, an RFC 3339 timestamp as Unix milliseconds | | |
| `date.format_datetime(ms)` | `Int -> Str`, Unix milliseconds as an RFC 3339 timestamp in UTC | | |
| `json.parse(text)` | `Str -> Result<Json, Error>` | | |
| `json.to_str(j)` | `Json -> Str`, on one line | | |
| `json.pretty(j)` | `Json -> Str`, indented by two spaces | | |
| `json.get(j, key)` | `Json, Str -> Result<Json, Error>` | | |
| `json.at(j, i)` | `Json, Int -> Result<Json, Error>` | | |
| `json.has(j, key)` | `Json, Str -> Bool` | | |
| `json.kind(j)` | `Json -> Str`: `null`, `boolean`, `number`, `string`, `array` or `object` | | |
| `json.as_str(j)` | `Json -> Result<Str, Error>` | | |
| `json.as_int(j)` | `Json -> Result<Int, Error>` | | |
| `json.as_dec(j)` | `Json -> Result<Dec, Error>` | | |
| `json.as_bool(j)` | `Json -> Result<Bool, Error>` | | |
| `json.as_list(j)` | `Json -> Result<List<Json>, Error>` | | |
| `json.as_map(j)` | `Json -> Result<Map<Str, Json>, Error>` | | |
| `json.null()` | `-> Json` | | |
| `json.bool(b)`, `json.int(n)`, `json.dec(d)`, `json.string(s)` | `Bool`, `Int`, `Dec` or `Str` `-> Json` | | |
| `json.array(xs)` | `List<Json> -> Json` | | |
| `json.object(m)` | `Map<Str, Json> -> Json` | | |
| `list.len(xs)` | `List<T> -> Int` | | |
| `list.get(xs, i)` | `List<T>, Int -> Option<T>` | | |
| `list.push(xs, x)` | `List<T>, T -> List<T>` | | |
| `list.concat(a, b)` | `List<T>, List<T> -> List<T>` | | |
| `list.range(from, to)` | `Int, Int -> List<Int>`, half-open | | |
| `list.sort(xs)` | `List<T> -> List<T>`, where `T` is `Int`, `Str`, `Dec` or `Date` | | |
| `list.reverse(xs)` | `List<T> -> List<T>` | | |
| `map.empty()` | `-> Map<K, V>` | | |
| `map.get(m, k)` | `Map<K, V>, K -> Option<V>` | | |
| `map.set(m, k, v)` | `Map<K, V>, K, V -> Map<K, V>` | | |
| `map.has(m, k)` | `Map<K, V>, K -> Bool` | | |
| `map.remove(m, k)` | `Map<K, V>, K -> Map<K, V>` | | |
| `map.keys(m)` | `Map<K, V> -> List<K>`, sorted | | |
| `fs.read_text(path)` | `Str -> Result<Str, Error>` | `fs.read` | `path` |
| `fs.exists(path)` | `Str -> Result<Bool, Error>` | `fs.read` | `path` |
| `fs.is_dir(path)` | `Str -> Result<Bool, Error>` | `fs.read` | `path` |
| `fs.list_dir(path)` | `Str -> Result<List<Str>, Error>`, sorted names | `fs.read` | `path` |
| `fs.write_text(path, s)` | `Str, Str -> Result<Unit, Error>` | `fs.write` | `path` |
| `fs.append_text(path, s)` | `Str, Str -> Result<Unit, Error>` | `fs.write` | `path` |
| `fs.create_dir(path)` | `Str -> Result<Unit, Error>` | `fs.write` | `path` |
| `fs.remove_file(path)` | `Str -> Result<Unit, Error>` | `fs.write` | `path` |
| `net.http_get(url)` | `Str -> Result<HttpResponse, Error>` | `net.connect` | `url` |
| `net.http_post(url, body)` | `Str, Str -> Result<HttpResponse, Error>` | `net.connect` | `url` |
| `net.request(method, url, headers, body)` | `Str, Str, Map<Str, Str>, Str -> Result<HttpResponse, Error>` | `net.connect` | `url` |
| `env.get(name)` | `Str -> Option<Str>` | `env.read` | `name` |
| `clock.now_ms()` | `-> Int`, Unix epoch milliseconds | `clock` | |
| `clock.monotonic_ms()` | `-> Int` | `clock` | |
| `random.int(lo, hi)` | `Int, Int -> Int`, inclusive range | `random` | |
| `stdout.print(s)` and `stdout.println(s)` | `Str -> Unit` | `stdout` | |
| `stdin.read_line()` | `-> Option<Str>` | `stdin` | |
| `stdin.read_all()` | `-> Str` | `stdin` | |

The library deliberately leaves out: symlink creation, hard links, rename, chmod, process spawning, sockets other than HTTP, listening sockets, DNS lookups, environment enumeration, writing environment variables, current-directory changes, and command-line arguments.

**`main`** has the type `fn main() -> Unit` or `fn main() -> Result<Unit, Error>`, with any `needs` clause allowed by M-Main. Exit codes:

| Code | Meaning |
|---|---|
| 0 | `main` returned normally or returned `Ok(())`. |
| 1 | `main` returned `Err(e)`. The runtime prints `e` to stderr. |
| 2 | Trap (section 8). |
| 3 | The runtime refused to start: invalid manifest, invalid module, a missing granted directory, or an import that is not granted. |

`kavach run` adds three codes of its own: 4 when the program does not pass `kavach check`, 64 for a usage error or an unreadable file, and 70 for an internal code-generation error, which is a compiler bug.

**Library details:**

- **`int.parse`** accepts an optional `+` or `-` followed by ASCII digits and nothing else, no surrounding spaces. It fails with `BadInput("invalid integer: <s>")`, including on overflow.
- **`fs.exists` and `fs.is_dir`** return `Ok(false)` when the path does not exist. They still return `Denied` when the path is not permitted.
- **`stdin.read_line`** returns the next line without its `\n`, or `None` at end of input. Invalid UTF-8 is replaced with U+FFFD, and so is invalid UTF-8 in `stdin.read_all`.
- **`str.len` and `str.slice`** count Unicode scalar values, not bytes. `str.slice(s, from, to)` is `Some` exactly when `0 <= from <= to <= str.len(s)`.
- **`str.upper` and `str.lower`** map each character independently with the Unicode default case mapping, so one character can become several (`ß` becomes `SS`). There is no context-sensitive rule such as final sigma.
- **`str.split`** with an empty separator splits between every character and includes an empty string at both ends.
- **`list.sort` and `map.keys`** order strings bytewise.
- **Decimal places.** `a + b` and `a - b` have as many places as the operand with more. `a * b` has the sum of the operands' places; if that is more than 18, the product is rounded to 18.
- **Decimal rounding** is half away from zero: `2.5` rounds to `3` and `-2.5` to `-3`. `dec.round(d, places)` gives exactly `places` places, adding zeros if needed, so `dec.round(12.0, 2)` is `12.00`. `dec.div(a, b, places)` gives the quotient rounded to exactly `places` places. `places` must be from 0 to 18.
- **`dec.to_str`** writes plain notation with the value's places and no exponent, such as `-0.50`. Zero has no sign.
- **`csv.parse`** reads RFC 4180 text. Fields are separated by `,` and rows end with `\n` or `\r\n`. A field in double quotes may hold separators and line breaks, and `""` inside it stands for one quote. Blank lines are skipped, a leading byte-order mark is dropped, and rows may have different numbers of fields. It is lenient where files often break the RFC: a quote inside an unquoted field is kept, and text after a closing quote is added to the field. An unclosed quote fails with `BadInput("csv: unterminated quote starting on line N")`.
- **`csv.parse_sep` and `csv.records_sep`** take the separator as a one-character string, such as `";"` or `"\t"`. It must be ASCII and not a quote or a line break; anything else fails with `BadInput`.
- **`csv.records`** takes the first row as the field names and returns one map per later row. It fails with `BadInput` when a row has a different number of fields from the header, naming the line, or when the header repeats a name. Values stay text: convert them with `int.parse` or `dec.parse`.
- **`csv.to_str`** writes each row followed by `\n`, with fields separated by `,`. It quotes a field that contains `,`, `"`, `\r` or `\n`, doubling its quotes, and a row made of one empty field, so `csv.parse` reads back the same rows. A row with no fields is written as an empty line, which `csv.parse` skips.
- **`date.parse`** accepts exactly `YYYY-MM-DD` with a real date, such as `2024-02-29`, and fails with `BadInput("invalid date: <s> (expected YYYY-MM-DD)")`. `date.new` fails with `BadInput("invalid date: year Y, month M, day D")`.
- **`date.add_months`** keeps the day of the month when it can and otherwise uses the month's last day, so a month after 2024-01-31 is 2024-02-29. `date.days_between(a, b)` is negative when `b` is earlier than `a`.
- **Timestamps are `Int` Unix milliseconds in UTC**, like `clock.now_ms()`. `date.parse_datetime` accepts `YYYY-MM-DD`, then `T`, `t` or a space, then `HH:MM:SS`, an optional fraction of 1 to 9 digits, and `Z`, `z` or an offset such as `+05:30`. A time without a zone is rejected, because its meaning depends on where it was written. Digits after the third of the fraction are dropped, not rounded. The error is `BadInput("invalid date and time: <s> (expected YYYY-MM-DDTHH:MM:SS with Z or an offset such as +05:30)")`. `date.format_datetime` always writes milliseconds and `Z`, such as `2024-03-15T10:30:00.123Z`.
- **`json.parse`** follows RFC 8259 strictly, except that it ignores a leading byte-order mark. It fails with `BadInput("json: <problem> at line L, column C")`, where the column counts characters. The problems are `expected a value`, `invalid number`, `invalid escape`, `control character in string`, `unterminated string`, `expected a string key`, ``expected `:` ``, ``expected `,` or `]` ``, ``expected `,` or `}` ``, `unexpected text after the value` and `nesting deeper than 128 levels`. A `\u` escape for a UTF-16 surrogate must be one half of a valid pair. When an object repeats a key, the last value wins.
- **JSON numbers keep their text.** `json.parse` accepts any JSON number, and `json.to_str` writes it back exactly as written, so `12.50` and `1E+400` survive a round trip. `json.as_dec` fails when the number needs more than 38 digits or 18 places. `json.as_int` fails when the number is not whole or does not fit an `Int`; `3.0` and `3e2` count as whole. `json.int` and `json.dec` write numbers as `int.to_str` and `dec.to_str` do.
- **JSON objects are maps**, so `json.to_str` and `json.pretty` write their keys in sorted order, bytewise. Strings are written as UTF-8 with `"`, `\` and characters below U+0020 escaped: `\n`, `\r`, `\t`, `\b` and `\f` by name, the rest as `\u00XX`. `json.pretty` puts each element on its own line, indents two spaces per level, writes empty arrays and objects as `[]` and `{}`, and adds no final newline.
- **JSON accessors fail with `BadInput`** naming what they found, such as `json: expected a string, found a number`, ``json: field `name` is missing`` or `json: index 3 is out of range for an array of length 2`. `json.has` is `false` for anything that is not an object.
- **JSON nesting** is limited to 128 levels of arrays and objects. Text nested deeper fails to parse, and `json.array` or `json.object` traps if it would build a deeper value.
- **`dec.parse`** accepts an optional `+` or `-`, digits with at most one `.` and at least one digit (`.5` and `5.` are allowed), and an optional exponent such as `e3` or `E-2`. There must be no spaces or thousands separators. The places are those written, adjusted by the exponent: `2.5E-3` is `0.0025` and `1.000e2` is `100.0`. It fails with `BadInput("invalid decimal: <s>")` for anything else, or when the value would need more than 18 places or 38 digits.

## 7. Runtime enforcement

The runtime (`kavach-run`) executes a compiled `.wasm` module in Wasmtime. **It does not trust the module.** It enforces the manifest on every operation, as if the module had been written by hand by an attacker.

### 7.1 No ambient authority

- **No WASI.** The module gets no WASI imports: no preopens, no sockets, no environment, no clocks, no random.
- **Kavach imports only.** The only imports offered are Kavach host functions in the import module `kavach`.
- **Imports follow the manifest.** Host functions are linked only for the permission kinds that the manifest grants. A module that imports a host function for an ungranted kind fails to instantiate (exit 3).
- **Unknown imports fail.** A module that imports anything else fails to instantiate (exit 3).

### 7.2 Calling convention

Every resource-checked host function receives the resource string (path, URL or env name) and a **candidate grant list**: the `needs` entries of the calling Kavach function for that kind, serialised by the compiler. The host treats both as untrusted input:

1. Parse every candidate. Discard any candidate that is malformed or not covered by the manifest.
2. Check the resource as described below against the remaining candidates.
3. If no candidate covers the resource, return `Err(Denied(...))` to the guest. The operation is not performed.

**Encoding.** The candidate list is a string literal with one needs entry per line, for example `./data\n./out`. For a literal resource the compiler passes the normalised form it checked. Every value crosses the boundary as one `i64`: integers directly, strings as pointers into the runtime library's memory. The full layout of values, the import list and the variant tags are in [runtime.md](runtime.md).

As a result, a correct compiler gives per-function precision: a helper with `fs.read("./data")` cannot read `./secrets` even if the manifest grants it. A buggy compiler or a hand-crafted module can, at worst, use anything in the **manifest**, never more. See section 9.

### 7.3 Files

At startup, the runtime opens a directory handle (cap-std `Dir`) for every `fs_read` and `fs_write` grant, relative to the project root. A grant that does not exist, or that is not a directory and not a regular file, stops startup (exit 3).

For each file operation with path `p`:

1. **Reject** `p` with `Denied` if:
   - it is empty, contains NUL or `\`, or is not valid UTF-8;
   - it does not start with `./` or `/` and is not `.`;
   - any segment is `..`.

   This is stricter than the compiler, which resolves `..` lexically in literals: at run time any `..` is refused.
2. **Normalise** by removing `.` segments and repeated `/`.
3. **Choose** the longest candidate `P` (already filtered to the manifest) that is a path-component prefix of `p`. If there is none, return `Denied`.
4. **Open `P`.** Take the manifest grant `G` that covers `P` and open `P` relative to `G`'s handle with cap-std, which refuses any resolution, including through symlinks, that leaves `G`.
5. **Open the rest.** Open the remainder of `p` relative to the `P` handle with cap-std, which refuses any resolution that leaves `P`. A symlink inside `P` that points elsewhere inside `G`, but outside `P`, is refused.
6. **File grants.** If `P` names a regular file rather than a directory, `p` must equal `P`. The file is opened from its parent's handle **without following a symlink** in the final component.

The runtime never creates symlinks or hard links, and the language has no operation that does.

### 7.4 Network

URL rules, applied by both the compiler (for literals) and the runtime (always):

- `http://host[:port][/path][?query]` or `https://host[:port][/path][?query]`.
- `host` follows section 5.2 and is lowercased before comparison.
- The default port is 80 for `http://` and 443 for `https://`. The permission always names the port, so `https://api.example.com/v1` needs `net.connect("api.example.com:443")`.
- The scheme is exactly `http://` or `https://` in lowercase.
- **Rejected:**
  - userinfo (`user@`), fragments (`#`), other schemes and IPv6 literals;
  - empty hosts, percent-encoding in the host, trailing dots, and empty or out-of-range ports;
  - **anywhere in the URL:** a backslash, a space, a control character or a non-ASCII character. Some parsers treat `\` as `/`, and line breaks could inject headers.
- A query without a path, `http://h?q`, gets the path `/`.
- The compiler and the runtime both use the one implementation, `kavach_perm::parse_url`.

For each request:

1. **Check the method and headers.** The method is one of `GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE` and `OPTIONS`, in capitals. A request has at most 100 headers. Header names must be HTTP tokens, and values must not contain control characters other than tab, so a value can't add a header or end the request early. The runtime sets `Host`, `Content-Length` and `Connection` itself and refuses them in the guest's headers, together with `Transfer-Encoding`, `TE`, `Trailer`, `Upgrade`, `Keep-Alive` and `Proxy-Connection`. A refused method or header returns `Err(BadInput(...))` before any connection is made.
2. Parse the URL as above. A malformed URL returns `Err(BadInput(...))`.
3. Compare `host:port` exactly against the filtered candidates. If there is no match, return `Denied`.
4. **The runtime resolves the name itself** with the system resolver and connects to a resolved address. The guest never sees or chooses an IP. Proxy settings such as `HTTPS_PROXY` are ignored.
5. **TLS.** For `https://` the runtime uses rustls with the Mozilla root certificates built into the binary (the `webpki-roots` crate). It checks the certificate chain and that the certificate is valid for the host. It offers TLS 1.3 and 1.2 and prefers a post-quantum hybrid key exchange. It never reads the system certificate store or variables such as `SSL_CERT_FILE`, so a run doesn't depend on how the machine is set up. A failed check returns `NetError`.
6. **Request shape.** The runtime sends one HTTP/1.1 request with these headers:
   - `Host: host[:port]`, with the port only when it isn't the scheme's default;
   - `Connection: close`;
   - `User-Agent: kavach`, unless the guest sets one;
   - the guest's own headers.

   When there is a body, or the method is `POST`, `PUT` or `PATCH`, it also adds `Content-Length` and, unless the guest sets one, `Content-Type: text/plain; charset=utf-8`. `net.http_get(url)` is `net.request("GET", url, map.empty(), "")`, and `net.http_post(url, body)` is `net.request("POST", url, map.empty(), body)`.
7. **Response.**
   - `status` is the status code.
   - `body` is the body as text, with invalid UTF-8 replaced by U+FFFD. Chunked bodies are decoded. HEAD responses and 1xx, 204 and 304 responses have an empty body.
   - `headers` maps each header name, lowercased, to its value. A header sent more than once has its values joined with `, `.
   - A body that ends only when the connection closes is accepted over TLS only if the server ends TLS with `close_notify`. Otherwise an attacker could have cut it short, so the request returns `NetError`.
8. **Redirects are not followed.** A 3xx response is returned to the guest as is, with its `location` header. Following it is a new request that needs its own permission.
9. **Limits:** response bodies are capped (default 16 MiB) and requests have a timeout (default 10 s). Exceeding either returns `NetError`.

Wasmtime's WASI socket check sees only IP addresses, which is why Kavach does not use WASI sockets (see [prior-art.md](prior-art.md)).

### 7.5 Environment, clock, random, stdio

- **Environment.** At startup the runtime copies exactly the variables named in `env_read` from its own environment. `env.get` returns `None` for any name that is not in both the filtered candidates and that copy.
- **`clock`, `random`, `stdout`, `stdin`** are provided only if granted. `random` is seeded from the OS, or from `--seed N` for reproducible runs.

### 7.6 Resource limits

The defaults are below, and the runtime can change them. Exceeding a limit traps (exit 2).

| Limit | Default |
|---|---|
| Linear memory | 256 MiB |
| Wasm stack | 1 MiB |
| Wall-clock time | 10 s, through epoch interruption |
| Total bytes written to stdout | 16 MiB |

## 8. Traps

A trap ends the program immediately with exit code 2 and a message on stderr. Traps cannot be caught; Kavach has no exceptions. The causes are:

- integer overflow in `+ - *`, and `-` applied to `i64::MIN`;
- a `Dec` result with more than 38 digits (`decimal overflow`), and `dec.to_int` of a value outside the `Int` range;
- `dec.div` by zero, and `dec.round` or `dec.div` with places outside 0 to 18;
- `json.array` or `json.object` building a value nested deeper than 128 levels;
- a `date` function whose result falls outside the years 1 to 9999 (`date out of range`);
- division or remainder by zero, and `i64::MIN / -1` (`i64::MIN % -1` is 0);
- `random.int(lo, hi)` with `lo > hi`;
- a host function given a malformed value, which only a hand-written module can do;
- exhausting the stack, memory, time or output limits.

There is no indexing syntax. `list.get` and `str.slice` return `Option`, so out-of-bounds access is not a trap. **Permission denials are not traps.** They return `Err(Denied(...))` so that programs fail safely and can report the denial.

## 9. What is and is not guaranteed

### Guaranteed, if the compiler and runtime are correct

- **Per function.** No function performs an operation outside its declared `needs`.
- **Whole program.** No operation outside `kavach.toml` takes place.

### Guaranteed even if the compiler is wrong, provided the runtime and its dependencies are correct

No operation outside `kavach.toml` takes place. Per-function precision is **not** guaranteed in this case, because the candidate list comes from the module.

### Not guaranteed

1. **Correct logic.** A program can compute the wrong answer, delete the wrong file inside `./out`, or send wrong data to an allowed host.
2. **Information flow within grants.** A program granted `env.read("API_KEY")` and `net.connect("api.example.com:80")` can send the key to `api.example.com`. Data read from a granted file can be printed to stdout. Kavach controls *where* a program may reach, not *what* it sends there.
3. **Prompt injection in data.** Instructions hidden in a data file can change what the program (or the model writing it) does. They cannot add permissions.
4. **Denial of service within limits.** A program can use CPU until the time limit, memory up to the memory limit, fill the disk inside a write grant, or send many requests to a granted host.
5. **Timing and other side channels.**
6. **DNS.** A granted name resolves to whatever DNS returns, including private addresses (DNS rebinding against a granted name). The human granted the name, not an address. Over `https://` the connection still fails unless the server holds a valid certificate for the granted name, so rebinding reaches only servers that can prove that name; plain `http://` has no such check.
7. **Pre-existing hard links.** A hard link inside a granted directory that points to a file elsewhere was created outside Kavach and cannot be told apart from a normal file.
8. **Files changed by other processes** during a run.
9. **Over-broad manifests.** `fs.read(".")` grants `./.env` too. The manifest is honoured as written.
10. **Bugs in the trusted computing base:** Wasmtime, cap-std, the Kavach runtime host functions, the Rust standard library, and the OS.
11. **Case-insensitive and normalisation-insensitive file systems** (the macOS default). Checks are case-sensitive on strings, so `./Data/x` is rejected under a grant of `./data` even though it names the same directory. This causes false rejections only, never extra access, because the open always starts from the granted directory's handle.
12. **Phase scope.** No formal proof is given for the checker or runtime. [soundness-notes.md](soundness-notes.md) (Phase 2) lists every assumption.

## 10. Canonical formatting

`kavach fmt` prints a program in a single canonical form. `format(parse(x))` is a fixed point: formatting formatted code changes nothing.

- 4-space indentation, `{` on the same line, one statement per line, a single space around binary operators and after commas.
- Items are separated by exactly one blank line. Blank lines inside blocks are collapsed to at most one.
- A `needs` clause stays on the signature line. If the line exceeds 100 columns, each permission goes on its own line, indented 4 spaces, with a trailing comma.
- Multi-line argument lists, list literals and match arms use trailing commas. Single-line ones do not.
- Comments are kept and attached to the following item or statement, or to the end of the line where they appear.
- The formatter never changes meaning, never reorders items and never adds or removes parentheses.

`kavach check` accepts non-canonical whitespace. `kavach fmt --check` exits non-zero if a file is not canonical. The agent loop always formats before checking. Non-canonical **tokens** (wrong identifier case, non-canonical permission literals) are errors, not formatting issues.

## 11. Diagnostics

`kavach check --json` prints one JSON object per diagnostic:

```json
{
  "code": "E0302",
  "kind": "perm.call_exceeds_caller",
  "severity": "error",
  "span": { "file": "main.kv", "line": 7, "column": 11, "end_line": 7, "end_column": 20 },
  "message": "main calls api_key, which needs env.read(\"API_KEY\"), but the needs clause of main does not cover it",
  "missing_permissions": ["env.read(\"API_KEY\")"],
  "call_chain": ["main", "api_key"],
  "notes": [],
  "suggestion": "add env.read(\"API_KEY\") to the needs clause of main, or remove the call"
}
```

Lines and columns are 1-based. Columns count Unicode scalar values.

| Code | Kind | Meaning |
|---|---|---|
| E0101 | `syntax.unexpected_token` | Unexpected token |
| E0102 | `syntax.mixed_operators` | Different binary operators, or a non-associative operator, chained without parentheses |
| E0103 | `syntax.identifier_case` | Identifier uses the wrong case for what it declares |
| E0104 | `syntax.bad_literal` | Bad escape, an integer out of range, or an unterminated string |
| E0201 | `type.unknown_name` | Unknown variable, function, type or module function |
| E0202 | `type.mismatch` | Type mismatch, including misuse of `?` |
| E0203 | `type.non_exhaustive_match` | `match` does not cover every case |
| E0204 | `type.unused_result` | Non-`Unit` value discarded without `let _` |
| E0205 | `type.assign_immutable` | Assignment to a `let` binding or a parameter |
| E0206 | `type.missing_return` | Function body type does not match the declared return type |
| E0207 | `type.duplicate_name` | Duplicate item, field or variant name |
| E0208 | `type.annotation_needed` | Initialiser type is not fully known |
| E0301 | `perm.undeclared_operation` | Operation of a kind the function does not declare at all |
| E0302 | `perm.call_exceeds_caller` | Callee needs a permission the caller lacks |
| E0303 | `perm.fn_value_exceeds_type` | Function used as a value needs more than its function type allows |
| E0304 | `perm.fn_type_exceeds_caller` | Calling a function value whose type needs more than the caller has |
| E0305 | `perm.literal_outside_grant` | Literal path, URL or env name not covered by the function's declared permissions |
| E0306 | `perm.path_escapes_root` | Path climbs above the project root |
| E0307 | `manifest.main_exceeds` | `main` needs permissions the manifest does not grant |
| E0308 | `manifest.function_exceeds` | A function or alias other than `main` needs permissions the manifest does not grant |
| E0309 | `perm.non_canonical_literal` | Malformed or non-canonical permission literal |
| E0310 | `perm.unknown_kind` | Unknown permission kind |
| E0311 | `perm.non_literal_argument` | Permission argument is not a string literal |
| E0312 | `perm.invalid_url` | Literal URL is malformed or uses a forbidden feature |
| E0401 | `manifest.invalid` | `kavach.toml` is missing, malformed or has unknown keys |
| E0501 | `promise.does_not_hold` | An `example` evaluated to `false`, trapped or timed out |

When a check can attribute an error to a call chain, `call_chain` lists the functions from the outermost caller being checked to the function whose declared needs are exceeded.

## 12. Execution model

- Single-threaded. No concurrency, no async.
- Values are immutable. `var` bindings can be reassigned; they are never shared.
- **Memory** is managed by a bump allocator in linear memory, with no garbage collector. This is adequate for short-lived programs and is bounded by the memory limit. A collector is out of scope for the MVP.
- **Determinism.** Given the same inputs, environment, files, server responses and `--seed`, a program produces the same output, except for values read from `clock`. `Map` iteration is sorted and `fs.list_dir` is sorted.

## 13. Examples

An `example` is a promise about the program's functions that a machine can check:

```
example "no fee when paid on time" {
    late_fee(50000, 0) == 0
}
```

- The description must be unique in the program (E0207).
- The block must have type `Bool` (E0202). It may use `let`, `var`, loops and `return`, as a function body does.
- An example has no `needs` clause, so it may not use a permission or call a function that needs one (E0301, E0302). Examples are pure and safe to run on every change.
- Examples are checked with the rest of the program, and are never compiled into the program's WebAssembly.
- Once the program checks, `kavach check`, `kavach-agent` and the MCP server's `kavach_check` run every example in the reference interpreter. One that evaluates to `false`, traps, or runs for more than 10 seconds is error E0501. When the block ends in a comparison, the message gives both sides' values. The MCP server's `kavach_run` refuses to run a program with an E0501. `kavach run`, which a person starts, does not run the examples.
- `kavach review` runs them too, together with the old versions of examples that a change removed or edited. See [review.md](review.md).
- A package's `lib.kv` may contain examples. They are checked with the package, and dropped when the package is linked into a program.
