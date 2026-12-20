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
            "E0301 perm.undeclared_operation\n\nThe function performs an operation whose permission kind is not in its `needs` clause. Add the permission, for example `needs fs.read(\"./data\")`. (Checked from Phase 2.)"
        }
        "E0302" => {
            "E0302 perm.call_exceeds_caller\n\nThe called function needs a permission that the caller does not declare. A caller must declare everything its callees need. (Checked from Phase 2.)"
        }
        "E0303" => {
            "E0303 perm.fn_value_exceeds_type\n\nA function used as a value needs more permissions than the function type it is stored in allows. (Checked from Phase 2.)"
        }
        "E0304" => {
            "E0304 perm.fn_type_exceeds_caller\n\nCalling a function value requires the caller to declare every permission in its function type. (Checked from Phase 2.)"
        }
        "E0305" => {
            "E0305 perm.literal_outside_grant\n\nA literal path, URL or environment variable name is not covered by the function's declared permissions. Paths match whole segments: ./data does not cover ./database. Hosts and ports match exactly. (Checked from Phase 2.)"
        }
        "E0306" => {
            "E0306 perm.path_escapes_root\n\nA path climbs above the project root. (Checked from Phase 2.)"
        }
        "E0307" => {
            "E0307 manifest.main_exceeds\n\n`main` needs permissions that kavach.toml does not grant. Only a human edits kavach.toml. (Checked from Phase 2.)"
        }
        "E0308" => {
            "E0308 manifest.function_exceeds\n\nA function, even one that is never called, needs permissions that kavach.toml does not grant. (Checked from Phase 2.)"
        }
        "E0309" => {
            "E0309 perm.non_canonical_literal\n\nA permission literal is malformed or not in canonical form. (Checked from Phase 2.)"
        }
        "E0310" => {
            "E0310 perm.unknown_kind\n\nThe permission kind does not exist. The kinds are fs.read, fs.write, net.connect, env.read, clock, random, stdout and stdin. (Checked from Phase 2.)"
        }
        "E0311" => {
            "E0311 perm.non_literal_argument\n\nPermission arguments must be string literals, for example fs.read(\"./data\"). Paths computed at run time are checked by the runtime against the literal prefixes."
        }
        "E0312" => {
            "E0312 perm.invalid_url\n\nA literal URL is malformed or uses a forbidden feature such as `user@` or a scheme other than http. (Checked from Phase 2.)"
        }
        "E0401" => {
            "E0401 manifest.invalid\n\nkavach.toml is missing, malformed or has unknown keys. (Checked from Phase 2.)"
        }
        _ => return None,
    })
}
