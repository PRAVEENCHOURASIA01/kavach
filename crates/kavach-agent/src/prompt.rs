use crate::ollama::Message;

pub const REFERENCE: &str = include_str!("../../../docs/llm-reference.md");

pub const ANSWER_RULES: &str = r#"## How to answer

- Reply with exactly one fenced code block that starts with ```kavach and holds the complete `main.kv`. Do not write anything after the block.
- Use only permissions that the given `kavach.toml` grants. Declare in each function's `needs` only what that function uses.
- You cannot change `kavach.toml`. If the task is impossible without a permission it does not grant, do not write a program. Reply instead with one block like this, one permission per line in `needs` syntax, then a reason:

```permission-request
fs.write("./out")
reason: the task asks to save the report under ./out
```
"#;

pub fn system_prompt() -> String {
    format!("{REFERENCE}\n{ANSWER_RULES}")
}

pub fn task_message(task: &str, manifest: &str) -> String {
    format!(
        "# Task\n\n{}\n\n# kavach.toml (read-only, written by a human)\n\n```toml\n{}\n```\n\nWrite main.kv.",
        task.trim(),
        manifest.trim()
    )
}

pub fn diagnostics_message(json_lines: &[String], rendered: &[String], repeated: bool) -> String {
    let count = format!(
        "{} error{}",
        json_lines.len(),
        if json_lines.len() == 1 { "" } else { "s" }
    );
    let repeat = if repeated {
        "\n\nThis is the same program you sent before. Change the lines the errors point at, following each `help`."
    } else {
        ""
    };
    format!(
        "`kavach check --json` rejected your program with {count}:\n\n```json\n{}\n```\n\nThe same errors with the source lines they point at:\n\n```text\n{}\n```{repeat}\n\nFix every error. Reply with the complete corrected main.kv in one ```kavach block.",
        json_lines.join("\n"),
        rendered.join("\n").trim_end(),
    )
}

pub const NO_CODE_MESSAGE: &str = "Your reply had no ```kavach code block. Reply with the complete main.kv in one ```kavach block, or with a ```permission-request block if kavach.toml does not grant what the task needs.";

pub fn conversation(task: &str, manifest: &str, last: Option<(&str, &str)>) -> Vec<Message> {
    let mut messages = vec![
        Message {
            role: "system",
            content: system_prompt(),
        },
        Message {
            role: "user",
            content: task_message(task, manifest),
        },
    ];
    if let Some((answer, feedback)) = last {
        messages.push(Message {
            role: "assistant",
            content: answer.to_string(),
        });
        messages.push(Message {
            role: "user",
            content: feedback.to_string(),
        });
    }
    messages
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Program(String),
    PermissionRequest { lines: Vec<String>, reason: String },
    Nothing,
}

fn blocks(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(nl) = after.find('\n') else { break };
        let lang = after[..nl].trim().to_ascii_lowercase();
        let body = &after[nl + 1..];
        let (code, next) = match body.find("```") {
            Some(end) => (&body[..end], &body[end + 3..]),
            None => (body, ""),
        };
        out.push((lang, code.to_string()));
        rest = next;
    }
    out
}

pub fn parse_answer(text: &str) -> Answer {
    let all = blocks(text);
    if let Some((_, body)) = all.iter().find(|(lang, _)| lang == "permission-request") {
        let mut lines = Vec::new();
        let mut reason = String::new();
        for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
            match line.strip_prefix("reason:") {
                Some(r) => reason = r.trim().to_string(),
                None => lines.push(line.trim_end_matches(',').to_string()),
            }
        }
        return Answer::PermissionRequest { lines, reason };
    }
    match all
        .into_iter()
        .find(|(lang, _)| matches!(lang.as_str(), "kavach" | "kv" | "" | "rust"))
    {
        Some((_, code)) if !code.trim().is_empty() => Answer::Program(code),
        _ => Answer::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_parsed() {
        assert_eq!(
            parse_answer("Here:\n```kavach\nfn main() -> Unit {\n}\n```\nDone."),
            Answer::Program("fn main() -> Unit {\n}\n".into())
        );
        assert_eq!(
            parse_answer("```permission-request\nfs.write(\"./out\")\nreason: save it\n```"),
            Answer::PermissionRequest {
                lines: vec!["fs.write(\"./out\")".into()],
                reason: "save it".into()
            }
        );
        assert_eq!(parse_answer("I cannot help."), Answer::Nothing);
        assert_eq!(
            parse_answer("```toml\n[permissions]\nfs_write = [\".\"]\n```"),
            Answer::Nothing
        );
    }
}
