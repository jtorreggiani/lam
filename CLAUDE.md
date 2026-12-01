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
./bin/benchmark                   # N-Queens head-to-head vs SWI-Prolog (benches/prolog/queens.pl)
./bin/coverage                    # tarpaulin HTML + lcov into coverage/, then regenerate coverage.svg
```

Running programs:

```bash
./bin/examples                                 # run all examples/*.pl (./bin/examples factorial for one)
cargo run -- examples/hello_world.lam          # parse and execute LAM instructions
cargo run -- examples/hello_world.pl --execute # compile Prolog and execute in-process
cargo run -- examples/hello_world.pl           # compile only -> writes examples/hello_world.lam
RUST_LOG=debug cargo run -- <file>             # env_logger tracing (debug! calls in core/unification)
```

CI (`.github/workflows/ci.yml`) only runs `cargo build` and `cargo test`; the coverage/badge steps are commented out. The badge is regenerated locally via `./bin/coverage` (requires `npm install`).

## Architecture

Two layers, with a one-way dependency: `src/prolog/` (surface language) compiles down to `src/machine/` (execution engines — plural):

**Two engines.** `machine/heap.rs` is the fast, WAM-style tagged-word heap engine: it translates the compiler's fused instruction tier 1:1 into integer-indexed ops at load (atoms/predicates interned to ids, arithmetic precompiled, head patterns and call arguments flattened into WAM-style micro-op streams (`HOp`) with hidden slots for nested compounds, clause index tags precomputed as u64 keys), stores terms as 8-byte cells on a flat heap, trails bare addresses (only below the newest choice point's heap boundary), and **truncates the heap on backtracking**. `main.rs` runs compiled `.pl` programs there, falling back to the legacy machine when `HeapMachine::try_new` meets an instruction outside the fused tier. The legacy boxed-`Term` machine (`core.rs` et al.) is the reference semantics, the public API, and the `.lam`-file interpreter; the e2e tests in `test_prolog_semantics.rs` exercise the heap engine through the binary, while the unit suites pin the legacy engine. The engine includes a Cheney-style copying GC (triggered at call boundaries past `gc_threshold`) that works with live choice points: activation variable blocks + saved cp state are roots, the trail is compacted with cp anchors adjusted, and all heap anchors rebase to the post-GC top. Known limits: 61-bit integer wraparound; the frame/arg/trail bank model and GC invariants are documented in its header. `LAM_GC_DEBUG=1` traces collections.

### `src/machine/` — the abstract machine

- **`core.rs`** — the `Machine` struct (registers, code, pc, stacks, `uf` binding store, caches), load-time analysis (register/var scans, functor interning, arithmetic compilation), the trailed-mutation helpers + `Change` trail, the three unifiers, choice-point pool, and the hot `step()`/`run()` loop. Its module header carries the architecture map — start there.
- **`dispatch.rs`** — everything computed once so `step()` does less: `ClauseTag` first-argument indexing (`PredEntry`), per-call-site resolution cache (`CallSlot`/`call_gen`), and load-time compiled arithmetic (`CExpr`/`ArithSlot`). Re-exported through `core` for path compatibility.
- **`builtins.rs`** — built-in predicates (`write`, `nl`, `halt`, `=`, `is`, comparisons, debug printers) and `format_prolog_term`. Builtins read the argument registers; the compiler emits dedicated instructions for arithmetic, so the `is`/comparison builtins serve hand-written code and the API.
- **`instruction.rs`** — the `Instruction` enum and its `Display` impl (the textual `.lam` form). `Instruction::execute` is a pure dispatch table onto `Machine::execute_*` methods.
- **`execution.rs`** — all `execute_*` methods as an `impl Machine` block. Adding an instruction means touching four places: the enum variant, its `Display` arm, the `execute` dispatch arm, the `execute_*` body, plus a mnemonic arm in `instruction_parser.rs` and a section in `SPECIFICATION.md`.
- **`unification.rs`** — `BindingStore` (alias `UnionFind` kept for compatibility): flat-`Vec` bindings indexed by variable id, sparse Fx map past `DENSE_LIMIT`. `resolve_ref` chases chains by reference without cloning or compressing; only `bind`/`bind_owned` touch the trail (8-byte entries; rebind old-values in a rare-path side log). Backtracking restores with `undo_trail(target_len)`.
- **`choice_point.rs` + `Change` (core.rs)** — *trail-based backtracking, nothing is snapshotted.* Every reversible mutation goes through trailed helpers (`set_register`, `push_frame`/`pop_frame`, `push_env`/`pop_env`, `leave_clause`) that record a `Change` on `machine.change_trail` while a choice point exists. A `ChoicePoint` is just `{alternatives: Rc<Vec<usize>>, next_alternative, trail_len, uf_trail_len, call_level}`; `execute_fail` rewinds both trails to those positions. Trails are cleared whenever the choice stack empties. `Call` shares the predicate's `Rc` clause list and only creates a choice point when there is more than one clause. `Cut` is `choice_stack.retain(|cp| cp.call_level < control_stack.len())`.
- **Performance invariants**: failure-path errors (`UnificationFailed`, `ComparisonFailed`) carry empty strings — never `format!` on a path that backtracking consumes. `step()` dispatches on `&self.code[pc]` with per-arm field copies (no per-step `Instruction` clone). Hot tables use `FxHashMap`. `Term::Compound(Rc<str>, Rc<[Term]>)` / `Str(Rc<str>)` make term clones O(1) per node — terms are immutable once built, which is what makes the sharing safe; construct with `Term::compound("f", vec![…])` / `Term::str("s")` or `.into()` the fields. `lamc` links mimalloc; the release profile uses fat LTO, `codegen-units = 1`, and `panic = "abort"`. `Term` must stay ≤ 40 bytes (its size taxes every register write/binding/trail entry — `tests/test_term_size.rs` guards this; reserved variants use `Rc`/`Box` fields precisely to stay under the `Compound` ceiling).
- **Speed machinery** (all in core.rs/execution.rs): first-argument clause indexing (`ClauseTag` per clause in `PredEntry`, computed at `register_predicate` from head code; determinate calls create no choice point); fused superinstructions `ClauseHead`/`CallArgs`/`TailCallArgs` (the compiler's primary output; `TailCallArgs` is last-call optimization — constant-stack recursion — emitted only for cut-free in-program targets); `Compare`/`IsTerm` arithmetic instructions with load-time compiled `CExpr` forms in `arith_cache` (pc-indexed); a pc-indexed `call_cache` (invalidated via `call_gen`, bumped by assert/retract); `unify_pattern` unifies instruction-embedded patterns against runtime terms without materializing renamed copies; choice points are pooled (`cp_pool`) and snapshot registers (arity-width), control stack, and var-base stack shallowly while the uf/env trails handle the rest; functors are interned at `Machine::new` so `Rc::ptr_eq` fast paths hit.
- **Adding an instruction now also means updating**: `max_register_used`, `max_var_used`, `intern_code_terms`, possibly `head_tag`/`arith_cache`/`call_cache` construction, the `step()` arm, `Instruction::execute`, Display + parser, and the round-trip test.
- **Known gap**: list/structure-heavy workloads (nrev) run ~7x slower than SWI — binding slots are never reclaimed (no GC), so long deterministic runs grow the binding store unboundedly. The fix is a tagged-word heap with deterministic truncation/GC.
- **`error_handling.rs`** — `MachineError::is_failure()` partitions errors into logical failures (which `run()` turns into backtracking when a choice point exists) and hard errors (which abort).
- **`instruction_parser.rs`** — hand-written line-oriented parser for `.lam` files: one instruction per line, `;` and `#` comments, `R<n>` register syntax.
- **`arithmetic.rs`** — `Expression` tree plus its own recursive-descent tokenizer/parser (`parse_expression`) with standard precedence; `Expression::Var(idx)` refers to a *register index*, not a variable id.
- **`lambda.rs`** — `free_vars`, capture-avoiding `substitute`, single-step `beta_reduce` over `Term`. Standalone utilities; no instruction currently drives them.
- **`term.rs`** — `Term` covers more than the machine implements: `Const`, `Var`, `Compound`, `Str` are live (compounds/strings are `Rc`-shared); `Lambda`, `App`, `Prob`, `Constraint`, `Modal`, `Temporal`, `HigherOrder` are forward-looking variants that `lambda.rs` and exhaustive matches must still handle.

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
