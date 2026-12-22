use crate::span::{LineIndex, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Code {
    E0101,
    E0102,
    E0103,
    E0104,
    E0201,
    E0202,
    E0203,
    E0204,
    E0205,
    E0206,
    E0207,
    E0208,
    E0301,
    E0302,
    E0303,
    E0304,
    E0305,
    E0306,
    E0307,
    E0308,
    E0309,
    E0310,
    E0311,
    E0312,
    E0401,
    E0501,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Code::E0101 => "E0101",
            Code::E0102 => "E0102",
            Code::E0103 => "E0103",
            Code::E0104 => "E0104",
            Code::E0201 => "E0201",
            Code::E0202 => "E0202",
            Code::E0203 => "E0203",
            Code::E0204 => "E0204",
            Code::E0205 => "E0205",
            Code::E0206 => "E0206",
            Code::E0207 => "E0207",
            Code::E0208 => "E0208",
            Code::E0301 => "E0301",
            Code::E0302 => "E0302",
            Code::E0303 => "E0303",
            Code::E0304 => "E0304",
            Code::E0305 => "E0305",
            Code::E0306 => "E0306",
            Code::E0307 => "E0307",
            Code::E0308 => "E0308",
            Code::E0309 => "E0309",
            Code::E0310 => "E0310",
            Code::E0311 => "E0311",
            Code::E0312 => "E0312",
            Code::E0401 => "E0401",
            Code::E0501 => "E0501",
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Code::E0101 => "syntax.unexpected_token",
            Code::E0102 => "syntax.mixed_operators",
            Code::E0103 => "syntax.identifier_case",
            Code::E0104 => "syntax.bad_literal",
            Code::E0201 => "type.unknown_name",
            Code::E0202 => "type.mismatch",
            Code::E0203 => "type.non_exhaustive_match",
            Code::E0204 => "type.unused_result",
            Code::E0205 => "type.assign_immutable",
            Code::E0206 => "type.missing_return",
            Code::E0207 => "type.duplicate_name",
            Code::E0208 => "type.annotation_needed",
            Code::E0301 => "perm.undeclared_operation",
            Code::E0302 => "perm.call_exceeds_caller",
            Code::E0303 => "perm.fn_value_exceeds_type",
            Code::E0304 => "perm.fn_type_exceeds_caller",
            Code::E0305 => "perm.literal_outside_grant",
            Code::E0306 => "perm.path_escapes_root",
            Code::E0307 => "manifest.main_exceeds",
            Code::E0308 => "manifest.function_exceeds",
            Code::E0309 => "perm.non_canonical_literal",
            Code::E0310 => "perm.unknown_kind",
            Code::E0311 => "perm.non_literal_argument",
            Code::E0312 => "perm.invalid_url",
            Code::E0401 => "manifest.invalid",
            Code::E0501 => "promise.does_not_hold",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: Code,
    pub span: Span,
    pub message: String,
    pub missing_permissions: Vec<String>,
    pub call_chain: Vec<String>,
    pub notes: Vec<String>,
    pub suggestion: Option<String>,
}

impl Diagnostic {
    pub fn new(code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            code,
            span,
            message: message.into(),
            missing_permissions: Vec::new(),
            call_chain: Vec::new(),
            notes: Vec::new(),
            suggestion: None,
        }
    }

    pub fn with_missing(mut self, missing: Vec<String>) -> Diagnostic {
        self.missing_permissions = missing;
        self
    }

    pub fn with_chain(mut self, chain: Vec<String>) -> Diagnostic {
        self.call_chain = chain;
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Diagnostic {
        self.notes.push(note.into());
        self
    }

    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Diagnostic {
        self.suggestion = Some(suggestion.into());
        self
    }

    pub fn render(&self, file: &str, source: &str) -> String {
        let index = LineIndex::new(source);
        let start = index.line_col(self.span.start as usize);
        let end = index.line_col(self.span.end as usize);
        let text = index.line_text(start.line);
        let gutter = start.line.to_string().len();
        let pad = " ".repeat(gutter);
        let mut out = format!(
            "error[{}]: {}\n{pad}--> {}:{}:{}\n",
            self.code.as_str(),
            self.message,
            file,
            start.line,
            start.column
        );
        let width = if end.line == start.line {
            end.column.saturating_sub(start.column).max(1)
        } else {
            text.chars().count().saturating_sub(start.column - 1).max(1)
        };
        out.push_str(&format!("{pad} |\n"));
        out.push_str(&format!("{} | {}\n", start.line, text));
        out.push_str(&format!(
            "{pad} | {}{}\n",
            " ".repeat(start.column - 1),
            "^".repeat(width)
        ));
        if !self.call_chain.is_empty() {
            out.push_str(&format!(
                "{pad} = call chain: {}\n",
                self.call_chain.join(" -> ")
            ));
        }
        if !self.missing_permissions.is_empty() {
            out.push_str(&format!(
                "{pad} = missing: {}\n",
                self.missing_permissions.join(", ")
            ));
        }
        for n in &self.notes {
            out.push_str(&format!("{pad} = {n}\n"));
        }
        if let Some(s) = &self.suggestion {
            out.push_str(&format!("{pad} = help: {s}\n"));
        }
        out
    }

    pub fn to_json(&self, file: &str, source: &str) -> String {
        let index = LineIndex::new(source);
        let start = index.line_col(self.span.start as usize);
        let end = index.line_col(self.span.end as usize);
        let list = |items: &[String]| {
            let parts: Vec<String> = items.iter().map(|s| json_string(s)).collect();
            format!("[{}]", parts.join(","))
        };
        format!(
            "{{\"code\":{},\"kind\":{},\"severity\":\"error\",\"span\":{{\"file\":{},\"line\":{},\"column\":{},\"end_line\":{},\"end_column\":{}}},\"message\":{},\"missing_permissions\":{},\"call_chain\":{},\"notes\":{},\"suggestion\":{}}}",
            json_string(self.code.as_str()),
            json_string(self.code.kind()),
            json_string(file),
            start.line,
            start.column,
            end.line,
            end.column,
            json_string(&self.message),
            list(&self.missing_permissions),
            list(&self.call_chain),
            list(&self.notes),
            match &self.suggestion {
                Some(s) => json_string(s),
                None => "null".to_string(),
            }
        )
    }
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
