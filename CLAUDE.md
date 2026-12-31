# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Read [AGENTS.md](AGENTS.md) before editing. For optimization work follow [the project skill](.agents/skills/lam-performance/SKILL.md) and [measurement protocol](docs/PERFORMANCE.md). Benchmark or algorithm recognition, skipped work and weakened tests are prohibited.

## Project

LAM (Logic Abstract Machine) — a register-based abstract machine for logic programming in Rust, modeled loosely on the WAM. It ships a library (`lam`) plus a `lamc` binary that can either run `.lam` instruction files, compile/execute `.pl` Prolog files, evaluate positive Datalog in `.dl` files, or compile/execute `.pln` prolang (controlled-English) files. Work in progress; the Prolog frontend and the `.lam` instruction parser are both incomplete.

`SPECIFICATION.md` is the normative reference for instruction semantics and machine invariants — keep it in sync when adding or changing an `Instruction` variant.

## Commands

```bash
cargo build                       # debug build
cargo build --release
cargo test --workspace            # all tests (integration tests under tests/)
cargo test --test test_cut        # one test file
cargo test test_cut_basic         # one test by name substring
cargo bench                       # criterion benches (benches/machine_bench.rs)
./bin/benchmark                   # paired suite vs available SWI-Prolog and Scryer
candidate="$(./bin/build-profiled)"  # optional native build with independent training
./bin/benchmark 7 --candidate "$candidate" --baseline "$baseline" --gate
./bin/coverage                    # tarpaulin HTML + lcov into coverage/, then regenerate coverage.svg
```

Running programs:

```bash
./bin/examples                                 # run all languages/prolog/examples/*.pl (./bin/examples factorial for one)
cargo run -- examples/hello_world.lam          # parse and execute LAM instructions
cargo run -- languages/prolog/examples/hello_world.pl --execute # compile Prolog and execute in-process
cargo run -- languages/prolog/examples/hello_world.pl           # compile only -> writes hello_world.lam next to the source
cargo run -- languages/prolang/examples/solar.pln --execute     # controlled-English program, English answers
RUST_LOG=debug cargo run -- <file>             # env_logger tracing (debug! calls in core/unification)
```

[CI](.github/workflows/ci.yml) builds LAM, runs the debug suite, checks heap, numeric and ISO regressions in release mode, and collects conformance evidence. Hardware-dependent performance ratios are local measurements.

## Architecture

The Prolog frontend compiles to LAM instructions. Its `Host` implementation owns language state. Test LAM independently with `cargo test --no-default-features`.

**One loader and driver.** Both source-compiled and serialized instructions enter `Program::load`. The shared compiler streams a planned module through `InstructionSource`. Keep its instruction order, length and addresses identical to the serialized image. The driver and iterative general unifier are shared. Eligible code lowers to tagged operations. General instructions retain boxed terms. Storage, indexing and rollback still differ by representation. Keep engine selection out of the CLI and check semantic parity. See `heap/index.rs` and `heap/allocate.rs` for tagged optimizations. Use `LAM_GC_DEBUG=1` for collection diagnostics.

Both frontends use `lam-ir`, `lam-optimizer` and `lam-compiler`.
Datalog owns its fixed point in `languages/datalog`. Restrict join reordering
to pure ground sets. Follow the architecture rules in AGENTS.md and run
`cargo test -p lam-core` for machine-only tests.

### `languages/prolang/` — controlled-English frontend (v0)

