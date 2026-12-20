# Kavach

A small programming language for AI-written code where every function declares its permissions in its type. Code that tries to do anything it did not declare does not compile. Programs compile to WebAssembly and run in Wasmtime with only the permissions a human approved.

Status: Phase 1. The parser, canonical formatter and type checker work. Permission checking, WebAssembly code generation and the runtime come in Phases 2 and 3.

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

## Repository hygiene

Build output, caches and generated data live in `~/.cache/kavach`, never in this folder.

- `make disk-check` prints the size of the project and the cache, and fails if the project exceeds 50 MB or holds any file over 5 MB.
- `./scripts/fuzz.sh [seconds]` fuzzes the parser, keeping its corpus in `~/.cache/kavach/fuzz`.
- `make kavach-clean` deletes `~/.cache/kavach`. Everything rebuilds from the repository alone.

## License

Apache-2.0. See [LICENSE](LICENSE).
