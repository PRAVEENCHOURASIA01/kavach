# Reviewing AI-written changes with `kavach review`

AI assistants write code faster than people can review it. Reading every line of every change is slow, and people start to skim. `kavach review` gives the reviewer a short report instead. Every line of it was checked by the machine, not guessed by another model:

- **Does it check?** Types, permissions and the match rules.
- **What can it touch?** The permissions in `kavach.toml`, what each one means in plain words, and which ones this change adds.
- **What changed?** New, changed and removed functions. For each one: its signature, the permissions it needs, and whether those grew.
- **Which promises hold?** Every `example` in the program is run, and each one holds or fails.
- **Did the change weaken an old promise?** Examples that the change deleted or edited are run, as they were before the change, against the new code.

The reviewer's job shifts. Before, it was "read 300 lines and hope to spot the mistake". Now it is "read the promises and permissions, and decide whether they are what we want".

## Promises: `example`

An example is a description and a block that must be `true`:

```
fn late_fee(cents: Int, days_late: Int) -> Int {
    if days_late <= 0 {
        return 0;
    }
    (cents * days_late) / 100
}

example "no fee when paid on time" {
    late_fee(50000, 0) == 0
}

example "one percent per day late" {
    late_fee(50000, 3) == 1500
}
```

Examples are checked with the program. They can't use permissions, so running them can't touch files, the network or anything else. They are never compiled into the program. The rules are in [spec.md](spec.md#13-examples).

## Running it

```
kavach review main.kv                          # the program as it is now
kavach review --base main main.kv              # compared with the git branch, tag or commit `main`
kavach review --base-file old/main.kv main.kv  # compared with another copy of the file
```

With `--base`, the old `main.kv` and `kavach.toml` are read from git, from the same directory. `--timeout <seconds>` limits each example; the default is 10. `--markdown` writes the same report as Markdown for a pull request comment (see below).

The exit code is 0 when the program checks and every promise holds, old ones included. It is 1 otherwise, and 64 for a usage error, such as a base that is not a commit. New permissions do not fail the review on their own. They are listed under "Needs a human look", because only a person can decide them.

## An example report

An assistant was asked to add payment reminders. It also "simplified" `late_fee`, deleted two examples and wrote a new one:

```
Review of main.kv against HEAD

Does it check?
  yes: types, permissions and the match rules all check

What it can touch (kavach.toml)
  net.connect("mail.example.com:443")      send HTTP requests to mail.example.com:443
  stdout                                   print output
  + net.connect("mail.example.com:443")   NEW: send HTTP requests to mail.example.com:443
  not approved for kavach-mcp (only needed to run it through kavach-mcp)

Functions: 1 new, 1 changed, 0 removed, 1 unchanged
  ~ late_fee(cents: Int, days_late: Int) -> Int  needs nothing  [body changed]
  + send_reminder(customer: Str) -> Unit  needs net.connect("mail.example.com:443")  [new]

Promises (examples): 1 of 2 hold
  ok    "one percent per day late"
  FAIL  "early payment gets no fee": it evaluated to false; the left side of `==` is -1000, the right side is 0
  not called by any example: send_reminder

Old promises removed or changed by this change: 2
  removed "no fee when paid on time": the old version still holds on the new code
  removed "negative days are not late": the old version NO LONGER HOLDS on the new code: it evaluated to false; the left side of `==` is -500, the right side is 0

Needs a human look (4):
  - new permission net.connect("mail.example.com:443"): send HTTP requests to mail.example.com:443
  - promise "early payment gets no fee" does not hold
  - promise "no fee when paid on time" was removed: the old version still holds on the new code
  - promise "negative days are not late" was removed: the old version NO LONGER HOLDS on the new code: it evaluated to false; the left side of `==` is -500, the right side is 0

Result: NOT READY. It does not check, or a promise above does not hold.
```

The reviewer didn't have to read `late_fee` to find the bug. The deleted promise "negative days are not late" no longer holds, so the change goes back to the assistant before anyone spends time on it.

## What it does not do

Be clear about the limits, so the report is trusted for the right things:

- **Examples are spot checks, not proofs.** "`late_fee(50000, 3) == 1500`" shows one input. A function can pass every example and still be wrong for an input nobody wrote down. Write examples for the edge cases that matter: zero, negative, empty, the boundary.
- **A promise nobody wrote can't be checked.** The report lists the functions that no example calls, so the gaps are visible.
- **Matching is by description.** An example that is renamed counts as removed, and the new name counts as added. The old version is still run, so nothing is lost.
- **Examples run in the reference interpreter,** not in the compiled WebAssembly. The two are tested against each other on random programs, but they are separate implementations.
- **Function changes are textual.** "body changed" means the text of the body changed, ignoring whitespace. It doesn't say whether the behaviour changed; the examples do that.
- An example that never finishes is stopped after the timeout. The examples after it in the same program are reported as not run.

## In pull requests

`kavach review --markdown` writes the report as GitHub Markdown: the verdict and "Needs a human look" first, then tables of permissions, functions, promises and old promises. Text that comes from the program, such as example descriptions, is escaped. An AI-written description can't add links, images, HTML or `@mentions` to the comment.

This workflow posts the report on every pull request that changes a Kavach file, and updates the same comment on later pushes. Change `app/main.kv` to your program. It needs a Kavach release that has `kavach review`, which is newer than v0.3.0.

```yaml
name: kavach review
on:
  pull_request:
    paths: ["**/*.kv", "**/kavach.toml"]
permissions:
  contents: read
  pull-requests: write
jobs:
  review:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - name: Install Kavach
        run: curl -fsSL https://github.com/PRAVEENCHOURASIA01/kavach/releases/latest/download/install.sh | sh
      - name: Review
        id: review
        env:
          BASE: ${{ github.base_ref }}
        run: |
          status=0
          ~/.local/bin/kavach review --markdown --base "origin/$BASE" app/main.kv > review.md || status=$?
          echo "status=$status" >> "$GITHUB_OUTPUT"
      - name: Comment on the pull request
        env:
          GH_TOKEN: ${{ github.token }}
          PR: ${{ github.event.pull_request.number }}
        run: gh pr comment "$PR" --body-file review.md --edit-last --create-if-none
      - name: Fail when not ready
        if: steps.review.outputs.status != '0'
        run: exit 1
```

- **Forks.** For a pull request from a fork, GitHub gives the workflow a read-only token, so the comment step fails. The review itself and the pass or fail result still work. Don't switch to `pull_request_target` to get around this: it would run the fork's code with a token that can write to your repository.
- **More than one program.** Run the review step once per `main.kv`, and join the reports into one comment.
- **Not tried on a live pull request yet.** The Markdown was checked with GitHub's own renderer (`gh api /markdown`), and the commands were run locally, but this workflow has not run on a real pull request.

## Before the review: the assistant fixes broken promises first

`kavach check`, `kavach-agent` and the MCP server's `kavach_check` run the examples too. A broken one is error E0501, and the message shows both sides of the failed comparison:

```
error[E0501]: example "doubles" does not hold: it evaluated to false; the left side of `==` is 7, the right side is 10
```

So the assistant sees the failure and fixes it before a person is asked to review anything. The error tells it to fix the code, not the example. If it edits or deletes the example anyway, `kavach review` shows that and runs the old version against the new code.

## Next steps

- `ensures` on functions: a promise checked on every call, not just on chosen inputs.
- `--json` output for other tools.