Prolang programs are controlled-English sentences with no statement
labels — the opening tokens decide the statement type. `A pump is a kind
of machine.` and `A body can orbit a body.` build a typed lexicon (kinds
under a `thing` root, binary relations with signatures); `The Earth is a
planet.` declares a capitalized name with its one defining kind; a name
followed by a verb states a fact; `If …, then …` states a rule (derived
kind membership comes only from rules, never asserted); `Does/Is/What …?`
questions compile to queries whose answers print as English sentences. Non-entailment answers "I do not have that information." —
never "No" (non-entailment is not falsity). The crate splits along the
multilingual seam: `ast.rs`/`lexicon.rs` are language-neutral, `surface.rs`
is the verbalization contract, `en/` implements parse + verbalize for
English (future surfaces: `es/`, ...). `compiler.rs` lowers to the Prolog
AST via `lam_prolog::compiler::compile_ast`/`load_ast` (answers are
pre-verbalized at compile time into `prolang_answer_N/0` predicates;
declared-but-empty predicates get failing clauses so queries fail into
the refusal instead of raising existence errors). A compiled `.pln` is a
self-contained `.lam`. Type checking happens during parsing: a program
that parses is well-typed. End-to-end tests: `tests/test_prolang.rs`.

### `crates/lam-core/src/machine/` — the abstract machine

