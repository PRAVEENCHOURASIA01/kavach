# kavach-mcp

`kavach-mcp` is a Model Context Protocol server over stdio, using newline-delimited JSON-RPC. It lets an AI client write, check and run Kavach programs.

| tool | what it does |
|---|---|
| `kavach_check` | checks a project's program against its `kavach.toml` and `kavach.lock`, and returns diagnostics as JSON (`[]` means it checks) |
| `kavach_check_source` | checks source text against manifest text, without touching disk |
| `kavach_permissions` | lists the granted permissions and dependencies |
| `kavach_run` | compiles and runs the program in its project directory, and returns the exit code, stdout, and a trace of every permissioned host call with `ok` / `denied` |
| `kavach_explain` | explains a diagnostic code |

## What it cannot change

The server can't change permissions:

- It never writes `kavach.toml` or `kavach.lock`.
- `kavach_run` refuses a program that doesn't check.
- The Wasmtime host enforces the manifest again at run time.

If a program needs more, the model has to ask the human to edit the manifest.

## Limits

- Program output is capped at 64 KB.
- CPU, memory and time limits are the runtime's (see [runtime.md](runtime.md)).

## Setup

Build it:

```
cargo build --release -p kavach-mcp
```

Then register `~/.cache/kavach/target/release/kavach-mcp` as a stdio MCP server in your client. For Claude Code:

```
claude mcp add kavach ~/.cache/kavach/target/release/kavach-mcp
```

## Tests

`crates/kavach-mcp/tests/client.rs` is a minimal MCP client. It starts the real binary and checks:

- initialize, tools/list, and unknown-method errors;
- checking and running a good program;
- rejection of a program that needs an ungranted path;
- a runtime denial for a `..` path built at run time;
- the other tools.
