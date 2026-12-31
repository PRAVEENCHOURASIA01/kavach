"""Drives `kavach approve` through a real terminal, the way a person would.

usage: terminal.py path-to-kavach
"""
import os, pty, re, select, shutil, signal, subprocess, sys, tempfile, time

KAVACH = sys.argv[1]
CODE = 'fn half(a: Int) -> Int\n  requires a >= 0\n  ensures "at most half": result * 2 <= a\n{ return a / 2 }\n'
root = tempfile.mkdtemp(prefix="kavach-terminal-")
project, home = os.path.join(root, "project"), os.path.join(root, "home")
os.makedirs(project); os.makedirs(home)
env = dict(os.environ, HOME=home)
source, lock = os.path.join(project, "half.kav"), os.path.join(project, "kavach.lock")


def write(text):
    with open(source, "w") as f:
        f.write(text)


def read_lock():
    return open(lock).read() if os.path.exists(lock) else None


def person(*answers):
    """Run `kavach approve` in a terminal. Returns its exit code and screen."""
    answers = list(answers)
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(KAVACH, [KAVACH, "approve", project], env)
    screen, seen = "", 0
    while True:
        if not select.select([fd], [], [], 15)[0]:
            os.kill(pid, signal.SIGKILL)
            sys.exit(f"FAILED: kavach is waiting for an answer the test does not have\n{screen}")
        try:
            data = os.read(fd, 4096)
        except OSError:
            break
        if not data:
            break
        screen += data.decode()
        if answers and re.search(r"(\[y/N\] |: )$", screen[seen:]):
            seen = len(screen)
            # The password library hides typing just after it shows the prompt,
            # so answer at a person's speed, not a robot's.
            time.sleep(0.1)
            os.write(fd, (answers.pop(0) + "\n").encode())
    return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]), screen


def check():
    return subprocess.run([KAVACH, "check", project], env=env, capture_output=True, text=True)


def expect(condition, what, detail=""):
    if not condition:
        sys.exit(f"FAILED: {what}\n{detail}")
    print("ok:", what)


try:
    write(CODE)
    # An assistant's shell has no terminal, whatever it pipes in.
    out = subprocess.run([KAVACH, "approve", project], env=env, input="y\nsecret pass\nsecret pass\n", capture_output=True, text=True, start_new_session=True)
    expect(out.returncode == 2 and "needs a person at a terminal" in out.stderr, "approval cannot be piped in", out.stderr)
    expect(read_lock() is None and not os.listdir(home), "nothing was written")

    code, screen = person("n")
    expect(code == 0 and "Nothing was approved" in screen and read_lock() is None, "answering no approves nothing", screen)
    code, screen = person("y", "short")
    expect(code == 2 and "too short" in screen and read_lock() is None, "a short passphrase is refused", screen)
    code, screen = person("y", "secret pass", "secret past")
    expect(code == 2 and "different" in screen and read_lock() is None, "two different passphrases are refused", screen)
    code, screen = person("y", "secret pass", "secret pass")
    expect(code == 0 and "Locked 1 decision" in screen and "result * 2 <= a" in screen, "the first approval works", screen)
    expect("secret pass" not in screen, "the passphrase is never shown")
    expect(check().returncode == 0, "the approved project passes")

    first = read_lock()
    write(CODE.replace("result * 2 <= a", "result <= a"))
    expect(check().returncode == 1, "a weaker contract is blocked")
    code, screen = person("y", "wrong pass")
    expect(code == 2 and "not the right passphrase" in screen and read_lock() == first, "a wrong passphrase changes nothing", screen)
    expect("- " in screen and "result * 2 <= a" in screen and "result <= a" in screen, "the change is shown before approval", screen)
    expect(check().returncode == 1, "the weaker contract is still blocked")
    code, screen = person("y", "secret pass")
    expect(code == 0 and check().returncode == 0, "the person can approve a change", screen)

    write(CODE.replace("half(", "other("))
    code, screen = person("n", "y", "secret pass")
    expect(code == 0 and "REMOVED FUNCTION" in screen and '"half"' not in read_lock(), "the person can remove an approval", screen)

    # Five failed versions stop the loop until a person allows more.
    write(CODE)
    code, screen = person("y", "secret pass")
    expect(code == 0, "the contract is approved again", screen)
    for n in range(1, 6):
        write(CODE.replace("a / 2", f"a / 2 + {n}"))
        out = check()
    expect("STOPPED: 5 attempts failed" in out.stdout, "the loop stops after five failed attempts", out.stdout)
    write(CODE)
    expect(check().returncode == 1, "correct code still waits for a person")
    code, screen = person("y", "wrong pass")
    expect(code == 2 and check().returncode == 1, "a wrong passphrase cannot allow more attempts", screen)
    code, screen = person("y", "secret pass")
    expect(code == 0 and "Allowed more repair attempts" in screen, "the person can allow more attempts", screen)
    expect(check().returncode == 0, "then it passes")
finally:
    shutil.rmtree(root)