- **`core.rs`** — the `Vm<H>` struct (registers, code, pc, stacks, `uf` binding store, caches), load-time analysis (register/var scans, functor interning, arithmetic compilation), the trailed-mutation helpers + `Change` trail, choice-point pool, and the hot `step()`/`run()` loop. Its module header carries the architecture map — start there.
- **`dispatch.rs`** — everything computed once so `step()` does less: `ClauseTag` first-argument indexing (`PredEntry`), per-call-site resolution cache (`CallSlot`/`call_gen`), and load-time compiled arithmetic (`CExpr`/`ArithSlot`). Re-exported through `core` for path compatibility.
- **`builtins.rs`** — built-in predicates (`write`, `nl`, `halt`, `=`, `is`, comparisons, debug printers). Prolog term formatting lives in `languages/prolog/src/term_io.rs`. Builtins read the argument registers; the compiler emits dedicated instructions for arithmetic, so the `is`/comparison builtins serve hand-written code and the API.
- **`instruction.rs`** — the `Instruction` enum and its `Display` impl (the textual `.lam` form). `Instruction::execute` is a pure dispatch table onto `Machine::execute_*` methods.
- **`execution.rs`** — all `execute_*` methods as an `impl<H: Host> Vm<H>` block. Adding an instruction means touching four places: the enum variant, its `Display` arm, the `execute` dispatch arm, the `execute_*` body, plus a mnemonic arm in `instruction_parser.rs` and a section in `SPECIFICATION.md`.
- **`unification.rs`** — `BindingStore` (alias `UnionFind` kept for compatibility): flat-`Vec` bindings indexed by variable id, sparse Fx map past `DENSE_LIMIT`. `resolve_ref` chases chains by reference without cloning or compressing; only `bind`/`bind_owned` touch the trail (8-byte entries; rebind old-values in a rare-path side log). Backtracking restores with `undo_trail(target_len)`.
- **`choice_point.rs` + `Change` (core.rs)** — register and control snapshots, optional host retry data and trail positions. Rewind restores bindings, environments and continuations. The tagged layout retains live frames and saves argument cells.
- **Performance invariants**: failure-path errors (`UnificationFailed`, `ComparisonFailed`) carry empty strings — never `format!` on a path that backtracking consumes. `step()` dispatches on `&self.code[pc]` with per-arm field copies (no per-step `Instruction` clone). Hot tables use `FxHashMap`. `Term::Compound(Rc<str>, Rc<[Term]>)` / `Str(Rc<str>)` make term clones O(1) per node — terms are immutable once built, which is what makes the sharing safe; construct with `Term::compound("f", vec![…])` / `Term::str("s")` or `.into()` the fields. `lamc` links mimalloc; the release profile uses fat LTO, `codegen-units = 1`, and `panic = "abort"`. `Term` must stay ≤ 40 bytes (its size taxes every register write/binding/trail entry — `tests/test_term_size.rs` guards this; reserved variants use `Rc`/`Box` fields precisely to stay under the `Compound` ceiling).
- **Speed machinery** (all in core.rs/execution.rs): first-argument clause indexing (`ClauseTag` per clause in `PredEntry`, computed at `register_predicate` from head code; determinate calls create no choice point); fused superinstructions `ClauseHead`/`CallArgs`/`TailCallArgs` (the compiler's primary output; `TailCallArgs` is last-call optimization — constant-stack recursion — emitted only for cut-free in-program targets); `Compare`/`IsTerm` arithmetic instructions with load-time compiled `CExpr` forms in `arith_cache` (pc-indexed); a pc-indexed `call_cache` (invalidated via `call_gen`, bumped by assert/retract); `unify_pattern` unifies instruction-embedded patterns against runtime terms without materializing renamed copies; choice points are pooled (`cp_pool`) and snapshot registers (arity-width), control stack, and var-base stack shallowly while the uf/env trails handle the rest; functors are interned at `Machine::new` so `Rc::ptr_eq` fast paths hit.
- **Adding an instruction now also means updating**: `max_register_used`, `max_var_used`, `intern_code_terms`, possibly `head_tag`/`arith_cache`/`call_cache` construction, the `step()` arm, `Instruction::execute`, Display + parser, and the round-trip test.
- **`error_handling.rs`** — `MachineError::is_failure()` partitions errors into logical failures (which `run()` turns into backtracking when a choice point exists) and hard errors (which abort).
- **`instruction_parser.rs`** — hand-written line-oriented parser for `.lam` files: one instruction per line, `;` and `#` comments, `R<n>` register syntax.
- **`arithmetic.rs`** — `Expression` tree plus its own recursive-descent tokenizer/parser (`parse_expression`) with standard precedence; `Expression::Var(idx)` refers to a *register index*, not a variable id.
- **`lambda.rs`** — `free_vars`, capture-avoiding `substitute`, single-step `beta_reduce` over `Term`. Standalone utilities; no instruction currently drives them.
- **`term.rs`** — `Term` covers more than the machine implements: `Const`, `Var`, `Compound`, `Str` are live (compounds/strings are `Rc`-shared); `Lambda`, `App`, `Prob`, `Constraint`, `Modal`, `Temporal`, `HigherOrder` are forward-looking variants that `lambda.rs` and exhaustive matches must still handle.

### `languages/prolog/src/` — the Prolog frontend

`parser.rs` is a hand-rolled tokenizer + recursive-descent parser (no pest grammar file exists despite the `pest` dependency). It strips `%` comments, joins lines, requires a trailing period, splits on top-level periods, then token-parses each clause. Supports facts, rules, `?-` directives, nested compounds, lists (`[H|T]`), quoted atoms, negative integers, and operators with precedence (`is`/`=`/comparisons below `+ -` below `* / mod`). It produces `ast.rs` types (`Term`, `Clause::Fact`/`Rule`/`Directive`, `Query`).

`compiler.rs` (`compile_prolog`) emits one instruction block per clause and returns `(Vec<Instruction>, predicate_table)`. The compilation model (documented in the module header):

- Arguments pass positionally in registers. Fused `ClauseHead`, `CallArgs` and `TailCallArgs` use clause-relative variable offsets. Lists use `.`/2 and `[]`.
- Predicates use name and arity keys. Builtins stay unmangled. Arithmetic uses `IsTerm` and `Compare`.
- `true` compiles to nothing, `fail`/`false` to `Fail`, `!` to `Cut`.
- `?-` directives compile into the entry block in source order; each prints its bindings (`X = value`) or `true`. Without directives, `main/0` (if defined) is the entry. A failed goal prints `false.` and exits nonzero.
- The emitted program is self-contained: a preamble of `AssertClause` instructions registers the predicate table at runtime, then the entry code and `Halt`. A compiled `.lam` file therefore runs on a fresh machine, and `main.rs` does not need to inject the table.

`Machine::new` sizes the register file to cover every register the program references (`max_register_used`), so the base count passed in is only a floor.

### Tests

Integration tests live in `tests/`. Internal allocator and forced-collection tests live alongside the heap implementation. `test_main.rs` and `test_prolog_interpreter.rs` drive the `lamc` binary end-to-end via `assert_cmd` + `tempfile`; `test_properties.rs` uses `quickcheck`. Tests typically build a `Machine::new(n, vec![...])` by hand and assert on `machine.registers` / `machine.uf.bindings`.
