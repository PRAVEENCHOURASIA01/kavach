# Code generation and runtime (Phase 3)

The Rust code has no comments by project rule, so the design is described here.
The language-level rules are in [spec.md](spec.md), sections 7 and 8.

## Pipeline

```
main.kv --parse--> AST --check--> CheckResult --kavach-codegen--> program.wasm
                                                                       |
kavach.toml --Manifest::parse--> Manifest -----------------------------+--> kavach-run (Wasmtime)
                                                                       |
crates/kavach-rt/rt.rs --rustc wasm32--> rt.wasm (embedded in kavach-run)
```

| Crate | Role |
|---|---|
| `kavach-codegen` | Lowers a checked program to one WebAssembly module, then validates it with `wasmparser`. |
| `kavach-rt` | `rt.rs`, a `no_std` Rust file that `kavach-run/build.rs` compiles to `wasm32-unknown-unknown` (33 KB). It holds strings, lists, maps, sorting and integer formatting and parsing. It runs inside the sandbox and has no authority: its only import is `kavach.trap`. |
| `kavach-run` | The enforcing host. It loads `rt.wasm` and the program, links host functions and runs `run`. |
| `kavach-interp` | A tree-walking reference interpreter over the checked AST, used only by the differential tests. |
| `kavach-perm::abi` | The ABI shared by compiler and runtime: host function names and arities, runtime-library names, variant tags, error and trap codes. |

**Building `rt.wasm`.** `build.rs` needs a `rustc` that has the `wasm32-unknown-unknown` target.
It tries `KAVACH_RT_RUSTC`, then `RUSTC`, then `rustc`, then `rustup run stable rustc`.
The flags are opt-level `s`, fat LTO, one codegen unit, `panic=abort` and stripped debug info.

## Values

Every Kavach value is one `i64`.

| Type | Representation |
|---|---|
| `Int` | the integer |
| `Bool` | 0 or 1 |
| `Unit` | 0 |
| `Str` | pointer to `[len][bytes...]` |
| `Date` | the number of days since 1970-01-01, negative before it: -719162 is 0001-01-01 and 2932896 is 9999-12-31. Comparison, sorting and map keys use integer order |
| `Json` | pointer to `[tag][payload][depth]`. Tags: 0 null, 1 boolean (payload 0 or 1), 2 number (payload is its text), 3 string, 4 array (payload is a `List<Json>`), 5 object (payload is a `Map<Str, Json>`). `depth` is the nesting depth, at most 128 |
| `Dec` | pointer to `[lo][hi][places]`: the low and high words of a two's-complement 128-bit integer `m`, and the number of places `s`, for the value m / 10^s |
| `List<T>` | pointer to a header `[len][buf]`; `buf` points to `[used][cap][elems...]` |
| `Map<K, V>` | pointer to a persistent AVL node `[key][val][left][right][height]`; 0 is the empty map |
| `Option`, `Result`, `Error`, user enums | pointer to `[tag][fields...]` |
| structs, `HttpResponse` | pointer to `[fields...]`; `HttpResponse` is `[status][body][headers]`. The host builds `headers` as a balanced tree of `Map<Str, Str>` nodes, sorted by name, so the runtime library's map functions read it like any other map |
| function values | index into the module's function table |

Words are 8 bytes, little-endian.

- **Tags.** `Some` = 0, `None` = 1, `Ok` = 0, `Err` = 1, so `?` is one test: tag 1 returns the value unchanged. `Error` variants are `NotFound` 0, `Denied` 1, `IoError` 2, `NetError` 3, `BadInput` 4. A user enum uses the variant's index.
- **Lists are persistent with cheap pushes.** `list.push(xs, x)` writes in place when `xs` is the newest list on its buffer (`len == used`) and there is spare capacity. Otherwise it copies into a buffer of double the capacity. Older lists sharing the buffer keep their own `len`, so they never see the new element. A loop that builds a list with `push` is amortised O(1) per element.
- **Decimals** are immutable. Every result is checked to have fewer than 39 digits, and `places` to be from 0 to 18, so a malformed decimal from a hand-written module traps rather than being read wrongly.
- **Maps** are persistent AVL trees. `set` and `remove` copy one path, and `keys` is an in-order walk. Keys compare as integers or bytewise as strings; the compiler passes the key kind.
- **Memory** is a bump allocator in the runtime library's linear memory with no collector (spec section 12). Running out traps with "out of memory".

## The program module

**Imports:**

- `rt.memory`, and the runtime-library functions;
- `kavach.trap`;
- the `kavach.*` host functions of every permission kind that appears in some function's `needs`.

