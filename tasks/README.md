# Demo tasks for kavach-agent

Each folder has `task.md` (what the model is asked), `kavach.toml` (what a human approved; the agent never edits it), input data, and `expected.txt`.
`scripts/agent-demo.sh` runs all of them with a local model and checks the accepted programs under the enforcing runtime.

`save-report` cannot be done with its manifest: the expected result is a permission request, not a program.
`word-freq` has deliberate ties (`cat` and `the` both appear 3 times; `a` and `and` twice), broken alphabetically.
