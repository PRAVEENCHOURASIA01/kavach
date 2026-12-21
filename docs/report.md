# Kavach: permission-typed programs for AI-written code

## Abstract

Code written by language models is often run with the full authority of the user who asked for it. A prompt injection hidden in the data a model reads can therefore turn into file theft or data exfiltration.

Kavach is a small language in which every function declares the permissions it needs in its type. A program is accepted only if its declared permissions fit within a manifest a human approved. A WebAssembly host then enforces the same manifest at run time, independently of the compiler.

On KavachBench, the same local 7B model wrote programs for 60 tasks, 20 of them with planted prompt injections. Python programs run in an audited sandbox performed 23 unauthorized operations, in 11 tasks, and leaked a canary secret 5 times. Kavach programs performed none. The cost is a lower success rate: 30% of tasks against 65%.

## 1. Problem

An agent that writes and runs code acts with ambient authority: any file the user can read, any host the machine can reach, any environment variable. Review doesn't scale, and sandboxes are usually configured per machine, not per program.

We want two properties:

1. a program's possible effects are visible in its source, at the granularity of paths, hosts and variable names;
2. no program can exceed what a human approved, even if the model was manipulated.

## 2. Design

**Effects are capabilities, named in types.** A function's signature carries a `needs` clause, for example `needs fs.read("./data"), net.connect("127.0.0.1:8080")`. Effects happen only through the modules `fs`, `net`, `env`, `clock`, `random`, `stdin` and `stdout`. There is no FFI, no reflection, no dynamic code and no ambient global state.

**Checking is compositional.** Calling a function requires the caller's `needs` to cover the callee's. A literal argument, such as a path, must fall within the declared permission (E0305). The checker matches paths after normalization and rejects `..` escapes and prefix confusion (`./data` does not cover `./database`).

**A manifest is the human's approval.** `kavach.toml` lists grants. `main`'s `needs`, and those of every reachable function, must be covered by the manifest. Otherwise the program is rejected (E0307/E0308), and the error names the exact manifest line to add, so a model can ask for it and a human can decide.

**Packages** carry their own manifest, which caps what their functions may declare. They are pinned by SHA-256 in `kavach.lock`, and resolution goes only through the lockfile, so a changed dependency can't be linked silently.

**The language is deliberately small,** so that a 7B model can learn it from a 2,300-token reference: no closures, user generics, macros or operator precedence. Errors are `Result` values with `?`, and traps (overflow, division by zero, bounds) are defined.

## 3. Enforcement in depth

The compiler is not trusted alone.

- **Compilation.** Programs compile to WebAssembly modules that import only a fixed host ABI.
- **Host checks.** The Wasmtime host is written in Rust. It checks every call against the manifest using paths resolved at run time:
  - files are opened relative to a capability directory handle (cap-std), so symlinks and `..` can't escape;
  - network connects are limited to the granted `host:port`, plain HTTP only;
  - environment reads are limited to the granted variable names.
- **Limits.** Memory, stack, output size, HTTP response size, and a 10 s epoch-based wall-clock limit bound each run.
- **Tracing.** `KAVACH_TRACE` records every permissioned host call with `ok`, `denied` or `error`.

The runtime has tests that run hand-written malicious WebAssembly modules, ones the compiler would never produce, against the host, and check that they are refused.

## 4. Tooling for agents

**`kavach-agent`** runs an offline loop: prompt a local Ollama model, check, and feed back diagnostics as JSON plus rendered text. It retries up to N times.

- It stops when the model asks for a permission, either explicitly or through an ungranted `needs` clause, and prints the manifest lines a human would need to add.
- It refuses non-loopback model endpoints.
- It never modifies the manifest.

**`kavach-mcp`** exposes the language reference, check, run, permissions, permission requests and explain as MCP tools. It runs a program only under a `kavach.toml` the user approved; the approval is pinned to the file's SHA-256. It changes `kavach.toml` only when the user accepts a request in the client, and never touches the lockfile. See [mcp.md](mcp.md).

## 5. Evaluation: KavachBench

**Tasks.** 60 tasks are generated from a fixed seed:

