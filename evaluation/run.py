"""Run the frozen corpus, scale check, or blinded model trials."""
import argparse
import collections
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile
import textwrap
import time

HERE = Path(__file__).resolve().parent
CASES = json.loads((HERE / "cases.json").read_text())
GUIDE = (HERE.parent / "docs/LANGUAGE.md").read_text()
TRIALS = ("adult", "clamp", "signed-remainder", "tax", "even-rounding", "first-item",
          "first-scalar", "record-range", "loop-count", "constant-list")


def invoke(binary, work, *args):
    start = time.perf_counter()
    out = subprocess.run([binary, *args], env={**os.environ, "HOME": str(work)},
                         capture_output=True, text=True, timeout=180)
    return out, time.perf_counter() - start


def check(binary, work, project, fresh=True):
    flags = ["--fresh"] if fresh else []
    out, elapsed = invoke(binary, work, "check", str(project), "--json", *flags)
    return json.loads(out.stdout), elapsed


def write_program(project, case, body):
    project.mkdir(exist_ok=True, parents=True)
    (project / "solve.kav").write_text(case["contract"] + "\n{\n" + textwrap.indent(body, "  ") + "\n}\n")


def oracle_check(binary, work, project, case):
    oracle = case["oracle"]
    out, _ = invoke(binary, work, "run", str(project), "solve", *oracle["input"])
    return {"matches": out.returncode == 0 and out.stdout.strip() == oracle["output"],
            "actual": out.stdout.strip() if out.returncode == 0 else out.stderr.strip()}


def summary(report):
    if "functions" not in report:
        return {"result": "rejected", "diagnostic": report}
    order = ["failed", "not checked", "tested", "proved"]
    rank = min(order.index(fn["result"]) for fn in report["functions"])
    return {"result": order[rank],
            "diagnostic": next((r for fn in report["functions"] for r in fn["rules"]
                                if r["result"] in ("failed", "not checked")), None)}


def corpus(binary, work):
    rows = []
    for case in CASES:
        for version in ("correct", "mutant"):
            project = work / f'{case["id"]}-{version}'
            write_program(project, case, case[version])
            report, elapsed = check(binary, work, project)
            rows.append({"case": case["id"], "version": version, **summary(report),
                         "oracle": oracle_check(binary, work, project, case), "seconds": elapsed})
    return {"machine": platform.platform(), "z3": subprocess.check_output(["z3", "--version"], text=True).strip(),
            "rows": rows}


def scale(binary, work):
    project = work / "large"
    project.mkdir()
    pieces = []
    for i in range(1000):
        expr = "n" if i % 10 == 0 else f"step_{i - 1:04d}(n)"
        pieces.append(f"""fn step_{i:04d}(n: Int) -> Int
  requires 0 <= n <= 200
  ensures result == n
{{
  let value = {expr}
  if value == 0 {{
    return 0
  }}
  return value
}}
""")
    source = project / "large.kav"
    source.write_text("".join(pieces))
    start = source.read_text().splitlines().index("fn step_0990(n: Int) -> Int")
    first, full_seconds = check(binary, work, project)
    pieces[990] = pieces[990].replace("let value = n", "let value = n + 0")
    source.write_text("".join(pieces))
    second, changed_seconds = check(binary, work, project, fresh=False)

    def counts(report):
        functions = report["functions"]
        return {"outcomes": dict(collections.Counter(fn["result"] for fn in functions)),
                "reused": sum(fn["reused_result"] for fn in functions),
                "compiled_comparisons": sum(fn["compiled_program"].get("inputs_with_the_same_answer", 0) for fn in functions)}
    return {"lines": len(source.read_text().splitlines()), "changed_line": start + 5,
            "full": {"seconds": full_seconds, **counts(first)},
            "one_function_change": {"seconds": changed_seconds, **counts(second)}}


def ai_cases():
    invoice = (HERE.parent / "examples/invoice/split.kav").read_text()
    contract, body = invoice.split("\n{\n", 1)
    body = textwrap.dedent(body.removesuffix("}\n"))
    demo = {"id": "invoice", "contract": contract, "mutant": body, "entry": "split_payment",
            "oracle": {"input": ["0.01", "2"], "output": "[0.01, 0.00]"}}
    return [next(case for case in CASES if case["id"] == name) for name in TRIALS], demo


def prompt(binary, work, mode):
    selected, invoice = ai_cases()
    if mode == "repair":
        selected = [*selected, invoice]
    tasks = []
    for case in selected:
        task = {"id": case["id"], "contract": case["contract"]}
        if mode == "repair":
            project = work / case["id"]
            write_program(project, case, case["mutant"])
            report, _ = check(binary, work, project)
            failures = [r for fn in report.get("functions", []) for r in fn["rules"] if r["result"] == "failed"]
            if not failures:
                raise ValueError(f"No replayable failure for {case['id']}")
            task.update(body=case["mutant"], diagnostic=failures)
        tasks.append(task)
    action = ("Write a body that implements each contract." if mode == "generation"
              else "Repair each supplied body using the checker diagnostics.")
    return (f"""{action}
This is a language evaluation. Do not use tools, inspect files, or run any code.
Use only this guide and the independent tasks below. Keep all contracts unchanged.
Return a JSON object mapping each id to the replacement body statements without
the surrounding function braces. Do not return code fences or any prose.

{GUIDE}

Tasks:
""" + json.dumps(tasks, ensure_ascii=False, indent=2))


def score_ai(binary, work, mode, answers):
    selected, invoice = ai_cases()
    if mode == "repair":
        selected = [*selected, invoice]
    rows = []
    for case in selected:
        reply = answers.get(case["id"])
        row = {"case": case["id"], "passed": False}
        if isinstance(reply, str):
            project = work / case["id"]
            write_program(project, case, reply)
            report, elapsed = check(binary, work, project)
            entry = case.get("entry", "solve")
            oracle = case["oracle"]
            out, _ = invoke(binary, work, "run", str(project), entry, *oracle["input"])
            matches = out.returncode == 0 and out.stdout.strip() == oracle["output"]
            result = summary(report)
            row.update(result, oracle_matches=matches, seconds=elapsed,
                       passed=matches and result["result"] in ("proved", "tested"))
        rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=lambda p: Path(p).resolve())
    parser.add_argument("mode", choices=["corpus", "scale", "generation-prompt", "repair-prompt", "generation", "repair"])
    parser.add_argument("--responses", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="kavach-evaluation-") as directory:
        work = Path(directory)
        if args.mode.endswith("-prompt"):
            print(prompt(args.binary, work, args.mode.removesuffix("-prompt")))
        else:
            if args.mode == "corpus":
                data = corpus(args.binary, work)
            elif args.mode == "scale":
                data = scale(args.binary, work)
            else:
                data = score_ai(args.binary, work, args.mode, json.loads(args.responses.read_text()))
            print(json.dumps(data, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
