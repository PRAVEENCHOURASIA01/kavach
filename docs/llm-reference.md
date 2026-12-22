# Kavach in brief

Kavach is a small, strict language. One file, `main.kv`, with `fn main`. Every function declares the permissions it uses with `needs`, and the program is rejected if it uses anything undeclared or anything `kavach.toml` does not grant. Only a human edits `kavach.toml`.

## Shape of a program

```kavach
// Comments start with //.
const limit: Int = 3;

struct Point {
    x: Int,
    y: Int,
}

enum Shape {
    Circle(Int),
    Rect(Int, Int),
    Dot,
}

fn area(s: Shape) -> Int {
    match s {
        Circle(r) => 3 * r * r,
        Rect(w, h) => w * h,
        Dot => 0,
    }
}

fn main() -> Unit needs stdout {
    let p = Point(x: 1, y: 2);
    var total = p.x + p.y;
    for n in list.range(0, limit) {
        total = total + n;
    }
    stdout.println("total " ++ int.to_str(total));
    stdout.println(int.to_str(area(Rect(2, 5))));
}
```

`main` is `fn main() -> Unit` or `fn main() -> Result<Unit, Error>`.

## Syntax rules that differ from Rust

- Names: `lower_snake` for functions, variables, constants, fields; `UpperCamel` for types and variants.
- **No operator precedence.** One expression may repeat only `+`, `*`, `++`, `and` or `or`. Mixing operators needs parentheses: `(a * b) + c`, `(x > 0) and (x < 10)`, `(a - b) - c`.
- `and`, `or`, `not` (never `&&`, `||`, `!`). `++` joins strings. `+ - *` need two `Int` or two `Dec` values.
- `let` is immutable; `var` can be reassigned with `x = e;`. No `+=`, no `mut`.
- Every statement ends with `;`. The last expression of a block without `;` is its value.
- `if` and `match` are expressions. `if` without `else` must be `Unit`.
- Struct values: `Point(x: 1, y: 2)` (all fields, in order). Read with `p.x`. No methods, no `impl`.
- Variants are written bare: `Circle(2)`, never `Shape::Circle(2)`. Variant names are global.
- Not in Kavach: `let mut`, `while let`, `if let`, `+=`, macros (`println!`, `format!`, `vec!`), `::` paths, `..` ranges, indexing `xs[i]`, `.method()` calls on values, closures, generics, traits, references, `&`. Call library functions as `module.function(args)`.
- A non-`Unit` result must be used or discarded: `let _ = f();`.
- `match` must cover every case; use `_` as a catch-all. Patterns: `_`, a name, a literal, `Variant(p, ...)`.
- Assignment is a statement, not an expression: in a match arm write `Some(x) => { total = total + x; }`.
- Empty collections need a type: `let xs: List<Int> = [];`, `var m: Map<Str, Int> = map.empty();`.
- `while cond { }`, `for x in list { }`, `break;`, `continue;`, `return e;`.

## Types

`Int` (64-bit, overflow traps), `Dec` (exact decimal such as `12.50`; use it for money and anything with a decimal point), `Json` (any JSON value, used only through the `json` functions), `Date` (a calendar date such as 2024-03-15), `Bool`, `Str`, `Unit` (value `()`), `List<T>`, `Map<K, V>` (K is `Int`, `Str` or `Date`, keys sorted), `Option<T>` (`Some(x)`, `None`), `Result<T, E>` (`Ok(x)`, `Err(e)`), `HttpResponse` (fields `status: Int`, `body: Str`, `headers: Map<Str, Str>` with lowercase names).

The built-in `Error` is `NotFound(Str) | Denied(Str) | IoError(Str) | NetError(Str) | BadInput(Str)`.

`==` and `!=` work on `Int`, `Bool`, `Str`, `Dec`, `Date`. `<`, `<=`, `>`, `>=` only on `Int`, `Dec` and `Date`. No implicit conversions: use `int.to_str(n)`, `int.parse(s)`, `dec.from_int(n)`, `dec.parse(s)` and `dec.to_str(d)`. A `Dec` keeps its places: `dec.to_str(1.50)` is `"1.50"`. There is no `/` on `Dec`: write `dec.div(a, b, places)`.

## Errors and `?`

`e?` unwraps `Ok`/`Some` or returns the `Err`/`None` from the current function. It needs the function to return `Result<_, Error>` (or `Option<_>`).

```kavach
fn parse_pair(a: Str, b: Str) -> Result<Int, Error> {
    let x = int.parse(str.trim(a))?;
    let y = int.parse(str.trim(b))?;
    Ok(x + y)
}

fn main() -> Result<Unit, Error> needs stdout {
    match parse_pair("4", "x") {
        Ok(n) => stdout.println(int.to_str(n)),
        Err(BadInput(msg)) => stdout.println("bad: " ++ msg),
        Err(_) => stdout.println("other error"),
    }
    let sum = parse_pair("1", "2")?;
    if sum > 100 {
        return Err(BadInput("too big"));
    }
    Ok(())
}
```

