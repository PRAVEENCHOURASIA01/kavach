# Packages and the lockfile

A package is a directory with a `kavach.toml` and a `lib.kv`. Its `[permissions]` are a ceiling: every function in `lib.kv` is checked against that manifest, so a package that declares `fs_read = ["./data"]` can't contain a function that needs `env.read` or `net.connect`.

A project lists packages by local path:

```toml
[dependencies]
textutil = { path = "./deps/textutil" }
```

`kavach lock` hashes each package's `kavach.toml` and `lib.kv` with SHA-256 into `kavach.lock`, and prints each package's permission ceiling for review. `kavach lock --check` fails if the lockfile is out of date.

## Resolution

Imports resolve against the lockfile only:

- A dependency missing from `kavach.lock` is error E0401.
- A dependency whose files no longer match the locked hash is also E0401, and the message shows the new hash. Accepting a changed package therefore takes a deliberate `kavach lock`, which shows up in review as a diff to `kavach.lock`.

## Calls and permissions

Main code calls package functions as `textutil.shout(s)`. Calls inside a package resolve within the package.

A package's functions keep their `needs` clauses after linking. A caller must still declare everything it reaches, and the project's own manifest must grant it. The permission a program actually holds is therefore covered by all of these:

- the project manifest,
- the package's ceiling,
- the `needs` clause of every function on the path.

## Limits in v0.1

- Packages hold functions only (no structs, enums, aliases or constants).
- Packages can't have dependencies of their own.
- Packages come only from local paths; there is no registry or download.
- Package names must be lower_snake_case and must not be a standard-library module name.
