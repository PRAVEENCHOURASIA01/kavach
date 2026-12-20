# Prior art

This note summarises the systems Kavach borrows from and states what Kavach does differently. It is deliberately short. The honest summary is that **no single mechanism in Kavach is new**. The contribution is the combination: effects bound to concrete resources, a manifest a human approves, two independent enforcement layers, and a language small enough for 7B-class models to write reliably.

## The problem being addressed

- Veracode's 2025 GenAI Code Security Report tested more than 100 models on 80 tasks chosen to expose CWE weaknesses and found OWASP Top 10 vulnerabilities in 45% of the outputs. Newer and larger models did not do better. These are curated tasks, and the report is from a vendor of scanning tools, so the figure describes model behaviour on those tasks rather than a share of all AI-written code. [Veracode report](https://www.veracode.com/resources/genai-code-security-report/), [Help Net Security summary](https://www.helpnetsecurity.com/2025/08/07/create-ai-code-security-risks/)
- Spracklen et al., *We Have a Package for You!* (USENIX Security 2025), generated 576,000 code samples with 16 LLMs and found that models frequently recommend packages that do not exist. An attacker can publish a malicious package under such a name. [USENIX](https://www.usenix.org/conference/usenixsecurity25/presentation/spracklen), [arXiv 2406.10279](https://arxiv.org/abs/2406.10279)

Kavach does not try to make the model write correct or secure logic. It bounds what the program can do, so that a wrong program is still contained.

## Deno permissions

Deno denies most I/O by default and grants it with runtime flags such as `--allow-read=/app` and `--allow-net=github.com`, including wildcard subdomains like `*.example.com`. Enforcement is in the runtime, not the OS. Deno checks file permissions against a symlink's own location rather than its target, with extra checks for sensitive system paths, and creating symlinks needs unrestricted read and write. [Deno permissions reference](https://docs.deno.com/runtime/reference/permissions/), [Deno security guide](https://docs.deno.com/runtime/fundamentals/security)

What Kavach does differently:

- Permissions are **per function and checked at compile time**, not only per process at runtime. A helper declared `needs fs.read("./data")` cannot read `./secrets` even if the program as a whole is granted `./secrets`.
- Path access resolves symlinks **beneath** the granted directory (see WASI and cap-std below), so a symlink inside the grant that points outside it is refused, not followed.
- No wildcard hosts in the MVP. Hosts match exactly.
- No `--allow-all` equivalent and no prompt at run time. The manifest is the only source of authority.

## WASI and cap-std

WASI gives a WebAssembly module no ambient authority. Files are reachable only through directory handles the host preopens. Wasmtime's WASI implementation is built on cap-std, which opens paths relative to a directory handle and refuses `..` and symlink escapes. For sockets, Wasmtime denies all addresses by default and lets the embedder install a check that is called with a resolved `SocketAddr` (an IP and port) for each use, plus a separate switch for name lookup. [wasmtime-wasi sockets source](https://docs.wasmtime.dev/api/src/wasmtime_wasi/sockets/mod.rs.html), [Wasmtime issue #7694](https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.237694.20.5B.60wasi.3Asockets.2Fip-name-lookup.23reso.2E.2E.2E.html)

What Kavach does differently:

- Kavach reuses cap-std for path containment.
- Kavach does **not** expose WASI sockets to the guest. The socket check sees IP addresses only, so a manifest that names `api.example.com` cannot be enforced there without trusting the guest's own DNS lookups, and DNS answers can change between lookup and connect. Instead the host provides one import, `kv_net_connect(host, port, ...)`, which checks the host name against the manifest, performs the lookup itself and connects to the address it resolved.
- WASI capabilities are coarse (a directory handle, a network handle). Kavach adds a static, per-function layer on top.

## Austral

Austral is a systems language with linear types. Capabilities are linear values minted from a single `RootCapability` given to `main`, so a function can only touch the filesystem or network if a capability value is passed to it, and that value cannot be duplicated. [Austral tutorial: capability-based security](https://austral.github.io/tutorial/capability-based-security), [How capabilities work in Austral](https://borretti.me/article/how-capabilities-work-austral)

What Kavach does differently:

- Authority is written in the **signature** (`needs ...`) instead of being threaded as values through arguments and return values. This is less flexible (no attenuated capability objects at run time) but much easier for small models to write and for humans to review: the permission of every function is visible on one line.
- Kavach permissions name concrete resources (path prefixes, host and port, environment variable names). Austral capabilities are library-defined types.
- Austral has no runtime enforcement layer; Kavach has two layers.

## Pony, E and Joe-E (object capabilities)

In the object-capability model, authority is held only by references: code can affect what it has been handed a reference to, and nothing else. There is no ambient authority such as a global `open()`. E and Joe-E (a capability-safe subset of Java) are the classic examples. Pony applies the same rule to I/O through an `AmbientAuth` token given to `Main`, and adds reference capabilities (`iso`, `val`, `ref`, ...) that govern aliasing and sharing between actors.

What Kavach does differently:

- Kavach is not an object-capability language. It has ambient operations (`fs.read_text(path)` is a plain call) but forbids using them unless the enclosing function's signature declares them. This is an effect discipline, not a reference discipline.
- The trade-off is deliberate: object capabilities make delegation and attenuation natural, but they require the model to plumb capability objects correctly, which small models do badly. Declared effects keep the code close to ordinary code.

## Wyvern

Wyvern (CMU and collaborators) is the closest research system. It combines capability-safe modules with a capability-based effect system whose effect annotations sit in module interfaces, so a reader can see which resources a module may use without reading its code. Melicher's dissertation formalises and proves authority safety, and later work on bounded abstract effects separates effects on different resource objects. [Melicher, Controlling Module Authority Using Programming Language Design](https://kilthub.cmu.edu/articles/Controlling_Module_Authority_Using_Programming_Language_Design/11926761), [Craig, Potanin, Groves, Aldrich, OCAP 2017](https://potanin.github.io/files/CraigPotaninGrovesAldrichOCAP2017.pdf)

What Kavach does differently:

- Kavach's effects are at function granularity and carry literal resource arguments (`fs.read("./data")`) rather than abstract effect members.
- Kavach is not proven sound. Wyvern's core calculus is. Kavach instead relies on a second, independent runtime layer to contain checker bugs.
- Kavach targets AI generation and human review of a manifest, with a benchmark against a baseline.

## Koka and Effekt (effect systems)

Koka infers row-polymorphic effect types for every function (`total`, `exn`, `div`, `console`, user-defined effects) and supports effect handlers. Effekt is a research language with lexically scoped effect handlers and capability-passing semantics.

What Kavach does differently:

- No inference and no effect polymorphism in the MVP. Every function states its effects explicitly. This makes checking modular (each function is checked against its own signature) and error messages local, at the cost of verbosity.
- No user-defined effects and no handlers. The effect set is fixed and each effect names a concrete OS resource.
- Effects are parameterised by resource (path prefix, host and port), which Koka's built-in effects are not.

## Supply-chain capability analysis: Capslock, Cackle, LavaMoat

- **Capslock** (Google) statically traces which privileged standard-library operations (file, network, exec, ...) each Go package can transitively reach, and reports changes between versions. [Google Security Blog](https://security.googleblog.com/2023/09/capslock-what-is-your-code-really.html), [deps.dev integration](https://blog.deps.dev/capslock/)
- **Cackle** (`cargo-acl`) checks which API categories each crate in a Rust dependency tree uses against an allow-list in `cackle.toml`. [cackle on GitHub](https://github.com/cackle-rs/cackle), [author's write-up](https://davidlattimore.github.io/posts/2023/10/09/making-supply-chain-attacks-harder.html)
- **LavaMoat** applies per-package policies to JavaScript dependencies at run time.

What Kavach does differently:

- These tools analyse an existing, permissive language after the fact, which means they over- or under-approximate (reflection, `unsafe`, FFI, configuration gaps). Kavach removes those escape hatches from the language, so the analysis is the type checker and is exact for the operations the language has.
- Kavach's dependency phase (Phase 6) borrows their idea that packages declare and are granted capabilities, and adds a hashed lockfile so a hallucinated package name is a compile error rather than a download.

## Summary table

| System | Where authority is stated | Granularity | Static check | Runtime check | Escape hatches |
|---|---|---|---|---|---|
| Deno | CLI flags | process, path/host | no | yes | `--allow-all`, FFI with flag |
| WASI / cap-std | host preopens | module, directory | no | yes | host-defined |
| Austral | capability values | value | yes (linear types) | no | FFI |
| Pony / E | object references | object | yes | no | FFI (Pony) |
| Wyvern | module interfaces | module, abstract effect | yes (proved) | no | none in core |
| Koka | inferred effect rows | function, effect label | yes | no | FFI |
| Capslock / Cackle | external tool config | package or crate | yes (approximate) | no | reflection, unsafe |
| **Kavach** | **function signatures + manifest** | **function, path prefix / host:port / env name** | **yes** | **yes, independent** | **none** |