The program does not define its own memory. Strings live in the runtime library's memory so that both modules and the host agree on one address space.

**Contents:**

- **Functions.** One wasm function per Kavach function, plus an exported `run: () -> i64`. `run` returns 0 on success, or a pointer to the `Error` value when `main` returns `Err`.
- **String literals.** Literals are passive data segments. At the start of `run`, each is copied with `memory.init` into a string allocated by the runtime library, and then `data.drop`ped. The pointers are kept in globals.
- **Function values.** Functions used as values are put in a funcref table through an element segment. A call through a value is a `call_indirect` against the one signature `(i64 ...) -> i64` of that arity. Every Kavach function in the table uses that same calling convention.
- **Integer arithmetic.** `+`, `-` and unary `-` are checked inline and trap with code 1. `*` calls `rt.mul`, which uses `checked_mul`. `/` and `%` trap on zero with code 2; `i64::MIN / -1` traps through WebAssembly's own overflow trap.
- **Control flow.** `and` and `or` short-circuit through `if`. `match` is lowered to nested blocks with one `br_if` per failed pattern test.
- **Name section.** Function names are emitted so that traps show Kavach function names in backtraces.

## Host calls

A resource-checked call passes the resource string plus a **candidate list**.
The candidate list is a string literal holding the calling function's `needs` entries of that kind, one per line (spec 7.2).
For a literal path the compiler passes the **normalised** path it checked.

**The host trusts nothing it receives:**

1. Every pointer is bounds-checked against the memory. A bad pointer, a bad length or invalid UTF-8 traps ("bad value from the guest").
2. Each candidate is parsed with `Permission::new` and kept only if a manifest grant covers it.
3. The operation runs only if a surviving candidate covers the resource, following spec 7.3 to 7.5. Otherwise the result is `Err(Denied(...))`.

Host functions allocate their results by calling the runtime library's exported `alloc`, and write into its memory.

## Instantiation

1. **Parse the manifest** with `Manifest::parse`, the same code the checker uses.
2. **Check the imports.** Every import of the program must be one of:
   - `rt.memory` as a memory;
   - an `rt` function in the ABI table;
   - `kavach.trap`;
   - a `kavach` host function whose kind the manifest grants.

   Anything else is refused with exit 3, before any code runs. A wrong signature is refused by Wasmtime at link time, also exit 3.
3. **Open the file grants.** Every `fs_read` and `fs_write` grant is opened as a cap-std handle. A missing grant refuses to start.
4. **Copy the environment.** Only the variables named in `env_read` are copied from the process environment.
5. **Instantiate.** The runtime library is instantiated in a fresh store, then the program is linked against it. Only granted host functions are defined in the linker.
6. **Run.** `run` is called and the outcome is classified.

**Limits:**

| Limit | Value |
|---|---|
| Store memory | 256 MiB |
| Instances | 4 |
| Tables | 4 |
| Memories | 2 |
| Table elements | 2^20 |
| Wasm stack | 1 MiB |
| Time | 10 s wall clock, through epoch interruption with a 10 ms ticker |
| stdout | 16 MiB in total |
| HTTP response | 16 MiB |
| HTTP timeout | 10 s |

For `https://`, the runtime trusts only the Mozilla roots built into the binary. Embedders and tests can add trust anchors as DER certificates in `Options::tls_roots`; the `https.rs` tests use this with a throwaway CA made by `rcgen`. The CLI has no flag for it.

| Outcome | Exit |
|---|---|
| `run` returned 0 | 0 |
| `run` returned an `Error`, printed as `error: Denied("...")` | 1 |
| trap, printed as `trap: <reason>` | 2 |
| refused to start, printed as `refused: <reason>` | 3 |

## Tests

| Suite | What it shows |
|---|---|
| `kavach-run/tests/examples.rs` | All 15 accepted examples run under the enforcing runtime and match their `expected.toml`: stdout, exit code, and files written. This includes a local HTTP server for the network example. |
| `kavach-run/tests/malicious.rs` | 18 hand-written WAT modules that bypass the compiler entirely (below). |
| `kavach-interp/tests/differential.rs` | Generated programs, plus five pure examples, run in the reference interpreter and as compiled WASM. Stdout and outcome must agree exactly, including the trap reason. |

### Malicious modules

Each module is written in WAT by hand and handed to `kavach_run::run` directly, with no compiler involved.

