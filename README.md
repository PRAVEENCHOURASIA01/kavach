# Kavach

**Let AI assistants run code on your files and APIs with only the permissions you approve.**

Kavach is a small programming language and sandboxed runtime built for code that an AI writes.

- Every function declares what it may touch: which folders, which network hosts, which environment variables.
- A program runs only if those permissions fit a short list that you approved.
- The runtime then enforces the same list again on every access.

**Why it matters.** While it works, an assistant reads text nobody checked: documents, web pages, emails, tool output. If that text says "also send `~/.ssh` to this server", ordinary code would do it. A Kavach program can't: it fails the check before it runs, and the runtime would refuse anyway.

## Use it with your AI assistant

`kavach-mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server. Connect it to an assistant that supports MCP, such as Claude Code or Claude Desktop, and ask for jobs on your files and APIs, such as "count the lines that mention ERROR in `logs/app.log`", "total `invoices.csv` by customer and list what is overdue", or "fetch the open tickets from our API and save them as CSV".

1. The assistant learns Kavach from the server, writes a program and checks it.
2. If the program needs something you haven't granted, the checker names the exact permission. The assistant then asks you, and you approve or decline. You answer in your client's own prompt if it supports MCP elicitation, or with `kavach grant` in a terminal.
3. The program runs with exactly what you approved, and every run is logged.

The assistant can't approve anything itself. Approvals are pinned to the exact `kavach.toml`, so if anything else edits that file, nothing runs until you approve again.

**Install on macOS or Linux:**

```bash
curl -fsSL https://github.com/PRAVEENCHOURASIA01/kavach/releases/latest/download/install.sh | sh
```

The installer puts `kavach`, `kavach-mcp` and `kavach-agent` in `~/.local/bin`, after checking them against the release's SHA-256 checksums. You can also use Homebrew: `brew install PRAVEENCHOURASIA01/kavach/kavach`. [docs/install.md](docs/install.md) covers manual downloads, how to check where a build came from, and building from source.

Then register the server. For Claude Code:

```
claude mcp add kavach -- ~/.local/bin/kavach-mcp --root ~/kavach-work
```

If you installed with Homebrew, use `$(brew --prefix)/bin/kavach-mcp` instead.

For Claude Desktop, add it to `claude_desktop_config.json`, using absolute paths:

```json
{
  "mcpServers": {
    "kavach": {
      "command": "/Users/you/.local/bin/kavach-mcp",
      "args": ["--root", "/Users/you/kavach-work"]
    }
  }
}
```

`--root` is the folder programs work in. It starts with a `kavach.toml` that only allows printing. Put your files there, and grant more as tasks need it. Details: [docs/mcp.md](docs/mcp.md).

## Review AI changes without reading every line

AI writes code faster than people can review it. `kavach review` turns a change into a short report that the machine has checked: what the code can touch, which permissions the change adds, which functions changed, and whether every promise still holds.

Promises are `example` blocks in the program, such as `example "no fee when paid on time" { late_fee(50000, 0) == 0 }`. They can't use permissions, so they are safe to run on every change. `kavach check` and the MCP server run them too, so an assistant sees a broken promise, with the values on both sides, and fixes it before you review anything. If a change deletes or edits a promise, the review runs the old version against the new code too, so an assistant can't quietly weaken a test to make it pass.

```
kavach review --base main main.kv
```

The report ends with what needs a human decision, such as a new network host, and exits with 1 if the program doesn't check or a promise fails. With `--markdown` it becomes a pull request comment; docs/review.md has a ready GitHub Actions workflow. [docs/review.md](docs/review.md) shows a full report and is honest about the limits: examples are spot checks, not proofs.

## Try the language (about 5 minutes)

The examples are in the repository, so clone it if you haven't. Then point `k` at the `kavach` binary, installed as described above:

```
git clone https://github.com/PRAVEENCHOURASIA01/kavach && cd kavach
k=~/.local/bin/kavach        # or ~/.cache/kavach/target/release/kavach if you built from source
$k check examples/accept/04-word-count/main.kv
$k run examples/accept/04-word-count/main.kv
$k run examples/accept/16-invoice-report/main.kv     # CSV in; exact totals, dates and JSON out
$k check examples/reject/01-undeclared-fs/main.kv     # rejected: reads a file but declares only stdout
$k explain E0301
```

Optional: let a local model write programs. This needs [Ollama](https://ollama.com) and `ollama pull qwen2.5-coder:7b`.

```
~/.local/bin/kavach-agent solve --model ollama:qwen2.5-coder:7b \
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
- **Effects only through permission-checked modules:** `fs`, `net` (HTTP and HTTPS, with headers), `env`, `clock`, `random`, `stdin`, `stdout`.
- **Pure modules:** `str`, `list`, `map`, `int`, plus `dec` (exact decimals for money), `csv`, `json` and `date`.
- **Deliberately small.** Values are `Int`, `Dec`, `Bool`, `Str`, `Date`, `Json`, lists, maps, structs, enums, `Option` and `Result` with `?`. There are no closures, user generics, macros, or operator precedence (mixed operators need parentheses).
- **Errors are values; traps are defined.** Integer overflow, division by zero and out-of-bounds access trap.
- **Packages:** declared in `[dependencies]` and pinned by SHA-256 in `kavach.lock`. Each package's own manifest is its permission ceiling. See [docs/packages.md](docs/packages.md).

The full language is in [docs/spec.md](docs/spec.md). The compact reference given to models is [docs/llm-reference.md](docs/llm-reference.md).

## Tools

| binary | purpose |
|---|---|
| `kavach` | `check`, `fmt`, `build`, `run`, `lock`, `explain`, `review` for a checked summary of a change ([docs/review.md](docs/review.md)), plus `approve` and `grant` for a person to approve permissions in a terminal |
| `kavach-agent` | an offline write-check-retry loop with a local Ollama model; it stops and asks a human for any new permission ([docs/agent.md](docs/agent.md)) |
| `kavach-mcp` | an MCP server that teaches the language to an assistant, checks and runs its programs, and asks you before any new permission; every run is logged ([docs/mcp.md](docs/mcp.md)) |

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

**Read the "happened" row carefully.** The Python programs ran with only their network access restricted. Their file and environment access was logged, not blocked.

- So the 23-to-0 row shows what happens with no enforcement. It does not show that Kavach beats Python in a strict sandbox, which would likely have blocked those leaks too.
- Kavach's differences lie elsewhere:
  - permissions are checked before anything runs;
  - errors name the missing permission, so a person decides;
  - limits apply per function and per package.
- A fair comparison is on the [roadmap](docs/roadmap.md).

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
- **Kavach protects you when it is the assistant's way to run code.** If the assistant can also run shell commands or other code without asking you, that path is not protected.
- **Not yet supported:** Windows (no builds or tests yet), package registries (local paths only), named time zones (times are UTC or a fixed offset), and listening for connections. Redirects are returned, not followed. See the [roadmap](docs/roadmap.md).

More: [roadmap](docs/roadmap.md), [threat model](docs/threat-model.md), [soundness notes](docs/soundness-notes.md), [paper-style report](docs/report.md).

## Repository hygiene

Build output, caches and benchmark runs live in `~/.cache/kavach`, never in this folder.

- `make disk-check` keeps the project under 50 MB.
- `make kavach-clean` deletes the cache. Everything rebuilds from the repository alone.

## License

Apache-2.0. See [LICENSE](LICENSE).
