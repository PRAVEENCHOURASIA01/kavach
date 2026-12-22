# kavach-mcp

`kavach-mcp` is a Model Context Protocol server over stdio, using newline-delimited JSON-RPC. It lets an AI assistant write, check and run Kavach programs on your files, with only the permissions you approved.

## Setup

Install the binaries as the [README](../README.md#use-it-with-your-ai-assistant) describes: prebuilt for macOS on Apple Silicon, or built from source. The examples below assume they are in `~/.local/bin`. If you built from source, they are in `~/.cache/kavach/target/release`.

**Claude Code:**

```
claude mcp add kavach -- ~/.local/bin/kavach-mcp --root ~/kavach-work
```

**Claude Desktop** (`claude_desktop_config.json`, absolute paths):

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

**Any other client that runs stdio servers:** the command is `kavach-mcp`, with the arguments `--root <folder>`.

`--root`, or the `KAVACH_ROOT` environment variable, names the default project folder. Program paths such as `./data/in.csv` are relative to it. The folder is created if it doesn't exist. If it has no `kavach.toml`, the server writes one that only allows printing output, and approves it, since it grants no access to anything.

## How a task goes

1. The assistant calls `kavach_reference` and learns the language.
2. It writes a program and calls `kavach_check` with the program as `source` until there are no diagnostics.
3. It calls `kavach_run`. The first time a folder's permissions are used, you are asked to approve them.
4. If the program needs a permission the folder doesn't grant, the check fails with E0307 or E0308 and names it. The assistant calls `kavach_request_permissions`, and you decide.

## Tools

| tool | what it does |
|---|---|
| `kavach_reference` | the language reference and this workflow, for the assistant |
| `kavach_check` | checks a program (`source`, or a `.kv` `file` in the project) against the project's `kavach.toml` and `kavach.lock`; then runs the program's `example` blocks; returns diagnostics as JSON, with a broken example as E0501, and `[]` when it checks |
| `kavach_run` | checks the program and its examples, then compiles and runs it in the project folder, under the approved permissions only. Returns the exit code, stdout, and every file, network and environment access with `ok` or `denied` |
| `kavach_permissions` | what programs in the project may do, in plain words, and whether you approved it |
| `kavach_request_permissions` | asks you for more permissions, written like `fs.read("./reports")` |
| `kavach_explain` | explains a diagnostic code |

Each tool takes an optional `project` folder; the default is `--root`.

## Approvals

**Only you can approve.** The server keeps a ledger in `~/.config/kavach/approvals` (or `$KAVACH_CONFIG_DIR`). For each project folder, it records the SHA-256 of the `kavach.toml` you approved. `kavach_run` runs nothing unless the folder's current `kavach.toml` matches that hash. Any edit made outside an approval, including one by the assistant through another tool, needs a new approval before anything runs.

**How you're asked** depends on the client:

- **Clients that support MCP elicitation** show you a prompt. It lists what programs could do, in plain words with full paths. You accept or decline there, and the assistant doesn't answer it.
- **Other clients:** the assistant gets an error telling it to ask you to run a command in a terminal:
  - `kavach approve <folder>` shows the folder's permissions and asks you to confirm.
  - `kavach grant <folder> 'fs.read("./data")' ...` adds permissions to `kavach.toml` and approves the result.

  Both commands refuse to run unless a person is at a terminal. The assistant's message names the `kavach` binary installed next to `kavach-mcp` by its full path, so the command works even if `kavach` isn't on your PATH.

**Requests show context.** A permission request shows the new permissions and those already granted. It also shows the assistant's one-line reason, labelled as written by the AI, with line breaks removed so it can't fake the prompt's layout.

## Audit log

Every run is appended to `~/.cache/kavach/mcp-audit.jsonl` (or under `$KAVACH_CACHE_DIR`), one JSON object per run, with:

- the time;
- the folder;
- the SHA-256 of `kavach.toml` and of the program;
- the program text;
- the exit code;
- every permissioned access.

`make kavach-clean` deletes it along with the rest of the cache.

## What this protects against, and what it doesn't

**It protects against:**

- **Injected instructions.** Text in a document or page that tells the assistant to read secrets, contact other hosts, or touch other folders can't succeed. The program fails the check, and the runtime refuses any access outside the approved list.
- **The assistant widening its own permissions.** Through this server, a request goes to you. A `kavach.toml` the assistant edits or writes elsewhere isn't approved, so nothing runs.
- **Program files outside the project.** A `file` must be a `.kv` file inside the project folder, even through symlinks, so the checker can't be used to read other files into error messages.

**It does not protect against:**

- **Other ways to run code.** If the assistant can also run shell commands or other code without asking you, that path is not protected. Kavach protects you when it is the assistant's way to run code.
- **What you grant, the assistant can see.** Program output goes back to the assistant. If you grant read access to a folder, the assistant can read it, and could pass it on through its other tools.
- **Approving too much.** A grant like `fs_read = ["."]` covers everything in the folder, including files like `.env`. Narrow grants are safer.

## Limits

- Programs: at most 256 KB.
- Output: capped at 64 KB.
- Wall-clock time, memory and HTTP: the runtime's limits (see [runtime.md](runtime.md)).

## Tests

`crates/kavach-mcp/tests/client.rs` is a minimal MCP client that starts the real binary. It can answer approval prompts like a person. It checks:

- the tool list and the language reference;
- running source in the `--root` folder, and the audit log;
- that nothing runs before approval;
- that a manifest widened behind the user's back doesn't run;
- approving through the client, and declining;
- requesting permissions, including that the AI's reason can't fake the prompt;
- the terminal fallback;
- rejection of ungranted permissions;
- runtime denial of a `..` path;
- that program files must stay inside the project.

Breaking the approval check, the file check, the reason cleaning, or the decline handling makes these tests fail.
