# Soundness notes (Phases 2 and 3)

This note says exactly what the permission checker guarantees, the argument for it, every assumption that argument rests on, and what the runtime (Phase 3) must do for the guarantee to hold when a program runs. There is no machine-checked proof. Each assumption is backed by a test or listed as an open obligation.

## 1. The claim

Let `M` be the permissions granted by `kavach.toml`.

> If `kavach check` reports no diagnostics, then every standard-library operation that can execute is either:
> - **(a)** covered by the `needs` of the function whose body contains it, and therefore by `M`; or
> - **(b)** a call whose checked argument is not a string literal. The function that makes such a call declares at least one permission of the operation's kind, and the runtime check against those permissions decides the call.

This is what spec section 9 calls "guaranteed, if the compiler and runtime are correct". Case (b) is only as strong as the runtime check, which is Phase 3 work (section 6).

## 2. The argument

### 2.1 Definitions

- `needs(f)` is the list of valid entries in `f`'s needs clause. Invalid entries are removed, but the program is then rejected, so the removal never matters for an accepted program.
- A function type alias `F` carries `needs(F)`. A constant initialiser is checked with empty needs.
- `q ⊑ p` is coverage (spec 5.3). It is lifted to sets: `S ⊑ T` iff every element of `S` is covered by some element of `T`.

### 2.2 Lemma 1: coverage is a preorder

`⊑` is reflexive and transitive. On canonical paths it is also antisymmetric.

- Hosts, ports and environment names are compared by string equality, which is trivially a preorder.
- Paths are compared by whole-component prefix. This is a preorder, and on canonical paths it is a partial order.

Tests: `kavach-perm/tests/props.rs`, in `coverage_is_a_partial_order` and `coverage_matches_component_model`, with 4,096 random cases each. The second checks the implementation against an independent string model, `q == p || q starts with p + "/"`.

### 2.3 Lemma 2: literal operations

For `o(lit, ...)` in the body of `f`, the checker computes `r = resource(o, lit)` and requires `{r} ⊑ needs(f)`. If `r` cannot be computed, the program is rejected (E0306, E0309 or E0312).

`resource` is the same function the runtime will use (`kavach_perm::literal_resource`):

- **Paths** are reduced to their lexical normal form. A path that climbs above its root at any point is rejected. Test: `normalize_rejects_exactly_the_escapes` checks this against a step-by-step walk.
- **URLs** go through one strict parser. Its result round-trips. Test: `accepted_urls_are_well_formed`, plus the `perm` fuzz target.

### 2.4 Lemma 3: calls never gain authority

There are only two ways to call a function:

- **P-Call (E0302).** `g(...)` in the body of `f`, where `g` is a top-level function, requires `needs(g) ⊑ needs(f)`.
- **P-CallVal (E0304).** `x(...)` where `x` has function type `F` (a local, a parameter, a struct field, a call result) requires `needs(F) ⊑ needs(f)`.

There is no other call form. In particular:

- Methods do not exist.
- Builtins are module calls, and each builtin that needs a permission is checked by P-Op. Test: `every_effectful_builtin_carries_its_permission` checks all 18 of them against the spec table.
- A local or parameter cannot be named after a module (E0207). A `fs.read_text(...)` call therefore always means the builtin.

### 2.5 Lemma 4: a function value never needs more than its type says

**Invariant.** Every value of static type `F` that holds the function `g` satisfies `needs(g) ⊑ needs(F)`.

The only way to create a function value is to name a top-level function `g` outside call position. The checker handles that name in one of two ways:

1. **There is an expected function type `E`.** This applies to:
   - call arguments,
   - annotated `let` and `var` bindings,
   - struct fields,
   - return values,
   - the branches of an `if` or `match`, block tails and parentheses in those positions.

   The value gets type `E` only if `needs(g) ⊑ needs(E)`. Otherwise the checker reports E0303.
2. **There is no expected type.** The value gets `g`'s own type, so `needs(F) = needs(g)`.

After that, values move only through **unification**. Unification treats two function types as equal only if their needs are equivalent: `A ⊑ B` and `B ⊑ A`.

