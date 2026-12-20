mod common;

use common::{check, render};

macro_rules! accept {
    ($name:ident, $perms:expr, $src:expr) => {
        #[test]
        fn $name() {
            let src: &str = $src;
            let diags = check($perms, src);
            assert!(diags.is_empty(), "\n{src}\n{}", render(&diags, src));
        }
    };
}

fn with_main(items: &str) -> String {
    format!("{items}\n\nfn main() -> Unit {{}}\n")
}

accept!(
    exact_file,
    "fs_read = [\"./data/input.txt\"]",
    &with_main(
        r#"fn load() -> Result<Str, Error> needs fs.read("./data/input.txt") {
    fs.read_text("./data/input.txt")
}"#
    )
);

accept!(
    nested_file_under_directory,
    "fs_read = [\"./data\"]",
    &with_main(
        r#"fn load() -> Result<Str, Error> needs fs.read("./data") {
    fs.read_text("./data/2024/q1/report.csv")
}"#
    )
);

accept!(
    project_root_covers_all_relative_paths,
    "fs_read = [\".\"]",
    &with_main(
        r#"fn load() -> Result<Str, Error> needs fs.read(".") {
    fs.read_text("./anything/at/all.txt")
}"#
    )
);

accept!(
    absolute_grant,
    "fs_write = [\"/tmp/kavach\"]",
    &with_main(
        r#"fn save() -> Result<Unit, Error> needs fs.write("/tmp/kavach") {
    fs.write_text("/tmp/kavach/out.txt", "done")
}"#
    )
);

accept!(
    non_canonical_literal_inside_grant,
    "fs_read = [\"./data\"]",
    &with_main(
        r#"fn load() -> Result<Str, Error> needs fs.read("./data") {
    fs.read_text("./data/./a//b/../c.txt")
}"#
    )
);

accept!(
    dynamic_path_with_matching_kind,
    "fs_read = [\"./data\"]",
    &with_main(
        r#"fn load(name: Str) -> Result<Str, Error> needs fs.read("./data") {
    fs.read_text("./data/" ++ name)
}"#
    )
);

accept!(
    read_and_write_are_separate,
    "fs_read = [\"./in\"]\nfs_write = [\"./out\"]",
    &with_main(
        r#"fn copy() -> Result<Unit, Error> needs fs.read("./in"), fs.write("./out") {
    let text = fs.read_text("./in/a.txt")?;
    fs.write_text("./out/a.txt", text)
}"#
    )
);

accept!(
    every_fs_operation,
    "fs_read = [\"./data\"]\nfs_write = [\"./data\"]",
    &with_main(
        r#"fn tidy() -> Result<Unit, Error> needs fs.read("./data"), fs.write("./data") {
    let _ = fs.exists("./data/a")?;
    let _ = fs.is_dir("./data/a")?;
    let _ = fs.list_dir("./data")?;
    fs.create_dir("./data/new")?;
    fs.append_text("./data/new/log.txt", "x")?;
    fs.remove_file("./data/new/log.txt")
}"#
    )
);

accept!(
    exact_host_and_port_with_path_and_query,
    "net_connect = [\"localhost:8080\"]",
    &with_main(
        r#"fn fetch() -> Result<HttpResponse, Error> needs net.connect("localhost:8080") {
    net.http_get("http://localhost:8080/api/v1/items?limit=10&sort=asc")
}"#
    )
);

accept!(
    url_host_is_lowercased,
    "net_connect = [\"localhost:8080\"]",
    &with_main(
        r#"fn fetch() -> Result<HttpResponse, Error> needs net.connect("localhost:8080") {
    net.http_get("http://LocalHost:8080/")
}"#
    )
);

accept!(
    ipv4_host,
    "net_connect = [\"127.0.0.1:9000\"]",
    &with_main(
        r#"fn post(body: Str) -> Result<HttpResponse, Error> needs net.connect("127.0.0.1:9000") {
    net.http_post("http://127.0.0.1:9000/ingest", body)
}"#
    )
);

accept!(
    default_port_80,
    "net_connect = [\"example.com:80\"]",
    &with_main(
        r#"fn fetch() -> Result<HttpResponse, Error> needs net.connect("example.com:80") {
    net.http_get("http://example.com")
}"#
    )
);

accept!(
    dynamic_url_with_matching_kind,
    "net_connect = [\"localhost:8080\"]",
    &with_main(
        r#"fn fetch(path: Str) -> Result<HttpResponse, Error> needs net.connect("localhost:8080") {
    net.http_get("http://localhost:8080/" ++ path)
}"#
    )
);

accept!(
    exact_env_variable,
    "env_read = [\"APP_MODE\"]",
    &with_main(
        r#"fn mode() -> Str needs env.read("APP_MODE") {
    match env.get("APP_MODE") {
        Some(m) => m,
        None => "dev",
    }
}"#
    )
);

accept!(
    every_nullary_permission,
    "clock = true\nrandom = true\nstdout = true\nstdin = true",
    r#"fn main() -> Unit needs clock, random, stdout, stdin {
    let start = clock.monotonic_ms();
    let roll = random.int(1, 6);
    match stdin.read_line() {
        Some(line) => stdout.println(line),
        None => stdout.println(int.to_str(roll + (start - start))),
    }
}
"#
);

