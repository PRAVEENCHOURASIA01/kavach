# Kavach

A small programming language for AI-written code where every function declares its permissions in its type. Code that tries to do anything it did not declare does not compile. Programs compile to WebAssembly and run in Wasmtime with only the permissions a human approved.

Status: Phase 0 (design and specification). No compiler code yet.

- [Specification](docs/spec.md)
- [Threat model](docs/threat-model.md)
- [Prior art](docs/prior-art.md)
- [Example programs](examples/)

## Repository hygiene

Build output, caches and generated data live in `~/.cache/kavach`, never in this folder.

- `make disk-check` prints the size of the project and the cache, and fails if the project exceeds 50 MB or holds any file over 5 MB.
- `make kavach-clean` deletes `~/.cache/kavach`. Everything rebuilds from the repository alone.

## License

Apache-2.0. See [LICENSE](LICENSE).
