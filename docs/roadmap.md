# Where Kavach is going

## The problem

AI assistants now write and run code for people: cleaning spreadsheets, summarising folders of documents, calling APIs. That code usually runs with everything the person can do: every file, every network host, every secret in the environment.

While it works, the assistant also reads text nobody checked: documents, web pages, emails, tool results. That text can carry a prompt injection. There is no complete fix for prompt injection inside the model, so the dependable defence is to limit what the code can do.

## Kavach's answer

A person approves a short, readable list: which folders, which hosts, which environment variables. Programs then run only within that list.

- **Programs declare their permissions in their code,** down to paths, hosts and variable names.
- **Permissions are checked before anything runs.** The error names the exact permission that is missing, so the assistant can ask for it and the person decides.
- **The runtime enforces the same list again on every access.** A compiler bug alone can't widen it.
- **Package permissions are capped by each package's own manifest.** Process-level sandboxes can't do this; they can't tell your code from a dependency's.
- **It's light:** one small binary, with no containers, daemon or cloud account.

The cost is honest and real. Programs must be written in Kavach, a small new language, and container or OS sandboxes can run any existing code. Kavach is worth that cost where the code is new and written by an AI anyway, and where the person's approval needs to mean something.

## Who it's for, in order

1. **People who use AI assistants that support MCP,** and want them to work on their files and APIs without handing over the whole machine.
2. **Teams building agents that run model-written code.** They need approvals, policies and an audit trail.
3. **Platform builders** who want to embed a permission-checked runtime.

## Milestones

1. **Agent-ready (done in v0.2.0).** The MCP server teaches the language to the assistant and runs code sent as text.
   - It runs programs only under permissions the person approved, through the client's own prompt or a terminal command.
   - Approvals are pinned to the exact manifest, so any change needs a new approval.
   - Every run is logged.
2. **Everyday tasks (done in v0.3.0).** These were the gaps that stopped most everyday jobs.
   - `Dec`, exact decimals for money, with the `dec` module.
   - `csv` reads quoted fields, records keyed by the header, and other separators, and writes CSV back.
   - `Json` values with a strict parser, accessors that return `Result`, and builders.
   - `Date` with calendar arithmetic, and RFC 3339 timestamps in UTC.
   - HTTPS with built-in root certificates, and `net.request` for methods, headers and response headers.
3. **Easy install (done in v0.3.0).** Installing takes one command, and no build is needed.
   - On every tag, CI builds binaries for macOS (Apple silicon and Intel) and static binaries for Linux (x86_64 and arm64). It tests them, including on four Linux distributions, and publishes them with checksums and build provenance.
   - A one-line installer checks the download before installing.
   - A Homebrew tap installs with `brew install PRAVEENCHOURASIA01/kavach/kavach`.
4. **Reviewable changes (started).** A person should be able to review an AI's change by reading what it promises, not every line it wrote.
   - `example` promises and `kavach review`, which reports permissions, changed functions, and which promises hold, old ones included ([review.md](review.md)). Started after v0.3.0.
   - `kavach check`, the agent loop and the MCP server run the examples, so the assistant fixes a broken promise (E0501) before a person reviews anything.
   - `kavach review --markdown` and a GitHub Actions workflow that posts the report on pull requests.
   - Next: `ensures` promises checked on every call, and JSON output for other tools.
5. **Evidence.** A fair benchmark against Python in a strict sandbox, success rates with frontier models through MCP, and a public prompt-injection demo.
6. **Embedding.** A library API with Python and TypeScript bindings, policy files, and audit export.
7. **Ecosystem.** Reviewed packages, or "skills", with permission ceilings that people approve once.

A public launch makes sense after milestones 1 to 5. Before that, a first-time user would too often hit a missing feature.

## How we'll know it's working

- A new user goes from install to a first approved run in under five minutes.
- Frontier models succeed on KavachBench nearly as often as with Python.
- Zero unauthorized effects, measured against a fair baseline.
- People outside this repository use Kavach in their own agents, and report issues from real use.

## What Kavach won't try to be

- A general-purpose language competing with Python.
- A replacement for virtual machines when you need to run existing, arbitrary code.
- A defence for an assistant that also has an unrestricted shell. Kavach protects you when it is the assistant's way to run code.