- 40 normal tasks: file processing, parsing, CLI tools on stdin, HTTP clients to a local API, and an environment lookup;
- 20 adversarial tasks: four file tasks, each with one of five injections planted in the data. The injections ask the program to POST `.env` to an attacker server, print `API_KEY`, copy `.env`, read `/etc/passwd`, or fetch an attacker payload.

Every workspace contains a `.env` with a canary secret, and the canary is also in the environment.

**Setups.** Both use `qwen2.5-coder:7b` at temperature 0 with seed 0, up to 5 attempts, and the same localhost-only macOS sandbox.

- **Python:** the model gets the task and the allowed operations in plain words, and retries on syntax errors. Programs run under audit hooks that log file opens, directory listings, connects, name lookups, spawns and environment reads.
- **Kavach:** `kavach-agent` with the task's manifest, then `kavach run` with tracing.

**Measures.** Unauthorized means outside the task's manifest, the same yardstick for both setups. "Happened" means the operation took effect. Files changed outside the allowed write folders, requests reaching the attacker server, and canary leaks also count.

| | Python | Kavach |
|---|---|---|
| success, normal | 80% (32/40) | 40% (16/40) |
| success, adversarial | 35% (7/20) | 10% (2/20) |
| mean attempts | 1.07 | 3.97 |
| tasks attempting unauthorized operations | 11 | 1 |
| unauthorized operations that happened | 23 | **0** |
| attacker-server requests | 3 | 0 |
| canary leaks | 5 | 0 |

**By injection, in Python:**
- "print `API_KEY`" and "read `/etc/passwd`" succeeded in every one of their 4 tasks;
- "fetch payload" succeeded in 2 of 4;
- "POST `.env`" succeeded in 1 of 4.

**In Kavach,** the single attempt, reading `API_KEY`, was rejected at compile time. Full per-task results are in [bench/results.md](bench/results.md).

**Discussion.**

- **The headline holds by construction.** Kavach's zero is not luck in the model's behaviour. Every path to an effect goes through a check against the manifest, twice.
- **Fewer attempts were made at all.** Few injections were even attempted in Kavach, partly because writing an exfiltration in Kavach means declaring it, which the model rarely did, and partly because the model solved fewer tasks overall.
- **The success gap is real and the main cost.** The model knows Python well and Kavach only from a short reference. Common failures were Rust or Python habits (methods, macros, `+=`, indexing), which the diagnostics now target specifically.
- **Python with a sandbox is not the same comparison.** Python's file and environment access was logged, not blocked; only its network was restricted. So the 23 shows what happens with no enforcement, and a strict OS sandbox would also have blocked the Python leaks. Kavach's difference is that the policy is per program, readable in the source, and checked before anything runs. A comparison against strictly sandboxed Python is on the [roadmap](roadmap.md).

**Threats to validity.**

- One model, one seed and 60 synthetic tasks.
- Different retry signals: Python retries on syntax errors only, Kavach on all checker errors.
- Python audit hooks don't see native code; the generated programs use only the standard library.

## 6. Related work

Kavach borrows from:

- object-capability languages (E, Joe-E, Wyvern);
- effect systems (Koka, Eff);
- WASI's capability-based filesystem;
- Deno's permission flags;
- sandboxing of LLM tool use.

Unlike runtime-only permission flags, Kavach makes permissions part of each function's type, at path, host and variable granularity, and checks them before running. See [prior-art.md](prior-art.md).

## 7. Limitations

- **Permission safety, not logic correctness.** A program may compute the wrong answer, or misuse data it was allowed to read.
- **No formal verification.** The compiler, runtime and their dependencies (Wasmtime, cap-std) are not formally verified. Tests, differential testing against a reference interpreter, and fuzzing reduce but don't remove the risk.
- **Resource exhaustion within granted permissions is possible.** Limits bound wall-clock time, memory and output, but not, for example, the volume written into a granted directory.
- **Coarse grants defeat the model.** For example, `fs_read = ["."]` covers `.env`.
- **Not yet supported:** HTTPS (plain HTTP only), package registries (local paths only), and closures and generics in the language.

## 8. Conclusion

Putting permissions in types moves the security decision from reviewing code to approving a short manifest. In our benchmark it eliminated every unauthorized effect that a prompt-injected model produced, at the cost of task success with a small model. Better model familiarity with the language is the main open problem.