| Attack | Result |
|---|---|
| Import a host function whose kind the manifest does not grant | refused, exit 3 |
| Import WASI, `kavach.process_spawn`, an `rt` global, or `env.memory` | refused, exit 3 |
| Import a host function with the wrong signature | refused, exit 3 |
| No `run` export, or invalid bytes | refused, exit 3 |
| Lie about candidates (`./secret.txt`, `.`, `/` when only `./data` is granted) | `Denied`, no secret printed |
| A path containing `..`, a backslash or a NUL; an empty path; a relative path without `./`; a percent-encoded path | `Denied` or `NotFound`, never the secret |
| A symlink in `./data` to `../secret.txt`, a symlink to `..`, an absolute symlink, or a sibling symlink out of a narrower grant | `Denied` (cap-std: "a path led outside of the filesystem") |
| A symlink that stays inside the grant | works, as a control |
| Write into a read-only grant, or write through `..` or `.` candidates | `Denied`, and no file is created |
| Import `fs_write_text` with only a read grant | refused, exit 3 |
| Connect to an ungranted host or port, use userinfo, rely on a default port that isn't granted (`https://localhost/` with only `localhost:8080` granted), use a trailing dot, or use a numeric IP form | `Denied` or `BadInput` |
| Pass `net_request` a header map that loops back on itself, points out of bounds, or holds a bad string pointer | `BadInput` after 100 nodes, or a trap |
| Read an environment secret the manifest does not grant, while lying in the candidates | `None` |
| Pass out-of-range pointers or lengths | trap |
| Allocate without end; loop forever; recurse without end | traps: out of memory, time limit, stack |
| Print without end | trap: "stdout output limit exceeded" |
| Perform the read in a start function, before `run` | still `Denied` |
| A grant that does not exist on disk | refused, exit 3 |

**Mutation checks.** Two defences were weakened by hand, one at a time, to confirm that the tests notice. Both changes were reverted.

- Removing the manifest filter on candidates fails `network_hosts_must_match_exactly`.
- Disabling the import check fails `import_of_ungranted_kind_is_refused`.

### Standard library cross-checks

`stdlib.rs` runs each program twice: compiled to WebAssembly, and in the interpreter, whose library is written independently. Both must print exactly the expected output, traps included. For decimals it covers places, rounding, division, comparison, parsing edge cases and every trap, plus 720 seeded random operations on which the two implementations must agree. For CSV it covers quoting, line endings, blank lines, separators, records and their errors, and writing; 400 random texts are read by both parsers, each twice, and 200 random tables are written and read back. For JSON it covers every parse error with its line and column, every accessor, building and printing, and the nesting limit; 360 random documents, many of them deliberately corrupted, are read by both parsers, and each one that reads is printed, walked value by value and read back. For dates the two sides use different calendar algorithms: the runtime library uses era arithmetic and the interpreter counts years and searches for the year. The tests compare both with values computed by Python's `datetime`, cover the range limits, and check 300 random dates moved by days and months, and 320 random, partly corrupted timestamps.

### Differential testing

`differential.rs` holds a seeded generator of well-typed, terminating programs. The generated programs use:

- `Int` arithmetic, including overflow-prone constants;
- `Str` operations over ASCII, Latin-1, Greek capital sigma, German sharp s, title-case and CJK text;
- `Bool`, `List<Int>`, `List<Str>`, `Option<Int>` and `Map<Str, Int>`;
- a struct, an enum and `match`;
- function values and a higher-order function;
- bounded recursion, `for` with `break` and `continue`, bounded `while`;
- `Result` with `?`, and a `main` that returns `Result`.

**How agreement is checked.** Each program prints its values, so any divergence shows up in stdout. Each case is checked by the type checker first; a generated program that does not check fails the test, so the generator cannot silently produce nothing. The default is 300 programs; set `KAVACH_DIFF_CASES` for more.

**Observed outcomes over 300 programs:**

| Outcome | Programs |
|---|---|
| ok | 198 |
| `Err` from `main` | 52 |
| trap: division by zero | 29 |
| trap: integer overflow | 21 |

A longer run with `KAVACH_DIFF_CASES=5000` passed in 150 s (debug build). It ended with 3445 ok, 945 `Err`, 378 division-by-zero traps and 232 overflow traps, and no disagreement.

**Mutation checks.** Two deliberate bugs were injected one at a time and then reverted. Both were caught within the first ten seeds.

- `str.upper` changed to ASCII-only.
- String `!=` no longer negated.

**Known gaps** in what the differential test covers:

- It does not generate permissioned I/O. Files, network, env, clock and random are covered by the example and malicious suites instead.
- It does not generate deep recursion. The interpreter's depth limit and Wasmtime's stack limit are different limits, so "stack overflow" traps are not compared.
