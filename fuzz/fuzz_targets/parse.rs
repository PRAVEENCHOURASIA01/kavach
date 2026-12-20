#![no_main]

use kavach_check::{check_program, check_program_with, parse_manifest};
use kavach_syntax::format::format_source;
use kavach_syntax::parse;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let parsed = parse(source);
    for d in &parsed.diagnostics {
        let _ = d.render("fuzz.kv", source);
        let _ = d.to_json("fuzz.kv", source);
    }
    let checked = check_program(&parsed.program);
    for d in &checked.diagnostics {
        let _ = d.render("fuzz.kv", source);
    }
    let manifest = parse_manifest(
        "[package]\nname = \"fuzz\"\n[permissions]\nfs_read = [\"./data\"]\nfs_write = [\"./out\"]\nnet_connect = [\"localhost:8080\"]\nenv_read = [\"HOME\"]\nstdout = true\n",
    )
    .unwrap();
    for d in &check_program_with(&parsed.program, Some(&manifest)).diagnostics {
        let _ = d.to_json("fuzz.kv", source);
    }
    if !parsed.diagnostics.is_empty() {
        return;
    }
    let formatted = match format_source(source) {
        Ok(f) => f,
        Err(_) => panic!("clean parse but format failed"),
    };
    let reparsed = parse(&formatted);
    assert!(
        reparsed.diagnostics.is_empty(),
        "formatted output does not parse: {:?}\n{}",
        reparsed.diagnostics,
        formatted
    );
    let again = match format_source(&formatted) {
        Ok(f) => f,
        Err(_) => panic!("formatted output failed to format"),
    };
    assert_eq!(again, formatted, "formatter is not idempotent");
});