## Permissions

| Permission | Allows |
|---|---|
| `fs.read("./dir")` | read files, list, check existence under `./dir` |
| `fs.write("./dir")` | write, append, delete files, create dirs under `./dir` (not read) |
| `net.connect("host:port")` | HTTP to exactly that host and port |
| `env.read("NAME")` | read that one environment variable |
| `clock`, `random`, `stdout`, `stdin` | the obvious thing |

Paths are written `./a/b` (relative to the project root) or `/abs`, with no trailing `/`. A function needs every permission used by its body and by the functions it calls. Declare only what is needed, and only what `kavach.toml` grants.

```kavach
fn count_lines(path: Str) -> Result<Int, Error> needs fs.read("./data") {
    let text = fs.read_text(path)?;
    Ok(list.len(str.lines(text)))
}

fn main() -> Result<Unit, Error> needs fs.read("./data"), fs.write("./out"), stdout {
    let n = count_lines("./data/input.txt")?;
    fs.write_text("./out/count.txt", int.to_str(n) ++ "\n")?;
    stdout.println("lines: " ++ int.to_str(n));
    Ok(())
}
```

Function values use a named type: `type Op = fn(Int) -> Int;` then `fn apply(f: Op, x: Int) -> Int { f(x) }`, called as `apply(double, 3)` where `double` is a top-level function.

## Standard library

Pure (no permission):

- `str.len(s) -> Int`, `str.concat(a, b)`, `str.contains(s, sub) -> Bool`, `str.starts_with(s, p)`, `str.ends_with(s, p)`
- `str.split(s, sep) -> List<Str>`, `str.lines(s) -> List<Str>`, `str.words(s) -> List<Str>`, `str.join(xs, sep) -> Str`
- `str.trim(s)`, `str.upper(s)`, `str.lower(s)`, `str.slice(s, from, to) -> Option<Str>`
- `int.to_str(n) -> Str`, `int.parse(s) -> Result<Int, Error>`
- `csv.parse(text) -> Result<List<List<Str>>, Error>`, `csv.records(text) -> Result<List<Map<Str, Str>>, Error>` (the header row gives the keys), `csv.parse_sep(text, ";")`, `csv.records_sep(text, "\t")`, `csv.to_str(rows) -> Str` (quotes fields as needed)
- `date.parse("2024-03-15") -> Result<Date, Error>`, `date.to_str(d)`, `date.new(y, m, d) -> Result<Date, Error>`, `date.year(d)`, `date.month(d)`, `date.day(d)`, `date.weekday(d)` (1 = Monday), `date.add_days(d, n)`, `date.add_months(d, n)`, `date.days_between(a, b) -> Int`. No `+` or `-` on dates.
- Timestamps are `Int` Unix milliseconds (UTC): `date.parse_datetime("2024-03-15T10:30:00Z") -> Result<Int, Error>` (needs `Z` or an offset like `+05:30`), `date.format_datetime(ms) -> Str`, `date.from_ms(ms) -> Date`, `date.to_ms(d) -> Int`
- `json.parse(text) -> Result<Json, Error>`, `json.to_str(j) -> Str`, `json.pretty(j) -> Str`
- Read JSON: `json.get(j, "key") -> Result<Json, Error>`, `json.at(j, i) -> Result<Json, Error>`, `json.has(j, "key") -> Bool`, `json.kind(j) -> Str` (`"null"`, `"boolean"`, `"number"`, `"string"`, `"array"`, `"object"`), `json.as_str(j) -> Result<Str, Error>`, `json.as_int(j)`, `json.as_dec(j)`, `json.as_bool(j)`, `json.as_list(j) -> Result<List<Json>, Error>`, `json.as_map(j) -> Result<Map<Str, Json>, Error>`
- Build JSON: `json.null()`, `json.bool(b)`, `json.int(n)`, `json.dec(d)`, `json.string(s)`, `json.array(xs)` (`xs: List<Json>`), `json.object(m)` (`m: Map<Str, Json>`)
- `dec.parse(s) -> Result<Dec, Error>` (accepts `12.50`, `-3`, `1e3`; no spaces), `dec.to_str(d) -> Str`, `dec.from_int(n) -> Dec`, `dec.to_int(d) -> Int` (drops the decimals), `dec.round(d, places) -> Dec` (half away from zero), `dec.div(a, b, places) -> Dec`, `dec.abs(d)`
- `list.len(xs)`, `list.get(xs, i) -> Option<T>`, `list.push(xs, x) -> List<T>` (returns a new list), `list.concat(a, b)`, `list.range(from, to)` (excludes `to`), `list.sort(xs)` (Int, Str or Dec), `list.reverse(xs)`
- `map.empty()`, `map.get(m, k) -> Option<V>`, `map.set(m, k, v) -> Map` (returns a new map), `map.has(m, k) -> Bool`, `map.remove(m, k)`, `map.keys(m) -> List<K>`

