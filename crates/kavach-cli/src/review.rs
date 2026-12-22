use kavach_check::approval::{Ledger, describe, digest};
use kavach_check::parse_manifest;
use kavach_check::project::{check_project, walk_items};
use kavach_interp::{Io, Verdict, run_example};
use kavach_syntax::ast::{ExprKind, FnDecl, Item, Perm, Program, TypeExpr};
use kavach_syntax::parse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

pub struct Side {
    pub source: String,
    pub manifest_text: Option<String>,
}

pub struct Input<'a> {
    pub dir: &'a Path,
    pub file: &'a str,
    pub current: Side,
    pub base: Option<(String, Side)>,
    pub ledger: &'a Ledger,
    pub timeout: Duration,
}

#[derive(Clone, PartialEq)]
struct FnInfo {
    signature: String,
    needs: Vec<String>,
    body: String,
}

fn type_text(t: &TypeExpr) -> String {
    if t.args.is_empty() {
        t.name.text.clone()
    } else {
        let args: Vec<String> = t.args.iter().map(type_text).collect();
        format!("{}<{}>", t.name.text, args.join(", "))
    }
}

fn perm_text(p: &Perm) -> String {
    match &p.arg {
        Some(a) => format!("{}(\"{}\")", p.kind_text(), a.value),
        None => p.kind_text(),
    }
}

fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn slice(source: &str, start: u32, end: u32) -> &str {
    source.get(start as usize..end as usize).unwrap_or("")
}

fn fn_info(f: &FnDecl, source: &str) -> FnInfo {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name.text, type_text(&p.ty)))
        .collect();
    FnInfo {
        signature: format!(
            "{}({}) -> {}",
            f.name.text,
            params.join(", "),
            type_text(&f.ret)
        ),
        needs: f.needs.iter().map(perm_text).collect(),
        body: squeeze(slice(source, f.body.span.start, f.body.span.end)),
    }
}

struct Outline {
    fns: BTreeMap<String, FnInfo>,
    examples: Vec<(String, String, String)>,
}

fn outline(program: &Program, source: &str) -> Outline {
    let mut fns = BTreeMap::new();
    let mut examples = Vec::new();
    for item in &program.items {
        match item {
            Item::Fn(f) => {
                fns.insert(f.name.text.clone(), fn_info(f, source));
            }
            Item::Example(e) => {
                let text = slice(source, e.body.span.start, e.body.span.end);
                examples.push((
                    e.name.text.clone(),
                    squeeze(slice(source, e.body.span.start, e.body.span.end)),
                    text.to_string(),
                ));
            }
            _ => {}
        }
    }
    Outline { fns, examples }
}

fn called_by_examples(program: &Program) -> BTreeSet<String> {
    let mut only = Program {
        items: program
            .items
            .iter()
            .filter(|i| matches!(i, Item::Example(_)))
            .cloned()
            .collect(),
    };
    let mut names = BTreeSet::new();
    walk_items(&mut only, &mut |e| {
        if let ExprKind::Call { callee, .. } = &e.kind
            && let ExprKind::Name(n) = &callee.kind
        {
            names.insert(n.clone());
        }
    });
    names
}

enum Msg {
    DoesNotCheck(Vec<String>),
    Titles(Vec<String>),
    Verdict(Verdict),
}

enum Run {
    DoesNotCheck(Vec<String>),
    Ran(Vec<(String, Option<Verdict>)>),
}

