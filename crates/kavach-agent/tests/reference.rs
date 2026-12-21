use kavach_agent::prompt::{REFERENCE, system_prompt};
use kavach_check::builtins::{MODULES, module_functions};

const MANIFEST: &str = "[package]\nname = \"reference\"\n\n[permissions]\nfs_read = [\"./data\"]\nfs_write = [\"./out\"]\nnet_connect = [\"api.example.com:443\"]\nstdout = true\nstdin = true\n";

fn code_blocks(text: &str) -> Vec<String> {
    text.split("```kavach\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap().to_string())
        .collect()
}

#[test]
fn every_example_in_the_reference_checks() {
    let blocks = code_blocks(REFERENCE);
    assert!(blocks.len() >= 4, "found {} blocks", blocks.len());
    for (i, block) in blocks.iter().enumerate() {
        let reports = kavach_check::check_file("main.kv", block, "kavach.toml", Some(MANIFEST));
        let rendered: Vec<String> = reports.iter().map(|r| r.render()).collect();
        assert!(
            reports.is_empty(),
            "block {i}:\n{block}\n{}",
            rendered.join("\n")
        );
    }
}

#[test]
fn the_reference_names_every_library_function() {
    for module in MODULES {
        for function in module_functions(module) {
            let call = format!("{module}.{function}(");
            assert!(
                REFERENCE.contains(&call),
                "the reference does not mention {call}"
            );
        }
    }
}

#[test]
fn the_reference_stays_small() {
    assert!(
        REFERENCE.len() <= 12_000,
        "reference is {} bytes",
        REFERENCE.len()
    );
    assert!(
        system_prompt().len() <= 13_000,
        "system prompt is {} bytes",
        system_prompt().len()
    );
}

#[test]
fn the_readme_tour_checks_under_its_stated_grant() {
    let readme = include_str!("../../../README.md");
    let blocks = code_blocks(readme);
    assert_eq!(blocks.len(), 1);
    let manifest =
        "[package]\nname = \"tour\"\n\n[permissions]\nfs_read = [\"./data\"]\nstdout = true\n";
    let reports = kavach_check::check_file("main.kv", &blocks[0], "kavach.toml", Some(manifest));
    let rendered: Vec<String> = reports.iter().map(|r| r.render()).collect();
    assert!(reports.is_empty(), "{}", rendered.join("\n"));
}
