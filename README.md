# Logic Abstract Machine (LAM)

[![CI](https://github.com/jtorreggiani/lam/actions/workflows/ci.yml/badge.svg)](https://github.com/jtorreggiani/lam/actions) ![Coverage](./coverage/coverage.svg)
[![BSD 3-Clause License](https://img.shields.io/badge/License-BSD-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-stable-blue.svg)](https://www.rust-lang.org/)

> **A modern abstract machine for logic programming and automated reasoning in AI systems.**

LAM is a register-based abstract machine for logic programming written in
Rust, modeled loosely on the Warren Abstract Machine. It ships a library
(`lam`) plus a `lamc` binary that runs `.lam` instruction files or compiles
and executes programs in the bundled language frontends. The machine supports
iterative unification with trailed backtracking, first-argument clause
indexing, arithmetic evaluation, lambda calculus utilities, and dynamic
clause management. [SPECIFICATION.md](SPECIFICATION.md) is the normative
reference for instruction semantics and machine invariants.

⚠️ **Note:** This project is a work in progress and is not yet production-ready. Contributions, feedback, and ideas are welcome!

## Languages

The default build includes all three frontends.

- **[Prolog](languages/prolog/README.md)** compiles `.pl` files to LAM instructions.
  It targets the ISO core. The [conformance inventory](docs/ISO_CONFORMANCE.md)
  tracks remaining gaps. Optional features include
  networking and an interactive [coding agent](languages/prolog/examples/agent/README.md).
- **[Datalog](languages/datalog/README.md)** evaluates positive Datalog in
  `.dl` files using semi-naive fixed-point evaluation. It also supports embedding.
- **[Prolang](languages/prolang/README.md)** combines controlled English,
  typed relations, recursive rules and numeric formulas. A `.pln` program
  can answer questions in English or list matching values with `Find`.
  See the [Prolang specification](languages/prolang/SPECIFICATION.md).

## Building

Requires stable [Rust](https://www.rust-lang.org/tools/install).

```bash
git clone https://github.com/jtorreggiani/lam.git
cd lam
cargo build            # debug
cargo build --release  # optimized
```

## Usage

```bash
cargo run -- examples/hello_world.lam                            # run LAM instructions
cargo run -- languages/prolog/examples/factorial.pl --execute    # compile Prolog and run
cargo run -- languages/prolang/examples/solar.pln --execute      # controlled English
cargo run -- examples/reachability.dl                            # Datalog
```

| Input | Without a flag | With `--check` |
| --- | --- | --- |
| `.pl`, `.pln` | Write or replace the sibling `.lam` file | Compile without running or writing a file |
| `.dl` | Evaluate the database and print query answers | Check syntax and rule safety without evaluating |
| `.lam` | Load and run the instructions | Unsupported |

Use `--execute` or `-x` to run Prolog or Prolang directly. The `.lam`
instruction parser is still in development and may not parse all instructions.

To build and test the machine independently of the language frontends:

```sh
cargo build --no-default-features
cargo run --no-default-features -- examples/hello_world.lam
cargo test --no-default-features
```

## Architecture

Both source-compiled and serialized instructions enter `Program::load`
([program.rs](crates/lam-core/src/machine/program.rs)); a shared
[driver](crates/lam-core/src/machine/driver.rs) handles progress, failure and
retry, and a [host interface](crates/lam-core/src/machine/host.rs) lets a
language supply services (embedders can use `Vm<()>` for bare instructions).
Eligible code lowers to tagged 64-bit heap cells with a copying collector and
clause indexing ([heap.rs](crates/lam-core/src/machine/heap.rs)); general
instructions retain boxed terms and support host callbacks. A shared iterative
[unifier](crates/lam-core/src/machine/unification.rs) records trailed bindings
that backtracking unwinds. Set `LAM_GC_DEBUG=1` for collection diagnostics.

| Location | Responsibility |
| --- | --- |
| `src` | CLI and compatibility exports |
| `crates/lam-core` | Instructions, loader, execution, host interface, storage and retry |
| `crates/lam-ir` | Shared clauses, calls, instruction blocks and entry goals |
| `crates/lam-optimizer` | Tail-call eligibility and mode analysis for set joins |
| `crates/lam-compiler` | Registration, code layout, address assignment and call emission |
| `crates/lam-runtime` | Optional delta tables, answer scheduling and finite-domain propagation |
| `languages/prolog` | Prolog syntax, compiler, host, database and language services |
| `languages/datalog` | Datalog parser, set semantics and semi-naive evaluation |
| `languages/prolang` | Controlled-English parser, lexicon and verbalization |
| `tests`, `bin`, `conformance` | Integration tests, comparison tools and Prolog audit records |

### Embedding

Use `lam_core::machine::Program::<()>::load(code).answers(width)` to iterate
ground scalar projections from consecutive output registers — see
[the cursor tests](crates/lam-core/tests/continuation.rs). The independent
`lam-runtime` crate provides round-robin answer iteration,
[incremental positive tables](crates/lam-runtime/src/tables.rs) and
[finite-domain search](crates/lam-runtime/src/domains.rs) — see the
[runtime examples](crates/lam-runtime/tests/services.rs).

## Benchmarks

Follow the [performance protocol](docs/PERFORMANCE.md) and
[contributor rules](AGENTS.md). Benchmark recognition, algorithm substitution
and skipping observable work invalidate a result.

```bash
./bin/benchmark                      # paired suite vs available SWI-Prolog and Scryer
./bin/benchmark --suite classics     # 12 portable classic programs
./bin/benchmark --filter quicksort   # one program
cargo bench --bench machine_bench    # Criterion, in-process Rust timings
```

The [benchmark harness](bin/benchmark) defines the workloads and repetition
counts for the [Prolog programs](benches/prolog/). It verifies results before
timing and reports the median paired
difference per repetition with its MAD; a LAM/SWI ratio below 1 means LAM
took less time. For [profile-guided builds](docs/PERFORMANCE.md#profile-guided-builds),
use `./bin/build-profiled` and pass its output path to `--candidate`. These
small programs measure specific execution paths and do not predict
performance on arbitrary Prolog programs.

## Testing & Coverage

```bash
cargo test --workspace
```

Integration tests live in `tests/`, including reproducible differential
numeric fuzz tests (`tests/test_numeric_properties.rs`) that compare
instruction forms against an independent model. For a longer run:

```bash
LAM_FUZZ_SEED=42 LAM_FUZZ_CASES=100000 cargo test --release --test test_numeric_properties
```

These are bounded property-based tests, not formal verification or
coverage-guided fuzzing. For a coverage report, run `./bin/coverage`
(tarpaulin HTML + lcov into `coverage/`).

## Roadmap

- Implement the remaining ISO core milestones in [the conformance inventory](docs/ISO_CONFORMANCE.md).
- Measure shared operations and verify gains across unrelated logic programs.
- Release a stable version with a basic Prolog interpreter.
- Long term: probabilistic logic, constraint logic programming, higher-order
  reasoning, and integration with modern AI frameworks.

## Contributing

Contributions are welcome! Fork the repository, include tests with new
features and fixes, update documentation, and open a pull request. For major
changes, please open an issue first. See [AGENTS.md](AGENTS.md) for
contributor rules.

## License

This project is licensed under the BSD 3-Clause License. See the [LICENSE](LICENSE) file for details.

## Acknowledgments

LAM draws inspiration from seminal works such as the Warren Abstract Machine (WAM) and leverages modern programming paradigms to serve the evolving needs of AI and logic programming. Special thanks to the Rust community for their excellent tools and libraries that made this project possible.
