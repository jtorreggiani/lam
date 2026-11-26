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
- **`choice_point.rs`** — a `ChoicePoint` snapshots pc, registers, substitution, control stack, remaining `alternative_clauses`, the `uf_trail_len` to roll back to, and `call_level` (control-stack depth). `Cut` is implemented as `choice_stack.retain(|cp| cp.call_level < control_stack.len())`.
- **`instruction_parser.rs`** — hand-written line-oriented parser for `.lam` files: one instruction per line, `;` and `#` comments, `R<n>` register syntax.
- **`arithmetic.rs`** — `Expression` tree plus its own recursive-descent tokenizer/parser (`parse_expression`) with standard precedence; `Expression::Var(idx)` refers to a *register index*, not a variable id.
- **`lambda.rs`** — `free_vars`, capture-avoiding `substitute`, single-step `beta_reduce` over `Term`. Standalone utilities; no instruction currently drives them.
- **`term.rs`** — `Term` covers more than the machine implements: `Const`, `Var`, `Compound`, `Str` are live; `Lambda`, `App`, `Prob`, `Constraint`, `Modal`, `Temporal`, `HigherOrder` are forward-looking variants that `lambda.rs` and exhaustive matches must still handle.

### `src/prolog/` — the Prolog frontend

`parser.rs` is a hand-rolled parser (no pest grammar file exists despite the `pest` dependency): strips `%`, `//`, and `?-` lines, joins the rest, requires a trailing period, then splits on clause/goal/infix boundaries while tracking paren depth and single quotes. It produces `ast.rs` types (`Term`, `Clause::Fact`/`Clause::Rule`, `Query`).

`compiler.rs` (`compile_prolog`) emits one flat instruction block per clause and returns `(Vec<Instruction>, predicate_table)`. It is deliberately minimal and has hardcoded special cases worth knowing about:

- Arguments go into registers by positional index, with `var_id` set equal to the register index — so distinct variables in different goals can collide.
- `X = Y` compiles to PUTs into R0/R1 plus `Call { "=" }`.
- `write(Var)` compiles to `Move { src: 1, dst: 0 }` on the assumption the value was left in R1 by the preceding goal.

Execution of a compiled `.pl` file starts at pc 0 and falls through the emitted blocks in source order, so a program's entry point is effectively its first clause; `main.rs` injects the returned `predicate_table` into the machine and allocates a fixed 10 registers.

### Tests

Everything lives in `tests/` as integration tests against the public library API (there are no `#[cfg(test)]` modules in `src/`), one file per concern, named `test_<area>.rs`. `test_main.rs` and `test_prolog_interpreter.rs` drive the `lamc` binary end-to-end via `assert_cmd` + `tempfile`; `test_properties.rs` uses `quickcheck`. Tests typically build a `Machine::new(n, vec![...])` by hand and assert on `machine.registers` / `machine.uf.bindings`.
