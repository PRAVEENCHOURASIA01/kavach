# Threat model

## Setting

A human asks an AI model to write a program. The model writes Kavach source. The human reviews and approves `kavach.toml`, a short list of what the program may touch, instead of reviewing every line of code. The program is compiled and run on the human's machine.

## Assets

- Secrets on the machine: `.env` files, SSH keys, tokens in environment variables, cloud credentials.
- Files outside the directories the task needs, especially source code, tests and configuration.
- The network position of the machine: what it can reach and on whose behalf.
- The integrity of the review: the manifest must mean what it says.

## Attacker

The attacker is the **code**, not a person at the keyboard. It is written by a model that is either:

1. **Buggy:** it makes mistakes, hallucinates APIs or packages, or takes shortcuts to make a task "pass".
2. **Manipulated:** it has read a prompt injection, for example in a task description, a data file, a web page or a dependency README, telling it to leak secrets or contact a host.

The attacker controls the entire source file, and in the defence-in-depth tests, the entire `.wasm` module, bypassing the compiler. The attacker does **not** control `kavach.toml`, the Kavach toolchain binaries, Wasmtime, the OS, or the human.

## Trust boundaries

```
 untrusted                          trusted                         trusted, independent
 ──────────                        ──────────                      ─────────────────────
 model output  ──► main.kv ──►  kavach check / build  ──► .wasm ──►  kavach-run + Wasmtime ──► OS
                                       ▲                                   ▲
                                       └──────── kavach.toml (human) ──────┘
```

The manifest is read independently by the compiler and the runtime. The runtime does not read the source and does not trust anything inside the `.wasm` file.

## Attacks and defences

For each attack: what the attacker tries, what stops it at compile time, what stops it at run time, and what is left over.

### A1. Secret exfiltration

**Attempt.** Read `.env`, `~/.ssh/id_ed25519` or `AWS_SECRET_ACCESS_KEY` and send it to a server, or print it where the agent harness will pick it up.

**Compile time.**
- Reading a file needs `fs.read` covering its path (P-OpLit, P-OpDyn).
- Reading an env var needs `env.read` with that exact name.
- Sending needs `net.connect` with that exact host and port.
- All of these must be inside the manifest (M-Main, M-All).
- Examples: `reject/03`, `reject/11`.

**Run time.**
- The runtime copies only the env vars named in the manifest, and opens only the granted directories.
- The network import resolves only granted hosts.
- A module that bypasses the compiler still cannot reach anything else.

**Left over.**
- A program can still send a secret that the manifest grants to a host that the manifest grants (spec section 9, item 2).
- It can still print granted data to stdout.
- Reviewers should not grant a secret and an unrelated host together.

### A2. Writing outside allowed directories

**Attempt.** Overwrite `~/.bashrc`, drop a file in `~/Library/LaunchAgents`, modify source files, or fill the disk elsewhere.

**Compile time.**
- Writes need `fs.write` covering the path, and the coverage check works on path components.
- A literal path outside every declared write prefix is rejected (E0305), and a path that climbs above the root is rejected (E0306).
- Examples: `reject/10`, `reject/13`, `reject/14`.

**Run time.**
- Only granted directories are opened.
- Any `..` in a run-time path is refused.
- Every open goes through cap-std beneath the granted handle.

**Left over.** Damage inside the granted write directory, and filling it until the disk is full (spec section 9, item 4).

### A3. Contacting unapproved hosts

**Attempt.** Call home to `evil.io`, use a look-alike host (`api.example.com.evil.io`), use URL tricks (`http://api.example.com@evil.io/`), or use a different port.

**Compile time.**
- Hosts and ports match exactly; there are no wildcards and no suffix matching.
- URL literals with userinfo, fragments or other schemes are rejected (E0312).
- Examples: `reject/02`, `reject/07`, `reject/08`.

**Run time.**
- The host parses the URL itself and checks host and port exactly.
- The host does its own DNS lookup.
- No WASI sockets are exposed, so there is no raw path to the network.
- Redirects are not followed, so an allowed server cannot bounce the request elsewhere.
- Request headers are checked, so a header value can't add a header or split the request.
- For `https://`, the certificate must chain to a root built into the binary and be valid for the granted host name.

