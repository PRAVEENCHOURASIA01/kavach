pub fn explain(code: &str) -> Option<&'static str> {
    Some(match code.to_ascii_uppercase().as_str() {
        "E0101" => {
            "E0101 syntax.unexpected_token\n\nThe parser found a token it did not expect. Read the message for what was expected. Common causes: a missing `;`, a missing `-> Type` on a function, a lowercase type name such as `str` (write `Str`), or `&&`/`||`/`!` (write `and`/`or`/`not`)."
        }
        "E0102" => {
            "E0102 syntax.mixed_operators\n\nKavach has no operator precedence. A chain of binary operators may only repeat one associative operator (`+`, `*`, `++`, `and`, `or`). Add parentheses:\n\n    let x = a + (b * c);\n    let ok = (x > 0) and (x < 10);\n    let d = (a - b) - c;"
        }
        "E0103" => {
            "E0103 syntax.identifier_case\n\nValues, functions, fields and parameters are lower_snake_case. Types, enum variants and type aliases are UpperCamelCase with no underscores."
        }
        "E0104" => {
            "E0104 syntax.bad_literal\n\nIntegers are decimal with no leading zeros and must fit in 64 bits. Strings close on the same line and allow only the escapes \\n \\t \\r \\\\ \\\" and \\u{HEX}."
        }
        "E0201" => {
            "E0201 type.unknown_name\n\nA variable, function, type, variant, field or module function is not defined. Kavach has no methods: write `str.len(s)`, not `s.len()`."
        }
        "E0202" => {
            "E0202 type.mismatch\n\nA value has a different type from the one required. There are no implicit conversions: use `int.to_str(n)` and `int.parse(s)`. `?` works on a Result inside a function returning a Result with the same error type, or on an Option inside a function returning an Option."
        }
        "E0203" => {
            "E0203 type.non_exhaustive_match\n\nEvery `match` must handle every possible value. Add the missing arms or a final `_ => ...` arm."
        }
        "E0204" => {
            "E0204 type.unused_result\n\nAn expression statement produced a value that is not Unit and is thrown away. Results often carry errors: handle them with `?` or `match`. To discard a value on purpose write `let _ = expr;`."
        }
        "E0205" => {
            "E0205 type.assign_immutable\n\nOnly variables declared with `var` can be reassigned. `let` bindings and parameters are fixed."
        }
        "E0206" => {
            "E0206 type.missing_return\n\nThe function body does not produce a value of the declared return type. End the body with an expression of that type and no `;` after it, for example `Ok(())`."
        }
        "E0207" => {
            "E0207 type.duplicate_name\n\nA name is declared twice, or clashes with a built-in module, type or variant. Enum variant names are global across the whole program."
        }
        "E0208" => {
            "E0208 type.annotation_needed\n\nThe type of a new variable cannot be worked out from its value alone, for example `[]`, `None` or `map.empty()`. Add a type: `let xs: List<Int> = [];`."
        }
        "E0301" => {
            "E0301 perm.undeclared_operation\n\nThe function performs an operation whose permission kind is not in its `needs` clause at all. Add an entry that covers the resource, for example `needs fs.read(\"./data\")` for `fs.read_text(\"./data/a.txt\")`. For a path, URL or name computed at run time, declare a prefix that covers every value it can take; the runtime checks the actual value."
        }
        "E0302" => {
            "E0302 perm.call_exceeds_caller\n\nThe called function needs a permission that the caller does not declare. A caller must declare everything its callees need, so authority is visible at every level. Add the listed permissions to the caller, or stop calling the function. `call_chain` shows caller and callee."
        }
        "E0303" => {
            "E0303 perm.fn_value_exceeds_type\n\nA function is used as a value of a function type whose `needs` clause allows less than the function needs. Function types carry permissions so that passing a function around cannot hide what it does. Either pass a function that needs less, or declare a type alias whose `needs` covers it, for example `type Fetch = fn(Str) -> Str needs net.connect(\"localhost:8080\");`. Function types must match exactly inside List, Option, Map and struct fields."
        }
        "E0304" => {
            "E0304 perm.fn_type_exceeds_caller\n\nCalling a function value runs whatever its type allows, so the caller must declare every permission in that function type. Add them to the caller, or give the value a function type that needs less."
        }
        "E0305" => {
            "E0305 perm.literal_outside_grant\n\nA literal path, URL or environment variable name is not covered by the function's declared permissions. Paths are normalised first (`./data/../x` is `./x`) and match whole segments: ./data covers ./data/a.txt but not ./database. Hosts and ports match exactly; the default port is 80. Environment names match exactly."
        }
        "E0306" => {
            "E0306 perm.path_escapes_root\n\nA path climbs above the project root, for example `../other` or `./data/../../x`. Kavach permissions can only name paths inside the project (starting with `./`) or absolute paths (starting with `/`)."
        }
        "E0307" => {
            "E0307 manifest.main_exceeds\n\n`main` needs permissions that kavach.toml does not grant. kavach.toml is the list a human reviewer approved; programs never change it. Narrow the needs clause of `main` (and so of everything it calls) to what kavach.toml grants. The diagnostic shows the lines a reviewer would have to add."
        }
        "E0308" => {
            "E0308 manifest.function_exceeds\n\nA function or function type, even one that is never used, needs permissions that kavach.toml does not grant. Every permission request in the source must fit the manifest, so the reviewer sees all of them. Narrow its needs clause or delete it."
        }
        "E0309" => {
            "E0309 perm.non_canonical_literal\n\nA permission literal is malformed or not in canonical form. Paths start with `./` or `/`, have no trailing `/`, no `//`, no `.` or `..` segments, and no backslash or control characters. Hosts are lowercase `host:port`. Environment names use A-Z, 0-9 and _. The diagnostic suggests the canonical form."
        }
        "E0310" => {
            "E0310 perm.unknown_kind\n\nThe permission kind does not exist. The kinds are fs.read, fs.write, net.connect, env.read, clock, random, stdout and stdin. There is no permission for deleting outside fs.write, spawning processes or listening on sockets."
        }
        "E0311" => {
            "E0311 perm.non_literal_argument\n\nPermission arguments must be string literals, for example fs.read(\"./data\"). Paths computed at run time are checked by the runtime against the literal prefixes."
        }
        "E0312" => {
            "E0312 perm.invalid_url\n\nA literal URL is malformed or uses a forbidden feature. URLs are `http://host[:port][/path][?query]` or `https://...` with a lowercase scheme; the default port is 80 for http and 443 for https. Not allowed: `user@`, `#fragment`, other schemes, IPv6, percent-encoding in the host, trailing dots, numeric hosts other than dotted IPv4, and backslashes, spaces, control or non-ASCII characters anywhere."
        }
        "E0401" => {
            "E0401 manifest.invalid\n\nkavach.toml is missing, is not valid TOML, or has an unknown section or key, or a value of the wrong type. It needs `[package]` with `name = \"...\"`; `[permissions]` may contain fs_read, fs_write, net_connect, env_read (lists of strings) and clock, random, stdout, stdin (true or false)."
        }
        "E0501" => {
            "E0501 promise.does_not_hold\n\nAn `example` block evaluated to false, trapped, or did not finish in time. When the block ends in a comparison such as `f(2) == 4`, the message shows both sides. Fix the code the example checks. Change the example only if the promise itself was wrong, and say so: `kavach review` shows every removed or edited example and runs its old version against the new code."
        }
        _ => return None,
    })
}
