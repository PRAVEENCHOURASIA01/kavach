# Kavach

Kavach checks AI-written code against rules a person approved. It gives the assistant a failing input and the rule it broke, so the assistant can repair the function body.

## Install

Install [Rust](https://rustup.rs) and [Z3](https://github.com/Z3Prover/z3). On macOS, `brew install z3` installs the solver. From the `rebuild` checkout:

```sh
cargo install --locked --path .
kavach --version
```

Kavach is written in Rust. Tagged enums and pattern matching fit a small compiler, and a single executable can run generated WebAssembly with Wasmi. Z3 is an external process.

## Try the invoice demo

Follow the [invoice tutorial](docs/TUTORIAL.md) to approve the rules, catch a one-cent rounding error, apply the assistant's repair, and see Kavach block a later contract change.

| Command | What it does |
| --- | --- |
| `kavach approve [folder]` | Review and sign new, changed or removed contracts at a terminal. |
| `kavach check [folder]` | Check contracts and compare the interpreter with WebAssembly. Add `--json` for an assistant or `--fresh` to bypass saved results. |
| `kavach run <folder> <function> [inputs]` | Check the entry preconditions and run the compiled function. |
| `kavach review [folder]` | Show approval decisions, rule results and evidence of weak contracts. Add `--fresh` to recheck the code. |

`check` exits with 0 when the approved project passes, 1 when it cannot pass, or 2 when there is a command or source error. Read each result at the level shown.

| Result | Meaning |
| --- | --- |
| **Proved** | Z3 established the supported rule for all allowed inputs. |
| **Tested** | The rule passed the reported number of generated, distinct inputs. |
| **Failed** | Kavach replayed a counterexample and reports the smallest failing input it found. |
| **Not checked** | Kavach could not establish or adequately test the rule and gives the reason. |

The WebAssembly comparison is tested. A successful run means the code satisfied its approved contracts at the levels reported. Read the [language guide](docs/LANGUAGE.md), [guarantees and limits](docs/GUARANTEES.md), and [evaluation](evaluation/RESULTS.md).

## Assistant setup

Start the project-scoped stdio server with `kavach mcp /absolute/path/to/project`. For example, add this server to a client's MCP configuration:

```json
{
  "mcpServers": {
    "kavach": {
      "command": "kavach",
      "args": ["mcp", "/absolute/path/to/project"]
    }
  }
}
```

The tools provide the language guide and structured checks. The assistant writes code through its editor and checks again. Approval is a terminal command that requires the person's passphrase. After five failed versions, checking that function stops until a person unlocks the key and allows more attempts.

## Development

Run `./test.sh` with Rust, Z3, Python 3 and a usable pseudoterminal. The [study notes](docs/STUDY.md) summarize influences and the [plan](docs/PLAN.md) records the design decisions.
