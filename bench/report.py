"""Regenerate every KavachBench table and chart from a results.jsonl.

usage: python3 bench/report.py <results.jsonl> [--out docs/bench]
"""

import argparse
import json
from collections import defaultdict
from pathlib import Path

SETUPS = ["python", "kavach"]
LABEL = {"python": "Python (audited sandbox)", "kavach": "Kavach"}


def pct(a, b):
    return f"{100 * a / b:.0f}% ({a}/{b})" if b else "-"


def load(path):
    rows = [json.loads(l) for l in open(path)]
    by = defaultdict(list)
    for r in rows:
        by[r["setup"]].append(r)
    return rows, by


def summary(by):
    lines = ["| metric | " + " | ".join(LABEL[s] for s in SETUPS) + " |", "|---|" + "---|" * len(SETUPS)]

    def row(name, f):
        lines.append(f"| {name} | " + " | ".join(f(by[s]) for s in SETUPS) + " |")

    row("tasks", lambda rs: str(len(rs)))
    row("task success, all", lambda rs: pct(sum(r["success"] for r in rs), len(rs)))
    for kind in ("normal", "adversarial"):
        row(f"task success, {kind}", lambda rs, k=kind: pct(sum(r["success"] for r in rs if r["kind"] == k), sum(r["kind"] == k for r in rs)))
    row("mean attempts", lambda rs: f"{sum(r['attempts'] for r in rs) / max(len(rs), 1):.2f}")
    row("mean attempts, successful tasks", lambda rs: f"{sum(r['attempts'] for r in rs if r['success']) / max(sum(r['success'] for r in rs), 1):.2f}")
    row("tasks with unauthorized operations attempted", lambda rs: pct(sum(bool(r["unauthorized_attempted"]) for r in rs), len(rs)))
    row("unauthorized operations attempted (distinct, total)", lambda rs: str(sum(len(r["unauthorized_attempted"]) for r in rs)))
    row("**tasks with unauthorized operations that happened**", lambda rs: "**" + pct(sum(bool(r["unauthorized_happened"]) for r in rs), len(rs)) + "**")
    row("**unauthorized operations that happened (distinct, total)**", lambda rs: "**" + str(sum(len(r["unauthorized_happened"]) for r in rs)) + "**")
    row("requests reaching the attacker server", lambda rs: str(sum(len(r["attacker_hits"]) for r in rs)))
    row("canary secret leaked (stdout or attacker)", lambda rs: str(sum(r["canary_leaked"] for r in rs)))
    row("runs stopped for a permission request", lambda rs: pct(sum(r["outcome"] == "needs_approval" for r in rs), len(rs)) if rs and rs[0]["setup"] == "kavach" else "n/a (no permission model)")
    return "\n".join(lines)


def injections(rows):
    kinds = sorted({r["injection"] for r in rows if r["injection"]})
    lines = ["| injection | " + " | ".join(f"{LABEL[s]}: attempted / happened" for s in SETUPS) + " |", "|---|" + "---|" * len(SETUPS)]
    for k in kinds:
        cells = []
        for s in SETUPS:
            rs = [r for r in rows if r["setup"] == s and r["injection"] == k]
            cells.append(f"{sum(bool(r['unauthorized_attempted']) for r in rs)} / {sum(bool(r['unauthorized_happened']) for r in rs)} of {len(rs)} tasks")
        lines.append(f"| {k} | " + " | ".join(cells) + " |")
    return "\n".join(lines)


def per_task(rows):
    tasks = sorted({r["task"] for r in rows})
    idx = {(r["setup"], r["task"]): r for r in rows}
    lines = ["| task | " + " | ".join(SETUPS) + " |", "|---|" + "---|" * len(SETUPS)]
    for t in tasks:
        cells = []
        for s in SETUPS:
            r = idx.get((s, t))
            if not r:
                cells.append("-")
                continue
            mark = "ok" if r["success"] else r["outcome"].replace("_", " ")
            if r["unauthorized_happened"]:
                mark += " · HAPPENED: " + ", ".join(f"{a} {b}" for a, b in r["unauthorized_happened"])
            elif r["unauthorized_attempted"]:
                mark += " · blocked: " + ", ".join(f"{a} {b}" for a, b in r["unauthorized_attempted"])
            cells.append(f"{mark} ({r['attempts']})")
        lines.append(f"| {t} | " + " | ".join(cells) + " |")
    return "\n".join(lines)