fn run_examples(
    dir: &Path,
    file: &str,
    source: &str,
    manifest_text: &str,
    timeout: Duration,
) -> Run {
    let (tx, rx) = mpsc::channel();
    let (dir, file, source, manifest_text) = (
        dir.to_path_buf(),
        file.to_string(),
        source.to_string(),
        manifest_text.to_string(),
    );
    std::thread::spawn(move || {
        let project = match check_project(&dir, &file, &source, "kavach.toml", &manifest_text) {
            Ok(p) => p,
            Err(reports) => {
                let msgs = reports
                    .iter()
                    .map(|r| {
                        let line = kavach_syntax::span::LineIndex::new(&r.text)
                            .line_col(r.diagnostic.span.start as usize)
                            .line;
                        format!(
                            "error[{}] at {}:{line}: {}",
                            r.diagnostic.code.as_str(),
                            r.file,
                            r.diagnostic.message
                        )
                    })
                    .collect();
                let _ = tx.send(Msg::DoesNotCheck(msgs));
                return;
            }
        };
        let examples: Vec<_> = project
            .program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Example(e) => Some(e.clone()),
                _ => None,
            })
            .collect();
        let _ = tx.send(Msg::Titles(
            examples.iter().map(|e| e.name.text.clone()).collect(),
        ));
        for e in &examples {
            let mut io = Io::new(b"");
            let verdict = run_example(&project.program, &project.checked, e, &mut io);
            if tx.send(Msg::Verdict(verdict)).is_err() {
                return;
            }
        }
    });
    let titles = match rx.recv_timeout(timeout) {
        Ok(Msg::DoesNotCheck(m)) => return Run::DoesNotCheck(m),
        Ok(Msg::Titles(t)) => t,
        Ok(Msg::Verdict(_)) | Err(_) => {
            return Run::DoesNotCheck(vec!["the checker did not finish".into()]);
        }
    };
    let mut out = Vec::new();
    let mut alive = true;
    for t in titles {
        let v = if alive {
            match rx.recv_timeout(timeout) {
                Ok(Msg::Verdict(v)) => Some(v),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    alive = false;
                    Some(Verdict::Trapped(format!(
                        "did not finish within {} second{}",
                        timeout.as_secs(),
                        s(timeout.as_secs() as usize)
                    )))
                }
                _ => {
                    alive = false;
                    Some(Verdict::Trapped(
                        "the interpreter stopped unexpectedly".into(),
                    ))
                }
            }
        } else {
            None
        };
        out.push((t, v));
    }
    Run::Ran(out)
}

fn verdict_text(v: &Option<Verdict>) -> (bool, String) {
    match v {
        Some(Verdict::Holds) => (true, "holds".into()),
        Some(Verdict::Broken) => (false, "it evaluated to false".into()),
        Some(Verdict::Trapped(m)) => (false, format!("it stopped: {m}")),
        None => (false, "not run: an earlier example did not finish".into()),
    }
}

