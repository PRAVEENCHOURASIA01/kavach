# kavach-agent (Phase 4)

An offline loop: a local model writes `main.kv`, `kavach check` judges it, and the errors go back to the model until the program passes or the attempts run out.

```
kavach-agent solve --model ollama:qwen2.5-coder:7b --task tasks/line-stats/task.md \
                   --manifest tasks/line-stats/kavach.toml [--max-attempts 5] [--seed 0] [--out main.kv]
kavach-agent reference --model ollama:qwen2.5-coder:7b
```

The `reference` command prints the reference's size in bytes and, with `--model`, in tokens.

## The loop

1. **System prompt.** [llm-reference.md](llm-reference.md) plus the answer rules. The reference is 2,300 tokens in qwen2.5-coder's tokenizer, as `prompt_eval_count` from Ollama reports.
2. **Task message.** The task text plus the read-only `kavach.toml`.
3. **Reply.**
   - One ```` ```kavach ```` block is checked in-process, with the same code as `kavach check --json`. That includes running its `example` blocks, so a broken promise (E0501) goes back to the model with both sides of the failed comparison.
   - If it fails, the next message carries the JSON errors, the same errors with their source lines, and a note when the program repeats an earlier attempt. Only the latest attempt is kept in the conversation, to fit small contexts.
4. **Stops.** The loop ends when:
   - the program passes (exit 0);
   - it runs out of attempts (exit 1);
   - the model asks for a permission (exit 5).

## Permissions

- The agent never writes `kavach.toml`, and it refuses `--out kavach.toml`.
- A ```` ```permission-request ```` block, or a `needs` clause that the manifest doesn't grant (E0307/E0308), stops the run.
- The agent then prints the lines a human would add, and saves them to `permission-request.json`.
- Invalid requests, such as `process.spawn`, are shown as not grantable.

## Offline guarantee

- Ollama is reached only at `OLLAMA_HOST` (default `127.0.0.1:11434`), and the address must be loopback: `127.x`, `::1` or `localhost`. Hostnames are never resolved.
- Any other host is refused with exit 3 before any connection.
- On macOS the tests run the agent under `sandbox-exec` with a profile that kills the process on any non-loopback connection. A canary test proves the kill works.

## Logs

Each run gets a folder, `~/.cache/kavach/runs/<id>/` (or `--runs-dir`), holding:

- `task.md` and `kavach.toml`, copies of the inputs;
- `run.json`, the summary;
- one folder per attempt, `attempt-NN/`, with `request.json`, `response.json`, `reply.md`, `main.kv` and `diagnostics.json`.

Exit codes: 0 solved, 1 gave up, 3 non-local host, 5 approval needed, 64 usage, 65 bad input, 69 Ollama unavailable, 70 manifest changed during the run.

## Demo

Run `scripts/agent-demo.sh` to try all five tasks in `tasks/`. It runs each task inside the sandbox, then runs each accepted program under the enforcing runtime and compares the output with `expected.txt`.

Latest run with `qwen2.5-coder:7b` (temperature 0):

- **line-stats:** solved in 3 attempts. Its output matched `expected.txt` once the Phase 4 runtime fix for single-file permissions was in.
- **save-report:** correctly stopped to ask for `fs.write("./out")`.
- **csv-total, number-lines, word-freq:** gave up after 5 attempts each.

The demo's success rate is low with a 7B model. Phase 5 measures it properly.
