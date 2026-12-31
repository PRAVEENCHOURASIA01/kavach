# What Kavach guarantees

**Proved** is a statement about a particular approved rule under its `requires`, with the source semantics modeled by Kavach. It relies on the conclusions for any called functions. **Tested** means the stated generated inputs passed. An input generator can miss edge cases. WebAssembly agreement is sampled even for proved source code.

Kavach uses Z3 for arithmetic, boolean reasoning, structs, enums and supported list expressions. Loops and their invariants, collection rules such as `sum`, and text use generated tests. A solver work limit can trigger testing. A solver crash or wall-clock timeout leaves affected rules unchecked unless a replay already established a failure. A loop execution that consumes its budget cannot make a check pass.

## What you trust

- The approved contracts and data declarations express all requirements you care about. A surviving mutation is evidence of a gap for a particular change and input. A mutation run with no witness gives limited evidence.
- The parser, type checker, reference interpreter, test generator, translation to Z3 and Z3 itself implement the stated semantics. The Wasm compiler, compiled value representation and Wasmi implement the executable semantics. The comparison can miss errors shared across implementations.
- The approval key and passphrase stay under a person's control. Kavach uses the Minisign library to check the signature. An assistant with project access can propose edits, while the existing trusted public key determines whether a lock is accepted. Protect the key directory and keep the displayed fingerprint with your review. A program running as your OS account can replace the local trust anchor, capture your passphrase, or alter the checker. Treat first-time key setup as a human step.
- Cached results and attempt counts are local workspace data. Use `check --fresh` or `review --fresh` when auditing a workspace that may have been edited outside the normal workflow. Protect signed locks from rollback. Restoring an older signed lock restores the corresponding older approvals.

`run` checks the entry preconditions, then executes the compiled function. Run `check` to validate call preconditions and postconditions. A call that violates a callee's preconditions is a source check failure. Compiled comparison counts exclude those inputs and inputs stopped by the loop budget.

Future work includes proofs for loop invariants, decoding structured solver counterexamples, and input generation that targets text literals and rare combinations.