That is the main design choice. Kavach has no subtyping on function types except at the moment a named function is turned into a value. As a result, generic containers (`List<T>`, `Option<T>`, `Map<K, V>`, struct fields, `Result<T, E>`) cannot be used to widen authority:

- unifying `T` with `fn() needs {}` and then with `fn() needs {net}` fails;
- no rule relaxes a type after it has been assigned to a value.

Tests: these escape tests in `crates/kavach-check/tests/escapes.rs`:
- `named_fn_into_weaker_type`
- `let_bound_fn_value_called`
- `return_powerful_fn_as_weaker_type`
- `push_into_list_of_weaker_type`
- `store_in_struct_of_weaker_type`
- `wrap_in_option_of_weaker_type`
- `mixed_list_literal`
- `alias_value_into_weaker_alias`
- the six `powerful_fn_in_*` tests

Mutation check: removing the needs comparison from the expected-type rule makes five of these fail.

### 2.6 Theorem

Take any execution of `main`. Look at the call stack `main = f0 → f1 → … → fk` at the moment an operation `o` executes in the body of `fk`.

1. Each frame was entered either by P-Call or by P-CallVal on a value of some type `F`.
   - By Lemma 3: `needs(f_{i+1}) ⊑ needs(f_i)` for P-Call.
   - By Lemmas 3 and 4: `needs(f_{i+1}) ⊑ needs(F) ⊑ needs(f_i)` for P-CallVal.
2. By Lemma 1 (transitivity), `needs(fk) ⊑ needs(main)`.
3. M-Main gives `needs(main) ⊑ M`, so `needs(fk) ⊑ M`.
4. By Lemma 2, either `o`'s resource is covered by `needs(fk)` (a literal), or `fk` declares the kind and the runtime check against `needs(fk)` decides (dynamic).

Recursion needs no special treatment. Each body is checked once against its own declared needs, and nothing is inferred.

M-All (E0308) is not needed for the theorem. It exists so that every permission request in the source fits what the reviewer approved, including dead code and function types.

## 3. What the argument assumes

| # | Assumption | Evidence |
|---|---|---|
| A1 | The parser builds the AST the source means: no operation is hidden or invented. | Proptest round trip (`roundtrip.rs`), golden tests, fuzzing the parser, checker and formatter together (`fuzz/fuzz_targets/parse.rs`). |
| A2 | The builtin table lists every effectful operation with the right kind and checked argument. | `every_effectful_builtin_carries_its_permission`. |
| A3 | Every call is P-Call, P-CallVal or a builtin. | By construction of `check.rs::call`. Each branch is covered by an escape test. |
| A4 | Coverage, path normalisation and URL parsing are correct. | `kavach-perm/tests/perm.rs` (13 tests), `props.rs` (7 properties), the `perm` fuzz target. |
| A5 | The type checker is sound for the non-permission part of the language: a value of static type `T` really has type `T`. | Phase 1 tests. Not proved. |
| A6 | The manifest the checker reads is the one the runtime reads. | Phase 3 obligation O1. |

## 4. Deliberate restrictions (safe programs that are rejected)

These are places where the checker is stricter than it needs to be. Each one only rejects programs; none can let an unsafe program through.

1. **Function types are invariant in their needs**, except when a named function is turned into a value against a known expected type.
   - `let m: Option<Logger> = Some(silent);` is rejected (E0202) even though `silent` needs nothing. The argument of `Some` is checked against an unresolved type variable, not against `Logger`.
   - **Workaround:** `let f: Logger = silent; let m = Some(f);`
2. **Only bare string literals are literals.** `("./x")` and `"./data/" ++ "x"` are dynamic and need P-OpDyn. There is no constant folding.
3. **Strings are compared case-sensitively.** `./Data` is not covered by `./data`, even on case-insensitive file systems (spec 9, item 11).
4. **Hosts must look unambiguous.**
   - A host is either a canonical dotted IPv4 address or a DNS name whose last label starts with a letter.
   - Integer, hex and short-form IPv4 (`2130706433`, `0x7f.0.0.1`, `127.1`) are rejected. Some resolvers read them as addresses, so the reviewer could not tell what they were approving.
