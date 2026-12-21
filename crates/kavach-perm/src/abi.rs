use crate::Kind;

pub const HOST_MODULE: &str = "kavach";
pub const RT_MODULE: &str = "rt";

pub const TAG_OK: i64 = 0;
pub const TAG_ERR: i64 = 1;
pub const TAG_SOME: i64 = 0;
pub const TAG_NONE: i64 = 1;

pub const ERROR_VARIANTS: [&str; 5] = ["NotFound", "Denied", "IoError", "NetError", "BadInput"];
pub const ERR_NOT_FOUND: i64 = 0;
pub const ERR_DENIED: i64 = 1;
pub const ERR_IO: i64 = 2;
pub const ERR_NET: i64 = 3;
pub const ERR_BAD_INPUT: i64 = 4;

pub const TRAP_OVERFLOW: i64 = 1;
pub const TRAP_DIVIDE_BY_ZERO: i64 = 2;
pub const TRAP_RANDOM_RANGE: i64 = 3;
pub const TRAP_OUT_OF_MEMORY: i64 = 4;
pub const TRAP_BAD_VALUE: i64 = 5;
pub const TRAP_OUTPUT_LIMIT: i64 = 6;
pub const TRAP_DECIMAL_OVERFLOW: i64 = 7;
pub const TRAP_DECIMAL_PLACES: i64 = 8;
pub const TRAP_JSON_DEPTH: i64 = 9;
pub const TRAP_DATE_RANGE: i64 = 10;

pub struct HostFn {
    pub name: &'static str,
    pub module: &'static str,
    pub function: &'static str,
    pub kind: Option<Kind>,
    pub params: usize,
    pub candidates: bool,
}

const fn op(
    name: &'static str,
    module: &'static str,
    function: &'static str,
    kind: Kind,
    params: usize,
    candidates: bool,
) -> HostFn {
    HostFn {
        name,
        module,
        function,
        kind: Some(kind),
        params,
        candidates,
    }
}

pub const HOST_FNS: &[HostFn] = &[
    op("fs_read_text", "fs", "read_text", Kind::FsRead, 2, true),
    op("fs_exists", "fs", "exists", Kind::FsRead, 2, true),
    op("fs_is_dir", "fs", "is_dir", Kind::FsRead, 2, true),
    op("fs_list_dir", "fs", "list_dir", Kind::FsRead, 2, true),
    op("fs_write_text", "fs", "write_text", Kind::FsWrite, 3, true),
    op(
        "fs_append_text",
        "fs",
        "append_text",
        Kind::FsWrite,
        3,
        true,
    ),
    op("fs_create_dir", "fs", "create_dir", Kind::FsWrite, 2, true),
    op(
        "fs_remove_file",
        "fs",
        "remove_file",
        Kind::FsWrite,
        2,
        true,
    ),
    op("net_http_get", "net", "http_get", Kind::NetConnect, 2, true),
    op("net_request", "net", "request", Kind::NetConnect, 5, true),
    op(
        "net_http_post",
        "net",
        "http_post",
        Kind::NetConnect,
        3,
        true,
    ),
    op("env_get", "env", "get", Kind::EnvRead, 2, true),
    op("clock_now_ms", "clock", "now_ms", Kind::Clock, 0, false),
    op(
        "clock_monotonic_ms",
        "clock",
        "monotonic_ms",
        Kind::Clock,
        0,
        false,
    ),
    op("random_int", "random", "int", Kind::Random, 2, false),
    op("stdout_print", "stdout", "print", Kind::Stdout, 1, false),
    op(
        "stdout_println",
        "stdout",
        "println",
        Kind::Stdout,
        1,
        false,
    ),
    op(
        "stdin_read_line",
        "stdin",
        "read_line",
        Kind::Stdin,
        0,
        false,
    ),
    op("stdin_read_all", "stdin", "read_all", Kind::Stdin, 0, false),
];

pub const TRAP_FN: &str = "trap";

pub fn host_fn(module: &str, function: &str) -> Option<&'static HostFn> {
    HOST_FNS
        .iter()
        .find(|h| h.module == module && h.function == function)
}

pub fn host_fn_named(name: &str) -> Option<&'static HostFn> {
    HOST_FNS.iter().find(|h| h.name == name)
}

pub const RT_FNS: &[(&str, usize)] = &[
    ("alloc", 1),
    ("str_alloc", 1),
    ("str_eq", 2),
    ("str_concat", 2),
    ("str_len", 1),
    ("str_contains", 2),
    ("str_starts_with", 2),
    ("str_ends_with", 2),
    ("str_split", 2),
    ("str_lines", 1),
    ("str_words", 1),
    ("str_trim", 1),
    ("str_upper", 1),
    ("str_lower", 1),
    ("str_join", 2),
    ("str_slice", 3),
    ("int_to_str", 1),
    ("int_parse", 1),
    ("mul", 2),
    ("list_new", 1),
    ("list_set_init", 3),
    ("list_len", 1),
    ("list_at", 2),
    ("list_get", 2),
    ("list_push", 2),
    ("list_concat", 2),
    ("list_range", 2),
    ("list_sort", 2),
    ("list_reverse", 1),
    ("map_get", 3),
    ("map_has", 3),
    ("map_set", 4),
    ("map_remove", 3),
    ("map_keys", 1),
    ("dec_new", 3),
    ("dec_add", 2),
    ("dec_sub", 2),
    ("dec_mul", 2),
    ("dec_neg", 1),
    ("dec_cmp", 2),
    ("dec_parse", 1),
    ("dec_to_str", 1),
    ("dec_from_int", 1),
    ("dec_to_int", 1),
    ("dec_round", 2),
    ("dec_div", 3),
    ("dec_abs", 1),
    ("csv_parse", 1),
    ("csv_parse_sep", 2),
    ("csv_records", 1),
    ("csv_records_sep", 2),
    ("csv_to_str", 1),
    ("json_parse", 1),
    ("json_to_str", 1),
    ("json_pretty", 1),
    ("json_get", 2),
    ("json_at", 2),
    ("json_has", 2),
    ("json_kind", 1),
    ("json_as_str", 1),
    ("json_as_int", 1),
    ("json_as_dec", 1),
    ("json_as_bool", 1),
    ("json_as_list", 1),
    ("json_as_map", 1),
    ("json_null", 0),
    ("json_bool", 1),
    ("json_int", 1),
    ("json_dec", 1),
    ("json_string", 1),
    ("json_array", 1),
    ("json_object", 1),
    ("date_parse", 1),
    ("date_to_str", 1),
    ("date_new", 3),
    ("date_year", 1),
    ("date_month", 1),
    ("date_day", 1),
    ("date_weekday", 1),
    ("date_add_days", 2),
    ("date_add_months", 2),
    ("date_days_between", 2),
    ("date_from_ms", 1),
    ("date_to_ms", 1),
    ("date_parse_datetime", 1),
    ("date_format_datetime", 1),
];

pub fn candidate_text(entries: &[String]) -> String {
    entries.join("\n")
}
