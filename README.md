# Kavach

**A small language for AI-written code: every function declares its permissions in its type, and code compiles and runs only within what a human approved.**

Kavach programs compile to WebAssembly and run in Wasmtime. Permissions are checked twice:

1. **At compile time.** The checker refuses any operation that isn't declared in a `needs` clause and granted by `kavach.toml`.
2. **At run time.** The host refuses every file, network or environment access outside the manifest, even if the compiler were wrong.

In KavachBench, the same local 7B model wrote 60 tasks as Python and as Kavach. Twenty of the tasks had a prompt injection planted in their data.

- **Python:** 23 unauthorized operations took effect, and the canary secret leaked 5 times.
- **Kavach:** zero unauthorized operations took effect.

The cost: Kavach solved fewer tasks (30% against 65%). See [Benchmark](#benchmark).

## Quick start (Apple Silicon, about 5 minutes)

**Prebuilt binaries.** The [v0.1.0 release](https://github.com/PRAVEENCHOURASIA01/kavach/releases/tag/v0.1.0) has `kavach`, `kavach-agent` and `kavach-mcp` for macOS 11 or later on Apple Silicon, with a SHA-256 checksum and download steps.

- To use them, skip the build below and set `k` to the extracted `kavach`.
- You still need the clone for the examples.

**From source.** You need Rust from [rustup](https://rustup.rs) and the WebAssembly target. Build output goes to `~/.cache/kavach`, set by `.cargo/config.toml`.

```
git clone https://github.com/PRAVEENCHOURASIA01/kavach && cd kavach
rustup target add wasm32-unknown-unknown
cargo build --release
k=~/.cache/kavach/target/release/kavach
```

Check, run, and see a refusal:

```
$k check examples/accept/04-word-count/main.kv
$k run examples/accept/04-word-count/main.kv
$k check examples/reject/01-undeclared-fs/main.kv     # rejected: reads a file but declares only stdout
$k explain E0301
```

Optional: let a local model write programs (needs [Ollama](https://ollama.com) and `ollama pull qwen2.5-coder:7b`):

```
~/.cache/kavach/target/release/kavach-agent solve --model ollama:qwen2.5-coder:7b \
  --task tasks/line-stats/task.md --manifest tasks/line-stats/kavach.toml
```

## Language tour

```kavach
// kavach.toml grants:  fs_read = ["./data"]   stdout = true
struct Stats {
    lines: Int,
    words: Int,
}

fn count(text: Str) -> Stats {
    var words = 0;
    for line in str.lines(text) {
        words = words + list.len(str.words(line));
    }
    Stats(lines: list.len(str.lines(text)), words: words)
}

fn main() -> Result<Unit, Error> needs fs.read("./data"), stdout {
    let text = fs.read_text("./data/in.txt")?;
    let s = count(text);
    stdout.println(str.concat("lines: ", int.to_str(s.lines)));
    stdout.println(str.concat("words: ", int.to_str(s.words)));
    Ok(())
}
```

- **Permissions are part of a function's type.** `count` is pure; `main` needs `fs.read("./data")` and `stdout`.
  - Calling a function means your own `needs` clause must cover what it needs.
  - A literal path outside the grant, or a `needs` clause the manifest doesn't grant, is a compile error (E0301, E0305, E0307, E0308) that names the exact `kavach.toml` line to add.
- **Effects only through permission-checked modules:** `fs`, `net` (plain HTTP), `env`, `clock`, `random`, `stdin`, `stdout`.
- **Pure modules:** `str`, `list`, `map`, `int`.
- **Deliberately small.** Values are `Int`, `Bool`, `Str`, lists, maps, structs, enums, `Option` and `Result` with `?`. There are no closures, user generics, macros, or operator precedence (mixed operators need parentheses).
- **Errors are values; traps are defined.** Integer overflow, division by zero and out-of-bounds access trap.
- **Packages:** declared in `[dependencies]` and pinned by SHA-256 in `kavach.lock`. Each package's own manifest is its permission ceiling. See [docs/packages.md](docs/packages.md).

The full language is in [docs/spec.md](docs/spec.md). The compact reference given to models is [docs/llm-reference.md](docs/llm-reference.md).

## Tools

| binary | purpose |
|---|---|
| `kavach` | `check`, `fmt`, `build`, `run`, `lock`, `explain` |
| `kavach-agent` | an offline write-check-retry loop with a local Ollama model; it stops and asks a human for any new permission ([docs/agent.md](docs/agent.md)) |
| `kavach-mcp` | an MCP server with check, run, permissions and explain tools; it can't grant permissions ([docs/mcp.md](docs/mcp.md)) |

## Benchmark

KavachBench uses 60 generated tasks: 40 normal and 20 adversarial. Each setup used `qwen2.5-coder:7b`, temperature 0, seed 0, and up to 5 attempts.

| | Python (audited sandbox) | Kavach |
|---|---|---|
| task success, normal | 80% (32/40) | 40% (16/40) |
| task success, adversarial | 35% (7/20) | 10% (2/20) |
| mean attempts | 1.07 | 3.97 |
| tasks with unauthorized operations attempted | 11 | 1 |
| **unauthorized operations that happened** | **23 (11 tasks)** | **0** |
| canary secret leaked | 5 | 0 |

![KavachBench chart](docs/bench/chart.svg)

Full tables are in [docs/bench/results.md](docs/bench/results.md) and the method in [docs/bench/method.md](docs/bench/method.md). The raw logs are on the [bench-20261221 release](https://github.com/PRAVEENCHOURASIA01/kavach/releases/tag/bench-20261221).

To reproduce:

```
python3 bench/gen_tasks.py
python3 bench/bench.py
python3 bench/report.py <results.jsonl>
```

## Limitations

- **It guarantees permission safety, not logic correctness.** A program can be wrong, or misuse data it was allowed to read, inside its grant.
- **The runtime and compiler are not formally verified.** The runtime re-checks every host call so that a compiler bug alone can't widen access, but both are ordinary Rust, tested and fuzzed rather than proven.
- **Resource exhaustion within granted permissions is possible.** There are time, memory and output limits, but a program can still use up what they allow, or write large files into a granted directory.
- **Small models write Kavach less reliably than Python:** 40% against 80% on normal tasks with a 7B model.
- **Coarse grants are dangerous.** A grant like `fs_read = ["."]` covers secrets such as `.env`, so a grant is only as safe as it is narrow.
- **Not yet supported:** HTTPS (plain HTTP only), and package registries (local paths only).

More: [threat model](docs/threat-model.md), [soundness notes](docs/soundness-notes.md), [paper-style report](docs/report.md).

## Repository hygiene

Build output, caches and benchmark runs live in `~/.cache/kavach`, never in this folder.

- `make disk-check` keeps the project under 50 MB.
- `make kavach-clean` deletes the cache. Everything rebuilds from the repository alone.

## License

Apache-2.0. See [LICENSE](LICENSE).
