# Logic Abstract Machine (LAM)

[![CI](https://github.com/jtorreggiani/lam/actions/workflows/ci.yml/badge.svg)](https://github.com/jtorreggiani/lam/actions) ![Coverage](./coverage/coverage.svg)
[![License: BDS](https://img.shields.io/badge/License-BSD-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-stable-blue.svg)](https://www.rust-lang.org/)


> **A modern abstract machine for logic programming and automated reasoning in AI systems.**

LAM aims to be a high-performance abstract machine written in Rust that serves as the core for next-generation logic programming languages. Designed from the ground up with AI-intensive applications in mind, LAM supports unification, backtracking, arithmetic evaluation, lambda calculus, and dynamic clause management. Its architecture enables efficient automated reasoning—making it ideal for research, production AI systems, and advanced knowledge representation.

⚠️ **Note:** This project is a work in progress and is not yet production-ready. Contributions, feedback, and ideas are welcome!

---

## Table of Contents

- [Introduction](#introduction)
- [Key Features](#key-features)
- [Architecture Overview](#architecture-overview)
  - [Core Machine](#core-machine)
  - [Unification & Backtracking](#unification--backtracking)
  - [Arithmetic & Lambda Calculus](#arithmetic--lambda-calculus)
  - [Dynamic Clause Management](#dynamic-clause-management)
- [Installation & Build Instructions](#installation--build-instructions)
- [Usage](#usage)
  - [Running LAM Programs](#running-lam-programs)
  - [Interactive Debugging & Logging](#interactive-debugging--logging)
- [Project Structure](#project-structure)
- [Testing & Coverage](#testing--coverage)
- [Roadmap & Future Improvements](#roadmap--future-improvements)
- [Contributing](#contributing)
- [License](#license)
- [Acknowledgments](#acknowledgments)

---

## Introduction

The **Logic Abstract Machine (LAM)** aims to be comprehensive execution engine for logic programming languages. At its heart, LAM supports:

- **Automated Reasoning:** Unification using a union–find algorithm with trailing for backtracking, ensuring efficient variable binding and rollback.
- **Arithmetic Evaluation:** A robust parser and evaluator for arithmetic expressions with proper operator precedence.
- **Lambda Calculus:** First-class support for lambda abstraction, beta reduction, and capture–avoiding substitution, paving the way for higher–order reasoning.
- **Dynamic Clause Management:** Runtime assertion and retraction of clauses with indexing for fast clause lookup.

LAM right now is a research tool but seeks to become a foundation for developing new logic programming languages that can serve as the backbone of modern AI systems. Its design emphasizes modularity, performance, and extensibility, to be well suited for both academic exploration and industrial-scale reasoning tasks.

---

## Key Features

- **Efficient Unification & Backtracking:**  
  Both engines trail reversible bindings. The tagged heap also reclaims younger cells when backtracking.
  
- **Advanced Arithmetic Evaluation:**  
  Parses and evaluates complex arithmetic expressions (supporting `+`, `-`, `*`, `/`, and parentheses) with guaranteed correct precedence.
  
- **Native Lambda Calculus Support:**  
  Implements lambda abstractions, beta reductions, and capture–avoiding substitution to enable higher–order logic and functional reasoning.
  
- **Dynamic Clause Management:**  
  Supports runtime assertion and retraction of clauses with indexing for rapid clause retrieval.
  
- **Modular and Extensible Design:**  
  Written in Rust for memory safety and concurrency, LAM’s modular architecture allows seamless integration with other AI components.
  
- **Comprehensive Testing & Documentation:**  
  Unit, integration, and differential property tests, plus a specification of machine semantics and an explicit ISO conformance inventory.

---

## Architecture Overview

### Core Machine

At its core, LAM is a register-based abstract machine that maintains:

- **Registers:** A fixed-size vector for storing partial terms (constants, variables, compounds, etc.).
- **Control & Environment Stacks:** For managing predicate calls, return addresses, and local variable bindings.
- **Choice Points:** For backtracking, each capturing a complete snapshot of the machine state (registers, substitutions, union–find trail, etc.).
- **Predicate & Index Tables:** For fast clause lookup and dynamic clause management.

### Unification & Backtracking

LAM’s unification engine is built upon a union–find structure enhanced with:
  
- **Path Compression:** Minimizes lookup times during repeated unifications.
- **Trailing Mechanism:** Records state changes to support efficient rollback during backtracking.
- **Choice Point Management:** Enables robust backtracking when unification fails, ensuring automated reasoning even in complex logic scenarios.

### Arithmetic & Lambda Calculus

- **Arithmetic Module:**  
  Supports parsing and evaluating expressions with standard arithmetic operators, handling operator precedence and parentheses seamlessly.
  
- **Lambda Calculus Support:**  
  Facilitates lambda abstractions, applications, and beta reductions, complete with capture–avoiding substitution. This module empowers LAM to handle higher–order logic programming.

### Prolog conformance and numeric semantics

The example Prolog frontend targets **ISO/IEC 13211-1:1995 with all three
corrigenda**, but is **not yet ISO compliant**. See the
[implementation inventory and milestones](docs/ISO_CONFORMANCE.md) for
verified behavior, remaining requirements, and the boundary between the
Prolog frontend and reusable LAM capabilities.

Control support includes conjunction, disjunction, if-then-else, negation,
repeat, variable goals, and `call/1-8`. `catch/3` and `throw/1` support binding
rollback and recovery. Meta-call type/instantiation errors are catchable;
legacy arithmetic and other VM errors still need ISO exception conversion.
These control and meta-call instructions currently use the reference engine.

Term arithmetic distinguishes checked signed 61-bit integers from finite
IEEE-754 binary64 floats. Integers range from `-1152921504606846976` to
`1152921504606846975`. Integer intermediates are checked rather than wrapped.

- `/` produces a float (`7 / 2` is `3.5`, `4 / 2` is `2.0`). Existing Prolog
  programs needing truncating integer division must switch to `//`.
- `//` truncates toward zero; `div` rounds down. `mod` has the divisor's sign;
  `rem` has the dividend's sign.
- Numeric comparisons allow mixed types without losing large-integer precision.
  Unification preserves types: `1 =:= 1.0` succeeds, but `1 = 1.0` fails.
- Integer overflow, float overflow/invalid values, zero divisors, and
  unbound arithmetic operands are hard errors. Full ISO exception terms and
  `catch/3` remain to be implemented.
- Float and unsupported heap operations select the reference engine before
  execution. The tagged heap remains available for supported integer code.
- The low-level register `ArithmeticIs` instruction retains its integer-only
  `/` operation. The Prolog compiler uses typed term arithmetic instead.

Direct `.pl` and compiled `.lam` execution share these term-arithmetic rules.
Arbitrary-size integers, rationals, and a complete scientific function set
are not implemented. A runnable example is [iso_numeric.pl](examples/iso_numeric.pl).

### Dynamic Clause Management

- **Runtime Clause Assertion & Retraction:**  
  Clauses can be dynamically added or removed at runtime. This feature enables flexible knowledge bases that can evolve during execution.
  
- **Clause Indexing:**  
  The reference engine handles dynamic updates. The tagged heap builds indexes for static clauses at load time.

---

## Installation & Build Instructions

### Prerequisites

- **Rust & Cargo:** Ensure you have the latest stable version of [Rust](https://www.rust-lang.org/tools/install).

### Building from Source

Clone the repository and build the project:

```bash
git clone https://github.com/jtorreggiani/lam.git
cd lam
cargo build
```

Please fork the repository if you plan to contribute.

For an optimized release build:

```bash
cargo build --release
```

## Usage

To run the bundled example Prolog programs:

```bash
./bin/examples            # run every example in examples/
./bin/examples factorial  # run a single example by name
```

To compile and execute a Prolog file directly:

```bash
cargo run -- examples/factorial.pl --execute
```

To execute a file of LAM instructions:

```bash
cargo run -- examples/hello_world.lam
```

Please note the LAM instruction parser is still in development and may not be able to parse all instructions.

---

## Benchmarks

Follow the [performance protocol](docs/PERFORMANCE.md) and [contributor rules](AGENTS.md).
Optimize common machine operations. Benchmark recognition, algorithm substitution
and skipping observable work invalidate a result.

```bash
./bin/benchmark                      # 5 samples per workload
./bin/benchmark 9 --filter queens    # only the N-Queens workloads
./bin/benchmark --no-scryer          # compare with SWI-Prolog only
./bin/benchmark --baseline /path/to/previous/lamc
cargo bench --bench machine_bench    # Criterion, in-process Rust timings
```

The Python 3 harness builds LAM in release mode and includes SWI-Prolog
and Scryer when `swipl` and `scryer-prolog` are on PATH. Each process
loads the same workload and batch predicates. One process executes the
batch and the other runs a trivial goal. The harness alternates their order,
discards a warm-up pair, and reports the median difference per repetition
in milliseconds alongside the median absolute deviation (MAD). Lower is
better. A LAM/SWI ratio below 1 means LAM took less time. The harness marks
a result noisy if the median batch difference is under 0.5 ms or less than
twice its MAD. These figures exclude most startup and loading time.

Before timing, the harness checks the first 12-Queens answer, verifies
all 352 and 724 distinct legal boards for 9 and 10 queens, and checks the
Fibonacci and reverse results. Every process must finish successfully and
print a completion marker. The reverse workload runs 2,000 iterations on a
30-element list. The counters and lookups each run 30,000 steps per reported
unit. Both lookup tests use 1,000 integer facts and dispatch through the
normal predicate index at runtime. One repeats a single key and the other
exercises every key 30 times.

The graph workload enumerates 1,024 paths through a layered directed graph.
The join queries the same relation in opposite directions and checks the
4,096 answers in source order. Tree reflection constructs a labelled tree
and checks that reflecting twice recovers the original. The harness also
checks the exact result of one reflection on a small tree.

These small programs measure specific execution paths. They do not predict
performance on arbitrary Prolog programs.

### Execution engine

The [heap engine](src/machine/heap.rs) uses tagged 64-bit cells, a binding
trail, interned symbols and a copying collector. Choice points save argument
registers and a link to the current continuation. Suspended frames stay
in an arena until active calls and outstanding alternatives release them.
Set `LAM_GC_DEBUG=1` when running `lamc` directly to trace collections.

For larger predicates, [clause indexing](src/machine/heap/index.rs)
ranks the first eight arguments by estimated candidate count and builds
up to three indexes. Dense integer or atom keys use direct tables. Other
keys use hash tables. Ordinary predicate entry uses the
highest-ranked index with a bound key. Retries merge matching clauses
with variable heads in source order. Small predicates use direct dispatch
or a linear scan.

The [storage allocator](src/machine/heap/allocate.rs) tracks definitions
and uses within straight-line clauses. Values defined and consumed between
calls can use temporary registers. Values that survive calls and retries
retain stable heap locations. Unbound variables that escape through a
constructed term get their own heap cells. The machine builds arguments
before collection so the collector sees escaping values even when their
temporary registers are about to be reused.

When a variable fits in an argument register between its last incoming read
and the next outgoing write, the allocator can avoid a copy. Argument
swaps use scratch storage where needed. The engine can match or construct
both fields of a list cell together. A head followed by a predicate tail
call can prepare the outgoing arguments in the same instruction stream.
When the first argument's tag leaves only one possible clause, the machine
can enter that clause directly. It still checks the complete head. Facts
containing only atoms and integers match a row of tagged values against
the argument registers in order, with the usual binding and rollback rules.
Type tests on variables can read their operands without a call.

The optimizer works on variable lifetimes, term operations and clause keys.
It does not replace whole recursive predicates with algorithm-specific loops.
The [reference machine](src/machine/core.rs) handles
hand-written `.lam` files and programs outside the heap engine's supported
instruction set.

---

## Project Structure

```plaintext
.
├── Cargo.lock
├── Cargo.toml
├── LICENSE
├── README.md
├── SPECIFICATION.md
├── benches
├── bin
├── docs
├── examples
│   └── hello_world.lam
├── package.json
├── src
│   ├── lib.rs
│   ├── machine
│   │   ├── arithmetic.rs
│   │   ├── choice_point.rs
│   │   ├── core.rs
│   │   ├── error_handling.rs
│   │   ├── execution.rs
│   │   ├── frame.rs
│   │   ├── instruction.rs
│   │   ├── instruction_parser.rs
│   │   ├── lambda.rs
│   │   ├── mod.rs
│   │   ├── term.rs
│   │   └── unification.rs
│   └── main.rs
└── tests
```

---

## Testing & Coverage

LAM is rigorously tested with a comprehensive suite that covers:

- **Arithmetic Evaluation**
- **Unification & Backtracking**
- **Lambda Calculus Operations**
- **Dynamic Clause Management**
- **Error Handling and Edge Cases**

Run all tests with:

```bash
cargo test
```

Arithmetic verification includes reproducible differential fuzz tests in
`tests/test_numeric_properties.rs`. They compare both engines (fused and
builtin paths, plus compiled Prolog and serialized instructions) against an
independent mathematical model. Each normal `cargo test` run checks 8,000
small-domain/boundary combinations, 2,000 generated expression trees,
2,000 comparison pairs, and 2,000 parser mutations. CI also runs the numeric
suites in release mode with 10,000 generated cases per property.

For a longer local run, choose a seed and case count:

```bash
LAM_FUZZ_SEED=42 LAM_FUZZ_CASES=100000 cargo test --release --test test_numeric_properties
```

Failures print the seed, case index, and input. Reuse the same seed and a
case count greater than the failing index to reproduce them, then preserve
the counterexample as a regression test. The generator is deterministic
across runs; changing the seed explores a different corpus.

These are bounded property-based fuzz tests, **not formal verification or
coverage-guided fuzzing**. Generated expression depth is at most three;
parser mutations are short and are never executed as arbitrary programs.
The tests do not prove correctness for every input, GC state, recursive
program, or future change. They add no runtime checks or production overhead.

For a test coverage report (using [cargo-tarpaulin](https://github.com/xd009642/tarpaulin)):

```bash
cargo tarpaulin --out Html
```

Then open the generated HTML report in your browser.

---

## Roadmap & Future Improvements

### Short-Term Goals

- Implement the remaining ISO core milestones in [the conformance inventory](docs/ISO_CONFORMANCE.md).

- **Complete the example Prolog frontend:**
  Extend the existing compiler/runtime toward the ISO core target.
- **Benchmark & Profiling:**
  Measure shared operations and verify gains across unrelated logic programs, including open terms and multiple solutions.
- **Release a stable version:**
  Release a stable version of LAM with a basic prolog interpreter.

### Long-Term Vision

- **Language Extensions:**  
  Extend LAM to support probabilistic logic, constraint logic programming, and higher–order reasoning.
- **Integration with AI Systems:**  
  Build libraries and interfaces to seamlessly integrate LAM with modern AI frameworks.
- **Performance Optimizations:**  
  Use Criterion and paired end-to-end measurements to guide improvements. Publish the regressions and the workload scope alongside the gains.

---

## Contributing

Contributions are highly welcome! Please follow these guidelines:

1. **Fork the Repository:** Create your own branch for features or bug fixes.
2. **Write Tests:** Ensure that new features and bug fixes include comprehensive tests.
3. **Documentation:** Update the README and inline documentation as necessary.
4. **Pull Requests:** Open a pull request for review. All contributions must adhere to the existing coding style and include tests.

For major changes, please open an issue first to discuss your ideas.

---

## License

This project is licensed under the BSD 3-Clause License. See the [LICENSE](LICENSE) file for details.

---

## Acknowledgments

LAM draws inspiration from seminal works such as the Warren Abstract Machine (WAM) and leverages modern programming paradigms to serve the evolving needs of AI and logic programming. Special thanks to the Rust community for their excellent tools and libraries that made this project possible.