5. **URLs.** No backslash, space, control or non-ASCII characters anywhere, and the scheme must be a lowercase `http://`. Browsers accept more, but a stricter parser leaves no room for a second parser to disagree.
6. **Paths.** No backslash, NUL or control characters. `/..` is treated as climbing above `/` and rejected, although POSIX resolves it to `/`.
7. **Unknown permission kinds are rejected (E0310)**, never ignored.

## 5. What the checker does not cover

The following are out of scope for the checker (spec section 9):
- information flow inside the grants;
- symlinks and hard links;
- DNS answers;
- denial of service;
- anything that happens after a call reaches the runtime.

## 6. Obligations for Phase 3

The guarantees above hold for a running program only if code generation and the runtime do the following. Phase 3 must test each item.

| # | Obligation |
|---|---|
| O1 | The runtime parses `kavach.toml` with `kavach_perm::Manifest::parse`, the same code the checker uses. |
| O2 | URLs are parsed with `kavach_perm::parse_url`. The HTTP request is built from the parsed `host`, `port` and `path_and_query`. The original string is never handed to another URL parser. |
| O3 | For a literal path, the compiler passes the **normalised** form (the `resource` it checked), so the runtime's "reject any `..`" rule (spec 7.3) never contradicts an accepted literal. The runtime opens exactly the path it checked. |
| O4 | Every resource-checked host call receives the calling function's needs entries of that kind as candidates. The host filters them through the manifest before use (spec 7.2). A buggy candidate list can then widen access only up to `M`, never past it. |
| O5 | Host functions are linked only for kinds in `M`. Unknown imports fail instantiation. |
| O6 | Function values compile to a representation that cannot be forged from data. For example, a table index checked against the function's type at `call_indirect`, so a value cannot be cast to a function with more needs. |
| O7 | Malicious-module tests: a hand-written `.wasm` that lies about candidates, imports ungranted kinds, or calls host functions with crafted strings stays inside `M`. |

### Status after Phase 3

Every obligation is met and has a test.

| # | How it is met | Test |
|---|---|---|
| O1 | `kavach_run::run` takes a `Manifest` produced by `Manifest::parse`; the CLI and tests parse `kavach.toml` with it. | `examples.rs` runs every example from its own `kavach.toml`. |
| O2 | `net.rs` calls `parse_url` and builds the request line and `Host` header from the parsed fields only. Guest headers are checked before they are written, so a header value can't add a header. | `malicious.rs::network_hosts_must_match_exactly` (userinfo, an ungranted default port, trailing dot, numeric IP); `https.rs::bad_methods_and_headers_are_refused_before_connecting`. |
| O3 | `literal_resource` in codegen emits the normalised literal; the runtime rejects any `..`. | `examples.rs` (literal paths with `./`) and `malicious.rs::path_tricks_are_denied`. |
| O4 | `Host::candidates` parses each line with `Permission::new` and keeps only those covered by a grant. | `malicious.rs::lying_candidates_cannot_widen_beyond_manifest`, `ungranted_environment_variables_are_invisible`. A mutation check that removed the filter made a test fail. |
| O5 | `check_imports` refuses unknown modules, unknown names and host functions of ungranted kinds before instantiation; the linker defines only granted kinds. | `import_of_ungranted_kind_is_refused`, `wasi_and_unknown_imports_are_refused`, `read_grant_does_not_imply_write`. A mutation check that disabled the import check made a test fail. |
| O6 | Function values are funcref table indices called with `call_indirect`, which Wasmtime checks against the signature and table bounds. A forged index can reach only other Kavach functions of the same arity, and each of those still passes its own candidate list. The host never accepts a function value, so no call can raise the authority of a host call beyond `M`. | Covered by the argument; differential tests exercise function values. |
| O7 | See [runtime.md](runtime.md), "Malicious modules". | `crates/kavach-run/tests/malicious.rs`, 17 tests. |

**A note on O6 and per-function precision.** A hand-written module can call any of its own functions, so per-function precision holds only for modules produced by a correct compiler. The manifest bound `M` holds for every module. This is the split already stated in spec section 9.
