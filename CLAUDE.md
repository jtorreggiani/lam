# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

LAM (Logic Abstract Machine) — a register-based abstract machine for logic programming in Rust, modeled loosely on the WAM. It ships a library (`lam`) plus a `lamc` binary that can either run `.lam` instruction files or compile/execute `.pl` Prolog files. Work in progress; the Prolog frontend and the `.lam` instruction parser are both incomplete.

`SPECIFICATION.md` is the normative reference for instruction semantics and machine invariants — keep it in sync when adding or changing an `Instruction` variant.

## Commands

```bash
cargo build                       # debug build
cargo build --release
cargo test                        # all tests (integration tests under tests/)
cargo test --test test_cut        # one test file
cargo test test_cut_basic         # one test by name substring
cargo bench                       # criterion benches (benches/machine_bench.rs)
./bin/coverage                    # tarpaulin HTML + lcov into coverage/, then regenerate coverage.svg
```

Running programs:

```bash
cargo run -- examples/hello_world.lam          # parse and execute LAM instructions
cargo run -- examples/hello_world.pl --execute # compile Prolog and execute in-process
cargo run -- examples/hello_world.pl           # compile only -> writes examples/hello_world.lam
RUST_LOG=debug cargo run -- <file>             # env_logger tracing (debug! calls in core/unification)
```

CI (`.github/workflows/ci.yml`) only runs `cargo build` and `cargo test`; the coverage/badge steps are commented out. The badge is regenerated locally via `./bin/coverage` (requires `npm install`).

## Architecture

Two layers, with a one-way dependency: `src/prolog/` (surface language) compiles down to `src/machine/` (execution engine).

### `src/machine/` — the abstract machine

- **`core.rs`** — the `Machine` struct: registers (`Vec<Option<Term>>`), `code`, `pc`, control stack, choice stack, `predicate_table` (name → clause addresses), `index_table` (name → first-arg key → addresses), `uf` union-find, and a `builtins: HashMap<String, fn(&mut Machine) -> Result<(), MachineError>>` map. Also holds `unify`, the built-ins (`print`, `print_subst`, `write`, `nl`, `halt`, `=`), `step`, and `run`.
- **`instruction.rs`** — the `Instruction` enum and its `Display` impl (the textual `.lam` form). `Instruction::execute` is a pure dispatch table onto `Machine::execute_*` methods.
- **`execution.rs`** — all `execute_*` methods as an `impl Machine` block. Adding an instruction means touching four places: the enum variant, its `Display` arm, the `execute` dispatch arm, the `execute_*` body, plus a mnemonic arm in `instruction_parser.rs` and a section in `SPECIFICATION.md`.
- **`unification.rs`** — `UnionFind` with path compression and a `trail` of `TrailEntry { var, old_binding }`. `resolve` takes `&mut self` because compression mutates bindings and pushes trail entries. Backtracking restores state with `undo_trail(target_len)`.
- **`choice_point.rs`** — a `ChoicePoint` snapshots pc, registers, substitution, control stack, environment stack, remaining `alternative_clauses` (tried in source order), the `uf_trail_len` to roll back to, and `call_level` (control-stack depth). `Call` only creates a choice point when a predicate has more than one clause. `Cut` is implemented as `choice_stack.retain(|cp| cp.call_level < control_stack.len())`.
- **`error_handling.rs`** — `MachineError::is_failure()` partitions errors into logical failures (which `run()` turns into backtracking when a choice point exists) and hard errors (which abort).
- **`instruction_parser.rs`** — hand-written line-oriented parser for `.lam` files: one instruction per line, `;` and `#` comments, `R<n>` register syntax.
- **`arithmetic.rs`** — `Expression` tree plus its own recursive-descent tokenizer/parser (`parse_expression`) with standard precedence; `Expression::Var(idx)` refers to a *register index*, not a variable id.
- **`lambda.rs`** — `free_vars`, capture-avoiding `substitute`, single-step `beta_reduce` over `Term`. Standalone utilities; no instruction currently drives them.
- **`term.rs`** — `Term` covers more than the machine implements: `Const`, `Var`, `Compound`, `Str` are live; `Lambda`, `App`, `Prob`, `Constraint`, `Modal`, `Temporal`, `HigherOrder` are forward-looking variants that `lambda.rs` and exhaustive matches must still handle.

### `src/prolog/` — the Prolog frontend

`parser.rs` is a hand-rolled tokenizer + recursive-descent parser (no pest grammar file exists despite the `pest` dependency). It strips `%` comments, joins lines, requires a trailing period, splits on top-level periods, then token-parses each clause. Supports facts, rules, `?-` directives, nested compounds, lists (`[H|T]`), quoted atoms, negative integers, and operators with precedence (`is`/`=`/comparisons below `+ -` below `* / mod`). It produces `ast.rs` types (`Term`, `Clause::Fact`/`Rule`/`Directive`, `Query`).

`compiler.rs` (`compile_prolog`) emits one instruction block per clause and returns `(Vec<Instruction>, predicate_table)`. The compilation model (documented in the module header):

- Arguments pass positionally in registers: call sites PUT (`PutStr`/`PutConst`/`PutVar`, or `PutTerm` for structured terms), clause heads GET (`GetStr`/`GetConst`/`GetVar`/`GetTerm`), so calls genuinely unify with heads. Lists desugar to `'.'/2` chains ending in the atom `[]`.
- Clause variables compile to clause-relative *offsets*; every clause starts with `EnterClause { nvars }`, which allocates fresh runtime ids per activation (this is what makes recursion sound). `Proceed`/`TailCall` restore the caller's base.
- User predicates are keyed `name/arity` in the predicate table; builtin names (`core::is_builtin_name`) stay unmangled. `X = Y`, `X is E`, and comparisons are ordinary compound goals feeding builtins via R0/R1.
- `true` compiles to nothing, `fail`/`false` to `Fail`, `!` to `Cut`.
- `?-` directives compile into the entry block in source order; each prints its bindings (`X = value`) or `true`. Without directives, `main/0` (if defined) is the entry. A failed goal prints `false.` and exits nonzero.
- The emitted program is self-contained: a preamble of `AssertClause` instructions registers the predicate table at runtime, then the entry code and `Halt`. A compiled `.lam` file therefore runs on a fresh machine, and `main.rs` does not need to inject the table.

`Machine::new` sizes the register file to cover every register the program references (`max_register_used`), so the base count passed in is only a floor.

### Tests

Everything lives in `tests/` as integration tests against the public library API (there are no `#[cfg(test)]` modules in `src/`), one file per concern, named `test_<area>.rs`. `test_main.rs` and `test_prolog_interpreter.rs` drive the `lamc` binary end-to-end via `assert_cmd` + `tempfile`; `test_properties.rs` uses `quickcheck`. Tests typically build a `Machine::new(n, vec![...])` by hand and assert on `machine.registers` / `machine.uf.bindings`.