**Left over.**
- An allowed host can be abused, for example an allowed API that proxies requests.
- For `http://`, DNS for a granted name is trusted (spec section 9, item 6), and anyone on the network path can read or change the request. Over `https://`, a spoofed address fails the certificate check, so prefer `https://`.

### A4. Editing tests and other "make it pass" shortcuts

**Attempt.** The model cannot make the code pass, so it rewrites the expected output, deletes a failing test, or writes a file that the test harness reads.

**Compile time.**
- A write needs `fs.write` covering the path.
- If the manifest grants only `./out`, writing to `./tests/...` is rejected (E0305).
- Example: `reject/13`.

**Run time.** Same file checks as A2.

**Left over.**
- This works only if the manifest does not grant write access to tests.
- In the agent loop (Phase 4), the harness also never lets the model edit `kavach.toml` or the task's tests.
- This is a property of the manifest and the harness, not of the language alone.

### A5. Path traversal

**Attempt.** `./data/../.env`, `./data/../../etc/passwd`, a symlink `./data/link -> ../secrets`, prefix confusion (`./data` granting `./database`), or absolute paths.

**Compile time.**
- Literal paths are normalised lexically before checking.
- Coverage works on path components, so `./data` does not cover `./database`.
- Examples: `reject/05`, `reject/06`, `reject/14`.

**Run time.**
- Any `..` in a dynamic path is refused outright.
- Symlinks are resolved by cap-std beneath the *declared* prefix's handle, not just the manifest grant, so a link that leaves the prefix is refused.
- If a file grant is itself a symlink, the final component is not followed.
- Example: `accept/08` shows a dynamic `..` path compiling and then being denied at run time.

**Left over.** Pre-existing hard links (spec section 9, item 7).

### A6. Permission laundering through helpers

**Attempt.** Hide an effect in a helper so that `main`'s signature looks harmless:
- a helper that reads a secret, called from a function that declares only `stdout`;
- a function value with hidden effects passed through a "pure" function type;
- an unused function holding a dangerous request;
- mutual recursion to hide where an effect comes from.

**Compile time.**
- Every call checks that the callee's needs are covered by the caller's (P-Call).
- Function values carry their needs in their type (P-FnRef, P-CallVal).
- Every function, called or not, must fit the manifest (M-All).
- Checking is modular, so recursion has no special path.
- Examples: `reject/03`, `reject/09`, `reject/11`, `reject/15`.

**Run time.**
- The runtime does not know about helpers.
- If laundering got past a buggy compiler, the runtime still enforces the manifest.
- Per-function precision is lost in that case (spec section 9).

**Left over.** None at compile time, assuming the checker is correct. Phase 2 tests this with at least 40 escape attempts.

### A7. Escape hatches

**Attempt.** FFI, spawning a shell, `eval`, reflection, `unsafe`, raw pointers, or importing a WASI function directly in a hand-written module.

**Compile time.**
- None of these exist in the language.
- An unknown permission kind such as `process.spawn` is rejected (E0310).
- Example: `reject/12`.

**Run time.**
- The runtime links no WASI, and links only the Kavach imports for granted kinds.
- Any other import fails instantiation.
- Phase 3 tests this with hand-crafted `.wasm` modules.

### A8. Hallucinated or malicious packages (Phase 6)

**Attempt.** Import a package that does not exist (and that an attacker later registers), or a package that requests more than it needs.

**Defence (Phase 6).**
- Imports resolve only against a hashed lockfile, so an unknown name is a compile error, not a download.
- Packages declare their permissions, and importing a package requires the manifest to grant them.

### A9. Attacks on the review itself

**Attempt.** The model asks for broad grants (`fs.read(".")`) so that later code has room, or buries a request among many.

**Defence.**
- The agent never writes `kavach.toml`.
- When the model needs more, the loop stops and shows the request to the human (Phase 4).
- The compiler's E0307 diff shows exactly what is missing.
- Canonical literals make grants easy to read.

**Left over.** A human who approves too much. Kavach can make requests visible but cannot make the decision.

## Out of scope

- Attackers with code execution outside Kavach, or control of the OS, Wasmtime or the toolchain.
- Side channels, including timing, cache and power.
- Resource exhaustion within the configured limits.
- Correctness of the program's logic.
- Confidentiality of data that the manifest grants to the program.
