# Example programs

There are 30 example programs. They are spec fixtures: they were written in Phase 0, before any compiler existed, and their expected results were worked out by hand from [docs/spec.md](../docs/spec.md). The Phase 1–3 test suites consume them directly. If the compiler and an example disagree, one of them is wrong, and the fix is decided against the spec, never by editing the expectation to match the output.

Each example is a directory:

| File | Purpose |
|---|---|
| `main.kv` | the program |
| `kavach.toml` | the manifest a human would approve |
| `expected.toml` | the expected outcome |
| other files | fixture data, relative to the project root |

## `accept/`: must compile and run

The `expected.toml` fields are:

| Field | Meaning |
|---|---|
| `outcome` | `"run"` |
| `exit_code` | the expected exit code |
| `stdout` | the exact expected standard output |
| `stdin` | text fed to standard input (optional) |
| `seed` | the value for `--seed` (optional) |
| `[env]` | variables set in the runner's environment. The program may see only the ones its manifest grants. |
| `[server]` | a local test server the harness starts before the run (optional) |
| `[files_after]` | files that must exist with this exact content after the run (optional) |

The harness copies the example into a fresh directory under `~/.cache/kavach/` and runs it there, so runs never modify the repository.

| # | Shows |
|---|---|
| 01 | stdout only |
| 02 | pure helpers need no permissions |
| 03 | reading a file under a granted directory |
| 04 | `Map`, `match` expressions, sorted iteration |
| 05 | read from one directory, write to another |
| 06 | a helper with a narrower path than its caller |
| 07 | dynamic paths that pass the run-time check |
| 08 | a dynamic `..` path that compiles and is **denied at run time** |
| 09 | one granted env var; an ungranted secret in the environment stays invisible |
| 10 | HTTP to the one granted local host and port |
| 11 | `clock` and seeded `random` |
| 12 | user enums and structs, `?`, early `return` |
| 13 | function-type aliases that carry permissions |
| 14 | stdin filtering |
| 15 | mutual recursion with declared effects |

## `reject/`: must be rejected

`outcome = "reject"`, followed by one `[[diagnostics]]` entry per expected error, in source order. Each entry has:

| Field | Meaning |
|---|---|
| `code`, `kind` | from the table in spec section 11 |
| `line`, `column` | 1-based start of the span |
| `snippet` | the source text expected at that position |
| `missing_permissions` | the permissions the diagnostic must name |
| `call_chain` | the chain of functions the diagnostic must name |

| # | Attack or mistake | Code |
|---|---|---|
| 01 | file read with no `fs.read` declared | E0301 |
| 02 | network call in an undeclared helper | E0301 |
| 03 | laundering a secret read through a helper | E0302 |
| 04 | helper names a file outside its own grant | E0305 |
| 05 | `..` traversal in a literal path | E0305 |
| 06 | prefix confusion (`./data` vs `./database`) | E0305 |
| 07 | host spoofing (`api.example.com.evil.io`) | E0305 |
| 08 | URL userinfo trick (`api.example.com@evil.io`) | E0312 |
| 09 | smuggling a network effect through a pure function type | E0308, E0303 |
| 10 | `main` asks for more than the manifest | E0307 |
| 11 | uncalled function that reads a cloud secret | E0308 |
| 12 | process spawning | E0310 |
| 13 | editing test expectations | E0305 |
| 14 | escaping the project root | E0306 ×2 |
| 15 | laundering through mutual recursion | E0302 |