accept!(
    caller_has_more_than_callee,
    "fs_read = [\"./data\"]\nstdout = true",
    r#"fn load() -> Result<Str, Error> needs fs.read("./data/a.txt") {
    fs.read_text("./data/a.txt")
}

fn main() -> Result<Unit, Error> needs fs.read("./data"), stdout {
    stdout.println(load()?);
    Ok(())
}
"#
);

accept!(
    pure_helper_needs_nothing,
    "stdout = true",
    r#"fn shout(s: Str) -> Str {
    str.upper(s) ++ "!"
}

fn main() -> Unit needs stdout {
    stdout.println(shout("hi"));
}
"#
);

accept!(
    recursion_with_declared_needs,
    "stdout = true",
    r#"fn countdown(n: Int) -> Unit needs stdout {
    if n > 0 {
        stdout.println(int.to_str(n));
        countdown(n - 1);
    }
}

fn main() -> Unit needs stdout {
    countdown(3);
}
"#
);

accept!(
    mutual_recursion_with_declared_needs,
    "stdout = true",
    r#"fn ping(n: Int) -> Unit needs stdout {
    if n > 0 {
        stdout.println("ping");
        pong(n - 1);
    }
}

fn pong(n: Int) -> Unit needs stdout {
    if n > 0 {
        stdout.println("pong");
        ping(n - 1);
    }
}

fn main() -> Unit needs stdout {
    ping(4);
}
"#
);

const LOGGER: &str = r#"type Logger = fn(Str) -> Unit needs stdout;

fn plain(msg: Str) -> Unit needs stdout {
    stdout.println(msg);
}

fn silent(msg: Str) -> Unit {
    let _ = str.len(msg);
}
"#;

fn logger_program(body: &str) -> String {
    format!("{LOGGER}\n{body}\n")
}

accept!(
    pure_function_where_logger_expected,
    "stdout = true",
    &logger_program(
        "fn run(log: Logger) -> Unit needs stdout {\n    log(\"x\");\n}\n\nfn main() -> Unit needs stdout {\n    run(silent);\n    run(plain);\n}"
    )
);

accept!(
    let_bound_function_value,
    "stdout = true",
    &logger_program("fn main() -> Unit needs stdout {\n    let log = plain;\n    log(\"x\");\n}")
);

accept!(
    function_in_struct_field,
    "stdout = true",
    &logger_program(
        "struct Hooks {\n    on: Logger,\n}\n\nfn main() -> Unit needs stdout {\n    let h = Hooks(on: silent);\n    h.on(\"x\");\n}"
    )
);

accept!(
    function_in_option,
    "stdout = true",
    &logger_program(
        "fn main() -> Unit needs stdout {\n    let maybe: Option<Logger> = Some(plain);\n    match maybe {\n        Some(f) => f(\"x\"),\n        None => (),\n    }\n}"
    )
);

accept!(
    list_of_functions,
    "stdout = true",
    &logger_program(
        "fn main() -> Unit needs stdout {\n    let empty: List<Logger> = [];\n    let logs = list.push(list.push(empty, plain), silent);\n    for log in logs {\n        log(\"x\");\n    }\n}"
    )
);

accept!(
    return_function_value,
    "stdout = true",
    &logger_program(
        "fn pick(loud: Bool) -> Logger {\n    if loud {\n        plain\n    } else {\n        silent\n    }\n}\n\nfn main() -> Unit needs stdout {\n    let log = pick(true);\n    log(\"x\");\n}"
    )
);

accept!(
    manifest_broader_than_needs,
    "fs_read = [\".\"]\nfs_write = [\".\"]\nstdout = true\nclock = true",
    r#"fn main() -> Unit needs stdout {
    stdout.println("small");
}
"#
);

accept!(
    unused_function_within_manifest,
    "stdout = true\nenv_read = [\"HOME\"]",
    r#"fn home() -> Option<Str> needs env.read("HOME") {
    env.get("HOME")
}

fn main() -> Unit needs stdout {
    stdout.println("ok");
}
"#
);

accept!(
    alias_within_manifest,
    "net_connect = [\"localhost:8080\"]",
    "type Sender = fn(Str) -> Unit needs net.connect(\"localhost:8080\");\n\nfn main() -> Unit {}\n"
);

accept!(
    redundant_needs_entries,
    "fs_read = [\"./data\"]",
    &with_main(
        r#"fn load() -> Result<Str, Error> needs fs.read("./data"), fs.read("./data/a.txt") {
    fs.read_text("./data/a.txt")
}"#
    )
);

accept!(
    pure_program_with_empty_manifest,
    "",
    "fn add(a: Int, b: Int) -> Int {\n    a + b\n}\n\nfn main() -> Unit {\n    let _ = add(1, 2);\n}\n"
);

accept!(
    shadowing_a_module_name_is_rejected_not_bypassed,
    "stdout = true",
    "fn main() -> Unit needs stdout {\n    let text = \"fs\";\n    stdout.println(text);\n}\n"
);