Lists and maps are immutable: write `xs = list.push(xs, x);` with `var xs`.

With permissions:

- `fs.read_text(path) -> Result<Str, Error>`, `fs.exists(path) -> Result<Bool, Error>`, `fs.is_dir(path) -> Result<Bool, Error>`, `fs.list_dir(path) -> Result<List<Str>, Error>`: need `fs.read`
- `fs.write_text(path, s)`, `fs.append_text(path, s)`, `fs.create_dir(path)`, `fs.remove_file(path)`, each `-> Result<Unit, Error>`: need `fs.write`
- `net.http_get(url)`, `net.http_post(url, body)`, `net.request(method, url, headers, body)` (method such as `"PUT"`, headers a `Map<Str, Str>`), each `-> Result<HttpResponse, Error>`: need `net.connect("host:port")`. `https://host/path` uses port 443 and `http://` port 80 unless the URL names one. Redirects are not followed.
- `env.get(name) -> Option<Str>`: needs `env.read("NAME")`
- `clock.now_ms() -> Int`, `clock.monotonic_ms() -> Int`: need `clock`
- `random.int(lo, hi) -> Int` (inclusive): needs `random`
- `stdout.print(s)`, `stdout.println(s)`: need `stdout`
- `stdin.read_line() -> Option<Str>` (no newline; `None` at end), `stdin.read_all() -> Str`: need `stdin`

## Examples (promises)

Top level: `example "no fee when paid on time" { late_fee(500, 0) == 0 }`. The block is `Bool` and may call only functions that need nothing. `kavach review` runs every example. Add one for each function you write or change, including edge cases.

## Common patterns

```kavach
fn user_names(text: Str) -> Result<List<Str>, Error> {
    let data = json.parse(text)?;
    var names: List<Str> = [];
    for user in json.as_list(json.get(data, "users")?)? {
        names = list.push(names, json.as_str(json.get(user, "name")?)?);
    }
    Ok(names)
}

fn order_json(id: Int, total: Dec) -> Str {
    var o: Map<Str, Json> = map.empty();
    o = map.set(o, "id", json.int(id));
    o = map.set(o, "total", json.dec(total));
    json.to_str(json.object(o))
}

fn create_item(token: Str, item: Json) -> Result<Json, Error> needs net.connect("api.example.com:443") {
    var headers: Map<Str, Str> = map.empty();
    headers = map.set(headers, "Authorization", "Bearer " ++ token);
    headers = map.set(headers, "Content-Type", "application/json");
    let resp = net.request("POST", "https://api.example.com/v1/items", headers, json.to_str(item))?;
    if resp.status != 201 {
        return Err(NetError("status " ++ int.to_str(resp.status) ++ ": " ++ resp.body));
    }
    json.parse(resp.body)
}

fn days_late(due: Str, paid_at: Str) -> Result<Int, Error> {
    let paid = date.from_ms(date.parse_datetime(paid_at)?);
    Ok(date.days_between(date.parse(due)?, paid))
}

fn total(text: Str) -> Result<Dec, Error> {
    let rows = csv.records(text)?;
    var sum = 0.00;
    for row in rows {
        match map.get(row, "amount") {
            Some(a) => {
                sum = sum + dec.parse(str.trim(a))?;
            }
            None => {
                return Err(BadInput("no amount column"));
            }
        }
    }
    Ok(sum)
}

fn word_counts(text: Str) -> Map<Str, Int> {
    var counts: Map<Str, Int> = map.empty();
    for w in str.words(str.lower(text)) {
        let old = match map.get(counts, w) {
            Some(n) => n,
            None => 0,
        };
        counts = map.set(counts, w, old + 1);
    }
    counts
}

fn main() -> Unit needs stdin, stdout {
    var lines: List<Str> = [];
    var done = false;
    while not done {
        match stdin.read_line() {
            Some(line) => {
                lines = list.push(lines, line);
            }
            None => {
                done = true;
            }
        }
    }
    let counts = word_counts(str.join(lines, " "));
    for k in map.keys(counts) {
        let n = match map.get(counts, k) {
            Some(c) => c,
            None => 0,
        };
        stdout.println(k ++ ": " ++ int.to_str(n));
    }
}
```
