# Kavach evaluation

Kavach caught **18 of 20 seeded bugs**. All 20 correct programs passed their contracts and independent output checks, with **zero false alarms**. Checks for the 40 programs took **1.65 seconds** in total, summing elapsed times for the individual checker processes. The two misses passed at different levels.

| Miss | What happened |
| --- | --- |
| Score multiplier | The approved rule required a nonnegative score. The mutant multiplied by three instead of two and still satisfied that rule. The independent check expected 6 for input 3 and got 9. |
| Rare customer code | The exact string `subscription-internal-827` triggered an incorrect branch. The text generator missed it. Kavach reported **tested** and the independent check observed the error. |

The correct programs finished with 15 **proved** and five **tested** function-level outcomes, using the weakest outcome for multi-function programs. The incorrect programs contained boundary, range, rounding, overflow, collection, text and control-flow errors. Each of the 20 pairs shares a contract frozen in commit `4c54527` before evaluation. The harness materializes both standalone programs, checks each in a fresh temporary project, and runs an independent, predefined witness against its expected output. It scores contract outcomes separately from the signature gate. The signed demo exercises that gate. [Corpus](cases.json) · [Raw results](results.json)

## Assistant trials

| Task | Passed | Method |
| --- | ---: | --- |
| Write a working body | 10/10 | The model received the short guide and function contracts. |
| Repair a failing body | 11/11 | The model also received the wrong bodies and their Kavach diagnostics. The invoice demo was included. |

These were two fresh Codex CLI sessions using `gpt-6.3-astra`, one batch per task. The model received no oracle outputs and was instructed to use only the supplied prompt. A body passed if Kavach reported **proved** or **tested** for every function and the independent output check matched. The tasks are small, the two batches share task families, and each task has one independent witness. These results describe the sampled tasks. [Writing responses](ai-generation.json) · [Repair responses](ai-repair.json)

## Scale

| 10,000-line generated project | Elapsed | Complete results reused |
| --- | ---: | ---: |
| Full check of 1,000 functions | 2.563 s | 0 |
| One-function edit | 0.065 s | 990 |

The edit changed `n` to `n + 0` in the first function in a ten-function call chain. Kavach reran checks affected by the edit and reused the other 990 results. The full check compared 201,000 compiled executions with the interpreter. The generated project repeats simple bounded functions, so these times describe incremental overhead for that shape of code.

All timings used an optimized build on arm64 macOS 27.3 with Rust 1.100.1 and Z3 5.5.0. Installation into an empty Cargo cache and target directory took 16.78 seconds on that machine with Rust and Z3 already installed. The freshly installed binary completed the automated signed invoice demo in 1.61 seconds using a disposable key. It found the one-cent failure, passed the model's repair on 10,000 inputs, returned `[0.01, 0.00]` from WebAssembly, and blocked the weakened contract.

## Reproduce

```sh
cargo build --release --locked
python3 evaluation/run.py target/release/kavach corpus
python3 evaluation/run.py target/release/kavach scale
python3 evaluation/run.py target/release/kavach generation --responses evaluation/ai-generation.json
python3 evaluation/run.py target/release/kavach repair --responses evaluation/ai-repair.json
python3 evaluation/verify_demo.py target/release/kavach
```

Use `generation-prompt` and `repair-prompt` in place of the scoring modes to recreate the prompts. The signed demo test needs pseudoterminal access. [Guarantees and limits](../docs/GUARANTEES.md)
