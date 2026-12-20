# Kavach

A small programming language for AI-written code where every function declares its permissions in its type. Code that tries to do anything it did not declare does not compile. Programs compile to WebAssembly and run in Wasmtime with only the permissions a human approved.

Status: Phase 2. The parser, canonical formatter, type checker and permission checker work. `kavach check` checks a program against the `kavach.toml` next to it. WebAssembly code generation and the runtime come in Phase 3.

```
cargo build
target=~/.cache/kavach/target/debug
$target/kavach check examples/accept/04-word-count/main.kv
$target/kavach check --json some/program.kv
$target/kavach fmt --check examples/accept/04-word-count/main.kv
$target/kavach explain E0102
```

- [Specification](docs/spec.md)
- [Threat model](docs/threat-model.md)
- [Prior art](docs/prior-art.md)
- [Example programs](examples/)
- [Compiler internals](docs/compiler.md)
- [Soundness notes](docs/soundness-notes.md)

## Repository hygiene

Build output, caches and generated data live in `~/.cache/kavach`, never in this folder.

- `make disk-check` prints the size of the project and the cache, and fails if the project exceeds 50 MB or holds any file over 5 MB.
- `./scripts/fuzz.sh [seconds] [parse|perm]` fuzzes the parser and checker, or the permission rules, keeping its corpus in `~/.cache/kavach/fuzz`.
- `make kavach-clean` deletes `~/.cache/kavach`. Everything rebuilds from the repository alone.

## License

Apache-2.0. See [LICENSE](LICENSE).
