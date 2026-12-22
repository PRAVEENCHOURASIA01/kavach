use kavach_check::approval::{Ledger, describe, digest};
use kavach_check::parse_manifest;
use kavach_check::project::{check_project, walk_items};
use kavach_interp::{Verdict, verdict_text};
use kavach_syntax::ast::{ExprKind, FnDecl, Item, Perm, Program, TypeExpr};
use kavach_syntax::parse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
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
    match check_project(dir, file, source, "kavach.toml", manifest_text) {
        Err(reports) => Run::DoesNotCheck(
            reports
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
                .collect(),
        ),
        Ok(p) => Run::Ran(
            kavach_interp::run_examples(&p.program, &p.checked, timeout)
                .into_iter()
                .map(|(e, v)| (e.name.text, v))
                .collect(),
        ),
    }
}

fn s(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

pub enum Check {
    NoManifest,
    Errors(Vec<String>),
    Ok,
}

pub struct FnRow {
    pub mark: char,
    pub signature: String,
    pub needs: Option<String>,
    pub note: String,
}

pub struct OldPromise {
    pub how: &'static str,
    pub title: String,
    pub ok: bool,
    pub result: String,
}

pub struct Review {
    pub file: String,
    pub against: Option<String>,
    pub check: Check,
    pub manifest_ok: bool,
    pub grants: Vec<(String, String)>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub compared: bool,
    pub approval: Option<&'static str>,
    pub counts: Option<[usize; 4]>,
    pub fn_total: usize,
    pub fns: Vec<FnRow>,
    pub promises: Option<Vec<(String, bool, String)>>,
    pub untested: Vec<String>,
    pub old: Option<Vec<OldPromise>>,
    pub attention: Vec<String>,
    pub ok: bool,
}

pub fn review(input: &Input) -> Review {
    let mut attention: Vec<String> = Vec::new();
    let mut failed = false;
    let current_parse = parse(&input.current.source);
    let current = outline(&current_parse.program, &input.current.source);
    let base = input.base.as_ref().map(|(_, b)| {
        let parsed = parse(&b.source);
        (outline(&parsed.program, &b.source), b)
    });

    let run = input.current.manifest_text.as_ref().map(|text| {
        run_examples(
            input.dir,
            input.file,
            &input.current.source,
            text,
            input.timeout,
        )
    });
    let check = match &run {
        None => Check::NoManifest,
        Some(Run::DoesNotCheck(m)) => Check::Errors(m.clone()),
        Some(Run::Ran(_)) => Check::Ok,
    };
    let checks = matches!(check, Check::Ok);
    if !checks {
        failed = true;
        attention.push("the program does not check; send it back to its author".into());
    }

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
    let (mut added, mut removed_grants) = (Vec::new(), Vec::new());
    let compared = base.is_some() && manifest_ok;
    if let (Some((_, b)), true) = (&base, manifest_ok) {
        let old = b
            .manifest_text
            .as_deref()
            .and_then(|t| parse_manifest(t).ok())
            .map(|m| m.grants)
            .unwrap_or_default();
        for g in grants.iter().filter(|g| !old.contains(g)) {
            attention.push(format!("new permission {g}: {}", describe(g, None)));
            added.push(g.to_string());
        }
        for g in old.iter().filter(|g| !grants.contains(g)) {
            removed_grants.push(g.to_string());
        }
    }
    let approval = input.current.manifest_text.as_ref().map(|text| {
        match input.ledger.approved_digest(input.dir) {
            Some(d) if d == digest(text) => "approved for kavach-mcp",
            Some(_) => "changed since it was approved for kavach-mcp; run `kavach approve`",
            None => "not approved for kavach-mcp (only needed to run it through kavach-mcp)",
        }
    });

    let mut fns: Vec<FnRow> = Vec::new();
    let (mut new, mut changed, mut removed, mut same) = (0, 0, 0, 0);
    for (name, info) in &current.fns {
        let needs = if info.needs.is_empty() {
            "nothing".to_string()
        } else {
            info.needs.join(", ")
        };
        let old = base.as_ref().map(|(o, _)| o.fns.get(name));
        let (mark, note) = match old {
            None => (' ', String::new()),
            Some(None) => {
                new += 1;
                ('+', "new".to_string())
            }
            Some(Some(o)) if o == info => {
                same += 1;
                continue;
            }
            Some(Some(o)) => {
                changed += 1;
                let mut what = Vec::new();
                if o.signature != info.signature {
                    what.push(format!("signature was {}", o.signature));
                }
                for n in info.needs.iter().filter(|n| !o.needs.contains(n)) {
                    what.push(format!("NOW NEEDS {n}"));
                    attention.push(format!("{name} now needs {n}"));
                }
                for n in o.needs.iter().filter(|n| !info.needs.contains(n)) {
                    what.push(format!("no longer needs {n}"));
                }
                if o.body != info.body {
                    what.push("body changed".into());
                }
                ('~', what.join("; "))
            }
        };
        fns.push(FnRow {
            mark,
            signature: info.signature.clone(),
            needs: Some(needs),
            note,
        });
    }
    let counts = base.as_ref().map(|(o, _)| {
        for (name, info) in &o.fns {
            if !current.fns.contains_key(name) {
                removed += 1;
                fns.push(FnRow {
                    mark: '-',
                    signature: info.signature.clone(),
                    needs: None,
                    note: "removed".into(),
                });
            }
        }
        [new, changed, removed, same]
    });

    let tested = called_by_examples(&current_parse.program);
    let mut untested = Vec::new();
    let promises = match &run {
        Some(Run::Ran(results)) => {
            let mut list = Vec::new();
            for (title, v) in results {
                let (ok, text) = verdict_text(v);
                if !ok {
                    failed = true;
                    attention.push(format!("promise \"{title}\" does not hold"));
                }
                list.push((title.clone(), ok, text));
            }
            untested = current
                .fns
                .keys()
                .filter(|n| *n != "main" && !tested.contains(*n))
                .cloned()
                .collect();
            Some(list)
        }
        _ => None,
    };

    let mut old_promises = None;
    if let (Some((o, _)), Some(text), true) = (&base, &input.current.manifest_text, checks) {
        let current_titles: BTreeMap<&String, &String> =
            current.examples.iter().map(|(t, b, _)| (t, b)).collect();
        let mut list = Vec::new();
        for (title, _, text_of) in o
            .examples
            .iter()
            .filter(|(t, b, _)| current_titles.get(t) != Some(&b))
        {
            let how = if current_titles.contains_key(title) {
                "changed"
            } else {
                "removed"
            };
            let renamed = "kavach review: the promise before this change".to_string();
            let old_example = format!("example \"{renamed}\" {text_of}");
            let combined = format!("{}\n\n{old_example}\n", input.current.source);
            let (ok, result) =
                match run_examples(input.dir, input.file, &combined, text, input.timeout) {
                    Run::DoesNotCheck(msgs) => (
                        false,
                        format!(
                            "the old version CANNOT BE CHECKED against the new code: {}",
                            msgs.first()
                                .and_then(|m| m.split_once(": "))
                                .map(|(_, m)| m.to_string())
                                .unwrap_or_default()
                        ),
                    ),
                    Run::Ran(results) => {
                        let v = results
                            .into_iter()
                            .find(|(t, _)| *t == renamed)
                            .and_then(|(_, v)| v);
                        let (ok, text) = verdict_text(&v);
                        if ok {
                            (true, "the old version still holds on the new code".into())
                        } else {
                            (
                                false,
                                format!("the old version NO LONGER HOLDS on the new code: {text}"),
                            )
                        }
                    }
                };
            if !ok {
                failed = true;
            }
            attention.push(format!("promise \"{title}\" was {how}: {result}"));
            list.push(OldPromise {
                how,
                title: title.clone(),
                ok,
                result,
            });
        }
        old_promises = Some(list);
    }

    Review {
        file: input.file.to_string(),
        against: input.base.as_ref().map(|(l, _)| l.clone()),
        check,
        manifest_ok,
        grants: grants
            .iter()
            .map(|g| (g.to_string(), describe(g, None)))
            .collect(),
        added,
        removed: removed_grants,
        compared,
        approval,
        counts,
        fn_total: current.fns.len(),
        fns,
        promises,
        untested,
        old: old_promises,
        attention,
        ok: !failed,
    }
}

fn describe_text(p: &str, r: &Review) -> String {
    r.grants
        .iter()
        .find(|(g, _)| g == p)
        .map(|(_, d)| d.clone())
        .unwrap_or_default()
}

pub fn text(r: &Review) -> String {
    let mut out = Vec::new();
    let against = r
        .against
        .as_ref()
        .map(|a| format!(" against {a}"))
        .unwrap_or_default();
    out.push(format!("Review of {}{against}", r.file));
    out.push(String::new());
    out.push("Does it check?".into());
    match &r.check {
        Check::NoManifest => out.push("  NO: kavach.toml not found next to the program".into()),
        Check::Errors(msgs) => {
            out.push(format!("  NO: {} error{}", msgs.len(), s(msgs.len())));
            for m in msgs.iter().take(10) {
                out.push(format!("    {m}"));
            }
        }
        Check::Ok => out.push("  yes: types, permissions and the match rules all check".into()),
    }
    out.push(String::new());
    out.push("What it can touch (kavach.toml)".into());
    if !r.manifest_ok {
        out.push("  unknown: kavach.toml is missing or does not parse".into());
    } else if r.grants.is_empty() {
        out.push("  nothing: no files, network, environment or output".into());
    }
    for (g, d) in &r.grants {
        out.push(format!("  {g:<40} {d}"));
    }
    if r.compared && r.added.is_empty() && r.removed.is_empty() {
        out.push("  unchanged by this change".into());
    }
    for g in &r.added {
        out.push(format!("  + {g}   NEW: {}", describe_text(g, r)));
    }
    for g in &r.removed {
        out.push(format!("  - {g}   removed"));
    }
    if let Some(a) = r.approval {
        out.push(format!("  {a}"));
    }
    out.push(String::new());
    match r.counts {
        Some([n, c, d, u]) => out.push(format!(
            "Functions: {n} new, {c} changed, {d} removed, {u} unchanged"
        )),
        None => out.push(format!("Functions: {}", r.fn_total)),
    }
    for f in &r.fns {
        let mut line = format!("  {} {}", f.mark, f.signature);
        if let Some(n) = &f.needs {
            line.push_str(&format!("  needs {n}"));
        }
        if !f.note.is_empty() {
            line.push_str(&format!("  [{}]", f.note));
        }
        out.push(line);
    }
    out.push(String::new());
    match &r.promises {
        None => out.push("Promises (examples): not run, because the program does not check".into()),
        Some(list) => {
            let held = list.iter().filter(|(_, ok, _)| *ok).count();
            out.push(format!(
                "Promises (examples): {held} of {} hold",
                list.len()
            ));
            if list.is_empty() {
                out.push("  none: this program makes no checkable promises".into());
            }
            for (title, ok, text) in list {
                if *ok {
                    out.push(format!("  ok    \"{title}\""));
                } else {
                    out.push(format!("  FAIL  \"{title}\": {text}"));
                }
            }
            if !r.untested.is_empty() {
                out.push(format!(
                    "  not called by any example: {}",
                    r.untested.join(", ")
                ));
            }
        }
    }
    if let Some(old) = &r.old {
        out.push(String::new());
        out.push(format!(
            "Old promises removed or changed by this change: {}",
            old.len()
        ));
        for o in old {
            out.push(format!("  {} \"{}\": {}", o.how, o.title, o.result));
        }
    }
    out.push(String::new());
    if r.attention.is_empty() {
        out.push("Needs a human look: nothing beyond the list above".into());
    } else {
        out.push(format!("Needs a human look ({}):", r.attention.len()));
        for a in &r.attention {
            out.push(format!("  - {a}"));
        }
    }
    out.push(String::new());
    out.push(if r.ok {
        "Result: ready for review. It checks, and every promise above holds.".into()
    } else {
        "Result: NOT READY. It does not check, or a promise above does not hold.".into()
    });
    out.join("\n") + "\n"
}

fn esc(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '#' | '!' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            '@' => out.push_str("@&#8203;"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out.replace("://", ":&#8203;//")
        .replace("www.", "www&#8203;.")
        .replace("WWW.", "WWW&#8203;.")
}

fn code(s: &str) -> String {
    let flat: String = s
        .chars()
        .map(|c| match c {
            '\n' | '\r' => ' ',
            '`' => '\'',
            c => c,
        })
        .collect();
    format!("`{}`", flat.replace('|', "\\|"))
}

pub fn markdown(r: &Review) -> String {
    let mut out = Vec::new();
    let against = r
        .against
        .as_ref()
        .map(|a| format!(" against {}", code(a)))
        .unwrap_or_default();
    out.push(format!("## Kavach review of {}{against}", code(&r.file)));
    out.push(String::new());
    out.push(if r.ok {
        "**Ready for review.** It checks, and every promise below holds.".into()
    } else {
        "**Not ready.** It does not check, or a promise below does not hold.".into()
    });
    out.push(String::new());
    out.push("### Needs a human look".into());
    out.push(String::new());
    if r.attention.is_empty() {
        out.push("Nothing beyond the lists below.".into());
    }
    for a in &r.attention {
        out.push(format!("- {}", esc(a)));
    }
    out.push(String::new());
    out.push("### Does it check?".into());
    out.push(String::new());
    match &r.check {
        Check::NoManifest => {
            out.push("**No:** `kavach.toml` was not found next to the program.".into())
        }
        Check::Errors(msgs) => {
            out.push(format!("**No:** {} error{}.", msgs.len(), s(msgs.len())));
            out.push(String::new());
            for m in msgs.iter().take(10) {
                out.push(format!("- {}", code(m)));
            }
        }
        Check::Ok => out.push("Yes: types, permissions and the match rules all check.".into()),
    }
    out.push(String::new());
    out.push("### What it can touch".into());
    out.push(String::new());
    if !r.manifest_ok {
        out.push("Unknown: `kavach.toml` is missing or does not parse.".into());
    } else if r.grants.is_empty() && r.removed.is_empty() {
        out.push("Nothing: no files, network, environment or output.".into());
    } else {
        out.push("| Permission | Meaning | Change |".into());
        out.push("|---|---|---|".into());
        for (g, d) in &r.grants {
            let change = if r.added.contains(g) { "**new**" } else { "" };
            out.push(format!("| {} | {} | {change} |", code(g), esc(d)));
        }
        for g in &r.removed {
            out.push(format!("| {} | | removed |", code(g)));
        }
    }
    if let Some(a) = r.approval {
        out.push(String::new());
        out.push(format!(
            "The `kavach.toml` is {}.",
            esc(a).replace("\\`", "`")
        ));
    }
    out.push(String::new());
    match r.counts {
        Some([n, c, d, u]) => out.push(format!(
            "### Functions: {n} new, {c} changed, {d} removed, {u} unchanged"
        )),
        None => out.push(format!("### Functions: {}", r.fn_total)),
    }
    if !r.fns.is_empty() {
        out.push(String::new());
        out.push("| | Function | Needs | Change |".into());
        out.push("|---|---|---|---|".into());
        for f in &r.fns {
            let mark = match f.mark {
                '+' => "added",
                '~' => "changed",
                '-' => "removed",
                _ => "",
            };
            let needs = match f.needs.as_deref() {
                Some("nothing") => "nothing".to_string(),
                Some(n) => code(n),
                None => String::new(),
            };
            out.push(format!(
                "| {mark} | {} | {needs} | {} |",
                code(&f.signature),
                esc(&f.note)
            ));
        }
    }
    out.push(String::new());
    match &r.promises {
        None => out.push("### Promises: not run, because the program does not check".into()),
        Some(list) => {
            let held = list.iter().filter(|(_, ok, _)| *ok).count();
            out.push(format!("### Promises: {held} of {} hold", list.len()));
            out.push(String::new());
            if list.is_empty() {
                out.push("None: this program makes no checkable promises.".into());
            } else {
                out.push("| | Example | Result |".into());
                out.push("|---|---|---|".into());
                for (title, ok, text) in list {
                    let (mark, result) = if *ok {
                        ("✅", "holds".to_string())
                    } else {
                        ("❌", esc(text))
                    };
                    out.push(format!("| {mark} | {} | {result} |", code(title)));
                }
            }
            if !r.untested.is_empty() {
                out.push(String::new());
                let names: Vec<String> = r.untested.iter().map(|n| code(n)).collect();
                out.push(format!("Not called by any example: {}", names.join(", ")));
            }
        }
    }
    if let Some(old) = &r.old {
        out.push(String::new());
        out.push(format!(
            "### Old promises removed or changed by this change: {}",
            old.len()
        ));
        if !old.is_empty() {
            out.push(String::new());
            out.push("| | Example | Change | On the new code |".into());
            out.push("|---|---|---|---|".into());
            for o in old {
                let mark = if o.ok { "✅" } else { "❌" };
                out.push(format!(
                    "| {mark} | {} | {} | {} |",
                    code(&o.title),
                    o.how,
                    esc(&o.result)
                ));
            }
        }
    }
    out.push(String::new());
    out.push(format!(
        "<sub>Made by `kavach review` {}. The checks and examples were run by the machine, not judged by a model. Examples are spot checks, not proofs.</sub>",
        env!("CARGO_PKG_VERSION")
    ));
    out.join("\n") + "\n"
}
