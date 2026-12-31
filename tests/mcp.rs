use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn mcp_only_exposes_the_guide_and_check() {
    let root = std::env::temp_dir().join(format!("kavach-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("f.kav"), "fn f(n: Int) -> Int\n  ensures result == n\n{ return 0 }\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_kavach")).arg("mcp").arg(&root)
        .env("HOME", &root).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"kavach_guide"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"kavach_check","arguments":{"fresh":true}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"approve"}}),
        ] { writeln!(stdin, "{request}").unwrap(); }
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let replies: Vec<Value> = std::str::from_utf8(&out.stdout).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    let tools: Vec<_> = replies[1]["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(tools, ["kavach_guide", "kavach_check"]);
    assert!(replies[2]["result"]["content"][0]["text"].as_str().unwrap().contains("Kavach language guide"));
    let rules = &replies[3]["result"]["structuredContent"]["functions"][0]["rules"];
    assert_eq!(rules[1]["result"], "failed");
    assert_eq!(rules[1]["input"]["n"], "1");
    assert_eq!(replies[4]["error"]["code"], -32602);
    assert!(!root.join("kavach.lock").exists());
    std::fs::remove_dir_all(root).unwrap();
}
