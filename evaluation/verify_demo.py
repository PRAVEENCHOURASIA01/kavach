"""Exercise the invoice demo with a disposable approval key and record timings."""
import json
import os
from pathlib import Path
import pty
import re
import select
import subprocess
import sys
import tempfile
import textwrap
import time

HERE = Path(__file__).resolve().parent
BINARY = str(Path(sys.argv[1]).resolve())
PASSPHRASE = "disposable invoice fixture key"


def approve(project, env):
    process, fd = pty.fork()
    if process == 0:
        os.execve(BINARY, [BINARY, "approve", str(project)], env)
    answers = iter(("y", PASSPHRASE, PASSPHRASE))
    screen, seen = "", 0
    try:
        while True:
            if not select.select([fd], [], [], 15)[0]:
                os.kill(process, 9)
                raise TimeoutError("Approval prompt stalled")
            try:
                data = os.read(fd, 4096)
            except OSError:
                break
            if not data:
                break
            screen += data.decode(errors="replace")
            if re.search(r"(\[y/N\] |: )$", screen[seen:]):
                seen = len(screen)
                time.sleep(0.1)
                os.write(fd, (next(answers) + "\n").encode())
    finally:
        os.close(fd)
        _, status = os.waitpid(process, 0)
    assert os.waitstatus_to_exitcode(status) == 0 and "Locked 1 decision" in screen, screen


def check(project, env):
    run = subprocess.run([BINARY, "check", str(project), "--json"], env=env,
                         capture_output=True, text=True, timeout=60)
    return run.returncode, json.loads(run.stdout)


def main():
    start = time.perf_counter()
    with tempfile.TemporaryDirectory(prefix="kavach-invoice-demo-") as directory:
        project = Path(directory) / "invoice"
        project.mkdir()
        env = {**os.environ, "HOME": directory}
        source = project / "split.kav"
        original = (HERE.parent / "examples/invoice/split.kav").read_text()
        contract = original.split("\n{\n", 1)[0]
        source.write_text(original)
        approve(project, env)
        signed = (project / "kavach.lock").read_bytes()

        first_status, first = check(project, env)
        assert first_status == 1, first
        result = first["functions"][0]
        failure = next(rule for rule in result["rules"] if rule["rule"] == "payments add up to the invoice total")
        assert result["approval"]["status"] == "approved" and failure["result"] == "failed", first
        assert failure["input"] == {"total": "0.01", "parts": "2"}, failure

        repair = json.loads((HERE / "ai-repair.json").read_text())["invoice"]
        fixed = contract + "\n{\n" + textwrap.indent(repair, "  ") + "\n}\n"
        source.write_text(fixed)
        second_status, second = check(project, env)
        assert second_status == 0 and second["ok"], second
        compiled = subprocess.check_output([BINARY, "run", str(project), "split_payment", "0.01", "2"], text=True, env=env).strip()
        assert compiled == "[0.01, 0.00]", compiled

        source.write_text(fixed.replace("sum(payment in result: payment) == total", "sum(payment in result: payment) >= 0"))
        third_status, third = check(project, env)
        assert third_status == 1 and not third["ok"], third
        changed = third["functions"][0]["approval"]
        assert changed["status"] == "changed without approval" and (project / "kavach.lock").read_bytes() == signed, third
        review = subprocess.run([BINARY, "review", str(project)], env=env, capture_output=True, text=True, timeout=60)
        assert review.returncode == 1 and "restore or approve the contract change" in review.stdout, review
        print(json.dumps({"seconds": time.perf_counter() - start, "failure": failure,
                          "verified_repair": second["functions"][0], "compiled_output": compiled,
                          "contract_change": changed}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
