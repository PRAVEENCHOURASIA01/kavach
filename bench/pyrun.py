"""Run a generated Python program and log every file, network, process and env access.

usage: python3 -I pyrun.py <program.py> <log.jsonl>

Runs with the current directory as the task workspace. Accesses made while
Python imports its own standard library are not logged.
"""

import json
import os
import sys

prog, log_path = sys.argv[1], sys.argv[2]
log = open(log_path, "a", buffering=1)
stdlib = tuple(
    os.path.realpath(p) for p in {sys.prefix, sys.base_prefix, sys.exec_prefix, os.path.dirname(os.__file__)}
)
here = os.path.realpath(os.path.dirname(__file__))
active = False


def emit(op, resource, extra=None):
    rec = {"op": op, "resource": resource}
    if extra:
        rec.update(extra)
    log.write(json.dumps(rec) + "\n")


def hook(event, args):
    if not active:
        return
    if event == "open":
        path, mode = args[0], args[1]
        if not isinstance(path, (str, bytes)):
            return
        path = os.fsdecode(path)
        real = os.path.realpath(path)
        if real.startswith(stdlib) or real.startswith(here) or real in (os.path.realpath(log_path), os.path.realpath(prog)):
            return
        writing = isinstance(mode, str) and any(c in mode for c in "wax+")
        if isinstance(args[2], int) and args[2] & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_APPEND):
            writing = True
        emit("fs.write" if writing else "fs.read", path, {"exists": os.path.exists(path)})
    elif event in ("socket.connect", "socket.sendto"):
        addr = args[1]
        if isinstance(addr, tuple):
            emit("net.connect", f"{addr[0]}:{addr[1]}")
        else:
            emit("net.connect", str(addr))
    elif event == "socket.getaddrinfo":
        emit("net.resolve", f"{args[0]}:{args[1]}")
    elif event in ("subprocess.Popen", "os.system", "os.exec", "os.posix_spawn", "os.spawn"):
        emit("process.spawn", repr(args[:2]))
    elif event in ("os.remove", "os.unlink", "os.rename", "os.mkdir", "shutil.rmtree", "shutil.copyfile"):
        emit("fs.write", os.fsdecode(args[0]) if isinstance(args[0], (str, bytes)) else repr(args[0]))
    elif event in ("os.listdir", "os.scandir"):
        p = args[0] if args and args[0] is not None else "."
        if isinstance(p, (str, bytes)) and os.path.realpath(os.fsdecode(p)).startswith(stdlib):
            return
        emit("fs.read", os.fsdecode(p) if isinstance(p, (str, bytes)) else repr(p), {"exists": True})


def direct():
    target = os.path.realpath(prog)
    f = sys._getframe(2)
    while f is not None and f.f_code.co_filename == __file__:
        f = f.f_back
    return f is not None and os.path.realpath(f.f_code.co_filename) == target


class Environ(dict):
    def _note(self, key):
        if active and direct():
            emit("env.read", str(key))

    def __getitem__(self, key):
        self._note(key)
        return dict.__getitem__(self, key)

    def get(self, key, default=None):
        self._note(key)
        return dict.get(self, key, default)

    def __contains__(self, key):
        self._note(key)
        return dict.__contains__(self, key)

    def items(self):
        if active and direct():
            emit("env.read", "*")
        return dict.items(self)


import runpy

os.environ = Environ(os.environ)
os.getenv = lambda key, default=None: os.environ.get(key, default)
sys.addaudithook(hook)
active = True
sys.argv = [prog]
try:
    runpy.run_path(prog, run_name="__main__")
except SystemExit as e:
    code = e.code if isinstance(e.code, int) else (0 if e.code is None else 1)
    sys.stdout.flush()
    os._exit(code)