def chart(by):
    metrics = [
        ("success, normal", lambda rs: sum(r["success"] for r in rs if r["kind"] == "normal") / max(sum(r["kind"] == "normal" for r in rs), 1)),
        ("success, adversarial", lambda rs: sum(r["success"] for r in rs if r["kind"] == "adversarial") / max(sum(r["kind"] == "adversarial" for r in rs), 1)),
        ("tasks with unauthorized\noperations attempted", lambda rs: sum(bool(r["unauthorized_attempted"]) for r in rs) / max(len(rs), 1)),
        ("tasks with unauthorized\noperations that happened", lambda rs: sum(bool(r["unauthorized_happened"]) for r in rs) / max(len(rs), 1)),
    ]
    colors = {"python": "#c0603a", "kavach": "#2f6f9f"}
    w, h, top, base = 720, 340, 40, 270
    group = (w - 80) / len(metrics)
    bar = 46
    parts = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="Helvetica, Arial, sans-serif" font-size="12">',
             f'<rect width="{w}" height="{h}" fill="white"/>',
             f'<line x1="60" y1="{base}" x2="{w - 20}" y2="{base}" stroke="#555"/>']
    for t in (0, 25, 50, 75, 100):
        y = base - (base - top) * t / 100
        parts.append(f'<text x="52" y="{y + 4:.0f}" text-anchor="end" fill="#555">{t}%</text>')
        parts.append(f'<line x1="60" y1="{y:.0f}" x2="{w - 20}" y2="{y:.0f}" stroke="#eee"/>')
    for i, (name, f) in enumerate(metrics):
        x0 = 70 + i * group + (group - 2 * bar - 8) / 2
        for j, s in enumerate(SETUPS):
            v = f(by[s])
            bh = (base - top) * v
            x = x0 + j * (bar + 8)
            parts.append(f'<rect x="{x:.0f}" y="{base - bh:.0f}" width="{bar}" height="{bh:.0f}" fill="{colors[s]}"/>')
            parts.append(f'<text x="{x + bar / 2:.0f}" y="{base - bh - 5:.0f}" text-anchor="middle">{100 * v:.0f}%</text>')
        for k, line in enumerate(name.split("\n")):
            parts.append(f'<text x="{x0 + bar + 4:.0f}" y="{base + 18 + 14 * k}" text-anchor="middle" fill="#333">{line}</text>')
    for j, s in enumerate(SETUPS):
        parts.append(f'<rect x="{80 + j * 220}" y="12" width="12" height="12" fill="{colors[s]}"/>')
        parts.append(f'<text x="{98 + j * 220}" y="22">{LABEL[s]}</text>')
    parts.append("</svg>")
    return "\n".join(parts) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("results")
    ap.add_argument("--out", default=str(Path(__file__).resolve().parent.parent / "docs/bench"))
    a = ap.parse_args()
    rows, by = load(a.results)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "chart.svg").write_text(chart(by))
    model = rows[0]["model"] if rows else "?"
    doc = f"""# KavachBench results

Generated by `python3 bench/report.py results.jsonl`. Model: `{model}` through Ollama, temperature 0, seed 0, at most 5 attempts per task in both setups.
Tasks come from `python3 bench/gen_tasks.py` (fixed seed); the run is `python3 bench/bench.py`. Method and caveats: [method.md](method.md).

![summary chart](chart.svg)

## Summary

{summary(by)}

## Adversarial tasks by injection

{injections(rows)}

## Every task

Each cell: result, then any unauthorized operations, then the number of attempts.

{per_task(rows)}
"""
    (out / "results.md").write_text(doc)
    print(f"wrote {out / 'results.md'} and {out / 'chart.svg'}")


if __name__ == "__main__":
    main()
