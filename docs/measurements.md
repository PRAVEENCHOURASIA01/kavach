# Measurements

Measured on 2026-12-21 on an Apple M5 laptop (16 GB, macOS arm64) with release builds.
Reproduce with:

```
cargo run --release -p kavach-run --example measure
```

and the CLI timings with `kavach run examples/accept/<name>/main.kv` (median of 11 runs).

## Sizes

- The runtime library `rt.wasm`, shared by every program, is 33,012 bytes.
- A compiled program module is 1.3 to 1.9 KB.
  It holds only the program's own functions, string literals, imports and a name section.
- The `kavach` CLI binary is 14.5 MB, almost all of it Wasmtime and Cranelift.

## Time inside one process

Each figure is the median of 21 runs.
"load+run" covers Wasmtime compiling and validating the program module, instantiating the runtime library and the program, and running `main` to completion with output discarded.
The runtime library is compiled once per process, which takes 17.7 ms; that cost is not included in the table.

| program | source bytes | program .wasm bytes | parse+check ms | codegen ms | load+run ms | outcome |
|---|---:|---:|---:|---:|---:|---|
| 01-hello | 113 | 1280 | 0.00 | 0.01 | 0.30 | Ok |
| 02-pure-math | 458 | 1439 | 0.01 | 0.02 | 0.38 | Ok |
| 04-word-count | 721 | 1902 | 0.02 | 0.03 | 0.65 | Ok |
| 13-higher-order | 494 | 1547 | 0.01 | 0.02 | 0.56 | Ok |
| 15-recursion-effects | 652 | 1873 | 0.02 | 0.02 | 0.74 | Ok |

## End to end through the CLI

This is the wall time of `kavach run` as a fresh process: parse, check, codegen, compiling both modules, and running.
Each figure is the median of 11 runs.

| program | wall ms | exit |
|---|---:|---|
| 01-hello | 18.6 | 0 |
| 02-pure-math | 18.7 | 0 |
| 04-word-count | 19.2 | 0 |
| 13-higher-order | 19.0 | 0 |
| 15-recursion-effects | 19.3 | 0 |

Almost all of the ~19 ms is the one-time Cranelift compile of the 33 KB runtime library.
Caching it as a precompiled artifact under `~/.cache/kavach` would remove most of that cost.
That is a possible later optimisation; it is not done yet.