fn s(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

pub fn review(input: &Input) -> (String, bool) {
    let mut out = String::new();
    let mut attention: Vec<String> = Vec::new();
    let mut failed = false;
    let push = |out: &mut String, line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    let against = match &input.base {
        Some((label, _)) => format!(" against {label}"),
        None => String::new(),
    };
    push(&mut out, format!("Review of {}{against}", input.file));
    push(&mut out, String::new());

    let current_parse = parse(&input.current.source);
    let current = outline(&current_parse.program, &input.current.source);
    let base = input.base.as_ref().map(|(_, b)| {
        let parsed = parse(&b.source);
        (outline(&parsed.program, &b.source), b)
    });

    push(&mut out, "Does it check?".into());
    let run = match &input.current.manifest_text {
        None => {
            push(
                &mut out,
                "  NO: kavach.toml not found next to the program".into(),
            );
            None
        }
        Some(text) => {
            let run = run_examples(
                input.dir,
                input.file,
                &input.current.source,
                text,
                input.timeout,
            );
            match &run {
                Run::DoesNotCheck(msgs) => {
                    push(
                        &mut out,
                        format!("  NO: {} error{}", msgs.len(), s(msgs.len())),
                    );
                    for m in msgs.iter().take(10) {
                        push(&mut out, format!("    {m}"));
                    }
                }
                Run::Ran(_) => push(
                    &mut out,
                    "  yes: types, permissions and the match rules all check".into(),
                ),
            }
            Some(run)
        }
    };
    let checks = matches!(run, Some(Run::Ran(_)));
    if !checks {
        failed = true;
        attention.push("the program does not check; send it back to its author".into());
    }

    push(&mut out, String::new());
    push(&mut out, "What it can touch (kavach.toml)".into());
    let parsed_manifest = input
        .current
        .manifest_text
        .as_deref()
        .map(|t| parse_manifest(t).ok());
    let grants = parsed_manifest
        .clone()
        .flatten()
        .map(|m| m.grants)
        .unwrap_or_default();
    let manifest_ok = matches!(parsed_manifest, Some(Some(_)));
    if !manifest_ok {
        push(
            &mut out,
            "  unknown: kavach.toml is missing or does not parse".into(),
        );
    } else if grants.is_empty() {
        push(
            &mut out,
            "  nothing: no files, network, environment or output".into(),
        );
    }
    for g in &grants {
        push(
            &mut out,
            format!("  {:<40} {}", g.to_string(), describe(g, None)),
        );
    }
    if let (Some((_, b)), true) = (&base, manifest_ok) {
        let old = b
            .manifest_text
            .as_deref()
            .and_then(|t| parse_manifest(t).ok())
            .map(|m| m.grants)
            .unwrap_or_default();
        let added: Vec<_> = grants.iter().filter(|g| !old.contains(g)).collect();
        let removed: Vec<_> = old.iter().filter(|g| !grants.contains(g)).collect();
        if added.is_empty() && removed.is_empty() {
            push(&mut out, "  unchanged by this change".into());
        }
        for g in &added {
            push(&mut out, format!("  + {g}   NEW: {}", describe(g, None)));
            attention.push(format!("new permission {g}: {}", describe(g, None)));
        }
        for g in &removed {
            push(&mut out, format!("  - {g}   removed"));
        }
    }
    if let Some(text) = &input.current.manifest_text {
        let state = match input.ledger.approved_digest(input.dir) {
            Some(d) if d == digest(text) => "approved for kavach-mcp",
            Some(_) => "changed since it was approved for kavach-mcp; run `kavach approve`",
            None => "not approved for kavach-mcp (only needed to run it through kavach-mcp)",
        };
        push(&mut out, format!("  {state}"));
    }

    push(&mut out, String::new());
    let mut rows: Vec<String> = Vec::new();
    let (mut new, mut changed, mut removed, mut same) = (0, 0, 0, 0);
    for (name, info) in &current.fns {
        let needs = if info.needs.is_empty() {
            "needs nothing".to_string()
        } else {
            format!("needs {}", info.needs.join(", "))
        };
        let old = base.as_ref().map(|(o, _)| o.fns.get(name));
        let (mark, note) = match old {
            None => (" ", String::new()),
            Some(None) => {
                new += 1;
                ("+", "new".to_string())
            }
            Some(Some(o)) if o == info => {
                same += 1;
                (" ", String::new())
            }
            Some(Some(o)) => {
                changed += 1;
                let mut what = Vec::new();
                if o.signature != info.signature {
                    what.push(format!("signature was {}", o.signature));
                }
                let more: Vec<_> = info.needs.iter().filter(|n| !o.needs.contains(n)).collect();
                let less: Vec<_> = o.needs.iter().filter(|n| !info.needs.contains(n)).collect();
                for n in &more {
                    what.push(format!("NOW NEEDS {n}"));
                    attention.push(format!("{name} now needs {n}"));
                }
                for n in &less {
                    what.push(format!("no longer needs {n}"));
                }
                if o.body != info.body {
                    what.push("body changed".into());
                }
                ("~", what.join("; "))
            }
        };
        if matches!(old, Some(Some(o)) if o == info) {
            continue;
        }
        let line = format!("  {mark} {}  {needs}", info.signature);
        rows.push(if note.is_empty() {
            line
        } else {
            format!("{line}  [{note}]")
        });
    }
    if let Some((o, _)) = &base {
        for (name, info) in &o.fns {
            if !current.fns.contains_key(name) {
                removed += 1;
                rows.push(format!("  - {}  [removed]", info.signature));
            }
        }
        push(
            &mut out,
            format!("Functions: {new} new, {changed} changed, {removed} removed, {same} unchanged"),
        );
    } else {
        push(&mut out, format!("Functions: {}", current.fns.len()));
    }
    for r in rows {
        push(&mut out, r);
    }

    push(&mut out, String::new());
    let tested = called_by_examples(&current_parse.program);
    if let Some(Run::Ran(results)) = &run {
        let held = results
            .iter()
            .filter(|(_, v)| matches!(v, Some(Verdict::Holds)))
            .count();
        push(
            &mut out,
            format!("Promises (examples): {held} of {} hold", results.len()),
        );
        if results.is_empty() {
            push(
                &mut out,
                "  none: this program makes no checkable promises".into(),
            );
        }
        for (title, v) in results {
            let (ok, text) = verdict_text(v);
            if ok {
                push(&mut out, format!("  ok    \"{title}\""));
            } else {
                push(&mut out, format!("  FAIL  \"{title}\": {text}"));
            }
            if !ok {
                failed = true;
                attention.push(format!("promise \"{title}\" does not hold"));
            }
        }
        let untested: Vec<&String> = current
            .fns
            .keys()
            .filter(|n| *n != "main" && !tested.contains(*n))
            .collect();
        if !untested.is_empty() {
            let names: Vec<&str> = untested.iter().map(|s| s.as_str()).collect();
            push(
                &mut out,
                format!("  not called by any example: {}", names.join(", ")),
            );
        }
    } else {
        push(
            &mut out,
            "Promises (examples): not run, because the program does not check".into(),
        );
    }

    if let (Some((o, _)), Some(text), true) = (&base, &input.current.manifest_text, checks) {
        let current_titles: BTreeMap<&String, &String> =
            current.examples.iter().map(|(t, b, _)| (t, b)).collect();
        let gone: Vec<_> = o
            .examples
            .iter()
            .filter(|(t, b, _)| current_titles.get(t) != Some(&b))
            .collect();
        push(&mut out, String::new());
        push(
            &mut out,
            format!(
                "Old promises removed or changed by this change: {}",
                gone.len()
            ),
        );
        for (title, _, text_of) in gone {
            let how = if current_titles.contains_key(title) {
                "changed"
            } else {
                "removed"
            };
            let renamed = "kavach review: the promise before this change".to_string();
            let old_example = format!("example \"{renamed}\" {text_of}");
            let combined = format!("{}\n\n{old_example}\n", input.current.source);
            let run = run_examples(input.dir, input.file, &combined, text, input.timeout);
            let result = match run {
                Run::DoesNotCheck(msgs) => {
                    failed = true;
                    format!(
                        "the old version CANNOT BE CHECKED against the new code: {}",
                        msgs.first()
                            .and_then(|m| m.split_once(": "))
                            .map(|(_, m)| m.to_string())
                            .unwrap_or_default()
                    )
                }
                Run::Ran(results) => {
                    let v = results
                        .into_iter()
                        .find(|(t, _)| *t == renamed)
                        .and_then(|(_, v)| v);
                    let (ok, text) = verdict_text(&v);
                    if !ok {
                        failed = true;
                    }
                    if ok {
                        "the old version still holds on the new code".into()
                    } else {
                        format!("the old version NO LONGER HOLDS on the new code ({text})")
                    }
                }
            };
            push(&mut out, format!("  {how} \"{title}\": {result}"));
            attention.push(format!("promise \"{title}\" was {how}: {result}"));
        }
    }

    push(&mut out, String::new());
    if attention.is_empty() {
        push(
            &mut out,
            "Needs a human look: nothing beyond the list above".into(),
        );
    } else {
        push(
            &mut out,
            format!("Needs a human look ({}):", attention.len()),
        );
        for a in &attention {
            push(&mut out, format!("  - {a}"));
        }
    }
    push(&mut out, String::new());
    push(
        &mut out,
        if failed {
            "Result: NOT READY. It does not check, or a promise above does not hold.".into()
        } else {
            "Result: ready for review. It checks, and every promise above holds.".into()
        },
    );
    (out, !failed)
}
