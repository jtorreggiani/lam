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

The **Logic Abstract Machine (LAM)** executes instructions for logic programming languages. The bundled frontends are Prolog and positive Datalog. LAM supports:

- **Automated Reasoning:** Iterative term unification with trailing for backtracking, ensuring efficient variable binding and rollback.
- **Arithmetic Evaluation:** A robust parser and evaluator for arithmetic expressions with proper operator precedence.
- **Lambda Calculus:** First-class support for lambda abstraction, beta reduction, and capture–avoiding substitution, paving the way for higher–order reasoning.
- **Dynamic Clause Management:** Runtime assertion and retraction of clauses with indexing for fast clause lookup.

LAM right now is a research tool but seeks to become a foundation for developing new logic programming languages that can serve as the backbone of modern AI systems. Its design emphasizes modularity, performance, and extensibility, to be well suited for both academic exploration and industrial-scale reasoning tasks.

---

## Key Features

- **Efficient Unification & Backtracking:**  
  LAM trails reversible bindings. The tagged heap also reclaims younger cells when backtracking.
  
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

A shared iterative [unifier](crates/lam-core/src/machine/unification.rs) dereferences
variables, records bindings and compares compound arguments using a worklist.
The backing store supplies term access and binding operations. On failure the
driver retries the latest choice point, restoring the saved execution state
and unwinding trailed bindings.

### Arithmetic & Lambda Calculus

- **Arithmetic Module:**  
  Supports parsing and evaluating expressions with standard arithmetic operators, handling operator precedence and parentheses seamlessly.
  
- **Lambda Calculus Support:**  
  Facilitates lambda abstractions, applications, and beta reductions, complete with capture–avoiding substitution. This module empowers LAM to handle higher–order logic programming.

### Optional HTTP, JSON and sockets

Use `cargo build --features network` to add HTTP and HTTPS clients, a
local HTTP server, TCP streams, UDP datagrams and JSON. For JSON alone
use `cargo build --features json`. Both capabilities are off by default.

See the [networking guide](docs/NETWORK.md) for a runnable
[Prolog server](languages/prolog/examples/network/server.pl) and
[client](languages/prolog/examples/network/client.pl), predicate reference and limits.

### LAM Agent

The [Prolog coding assistant](languages/prolog/examples/agent/README.md) defaults to local Qwen
and supports [Fireworks AI and RunPod](languages/prolog/examples/agent/README.md#model-providers).
It can search project files, read line ranges, preview grouped edits and
run tests.
Start it with `just agent` or run the Cargo command directly.

```sh
cargo run --features agent -- languages/prolog/examples/agent/main.pl --execute
```

File reads are automatic. Type `yes` to save a previewed change or `run`
to approve a Bash command with your full user permissions. Use
`--features network` to omit Bash or enter `/readonly` in the chat to
disable both commands and writes. Use [agent profiles](languages/prolog/examples/agent/README.md#profiles-and-task-limits)
to plan or review in read-only mode, limit tool batches or run a separate
question with its own history. Press [Esc to interrupt a turn](languages/prolog/examples/agent/README.md#interrupting-a-turn)
and return to the prompt. Completed changes stay in place.

### Prolog I/O helpers

The Prolog frontend provides these predicates directly, including in
serialized programs. Save this example as `greet.pl` and run
`printf 'Ada\n' | cargo run --quiet -- greet.pl --execute`.

```prolog
main :-
    read_line_to_string(user_input, Name),
    ( Name == end_of_file ->
        writeln(user_error, 'No input')
    ; format('Hello, ~s!~n', [Name])
    ).
```

For files, protect the stream across every answer of the goal.

```prolog
save_report(Path, Count) :-
    setup_call_cleanup(
        open(Path, write, Out),
        (writeln(Out, 'Report'), format(Out, 'Count = ~d~n', [Count])),
        close(Out)).
```

- `writeln(Term)` and `writeln(Stream, Term)` use the ordinary term writer
  and append a newline.
- `read_line_to_codes(Stream, Codes)` and `read_line_to_string(Stream, Text)`
  strip LF or CRLF, preserve an unterminated final line and return
  `end_of_file` when there is no line left. Text streams decode UTF-8.
  Binary streams return byte values. LAM represents string results as
  atoms. Use codes to distinguish a literal line containing `end_of_file`
  from the end marker.
- `read_file_to_codes(Path, Codes, Options)` reads the entire file and
  closes it even if decoding or unification fails. Pass `[]` for UTF-8.
  It accepts the existing file stream options, `encoding(utf8)`,
  `encoding(octet)` and `tail(Tail)` for a difference list.
- `setup_call_cleanup(Setup, Goal, Cleanup)` commits to the first successful
  setup, allows retries of Goal and runs Cleanup once on deterministic
  completion, exhaustion, cut, exception or abandonment. A failing setup
  skips cleanup. Cleanup failure is ignored. A cleanup exception propagates
  unless the goal is already throwing.

`format(Template, Args)` uses the current output stream.
`format(Destination, Template, Args)` accepts a stream or alias and also
supports `atom(A)`, `string(A)`, `codes(Cs)` and `chars(Cs)` for capture.
The latter two accept an optional tail argument. Templates may be atoms,
character lists or code lists. For example,
`format(atom(A), '~w-~16R', [item, 255])` binds A to `'item-FF'`.

| Directives | Meaning |
| --- | --- |
| `~w`, `~p`, `~q`, `~k`, `~W` | Ordinary rendering for both `~w` and `~p`, quoted, canonical, or explicit write options |
| `~a`, `~s`, `~c` | Atom, text, or character code |
| `~d`, `~D`, `~r`, `~R` | Decimal, grouped decimal, lower or upper case radix |
| `~f`, `~e`, `~E`, `~g`, `~G` | Fixed, scientific or general numeric rendering |
| `~n`, `~N`, `~~`, `~i` | Newline, conditional newline, literal tilde, skip an argument |
| `~t`, `~\|`, `~+` | Padding, absolute tab stop, relative tab stop |

Numeric parameters can be literal or supplied with `*`, as in
`~2f` or `~*f`. A backtick introduces a character parameter for padding.
This is a subset of SWI formatting. Unsupported directives and mismatched
argument counts raise catchable errors before output is written.
Tabulation counts Unicode scalar values. Repositioning resets the column
counter. Directive parameters are bounded at 1,000,000 and floating-point
precision at 65,531.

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
The Prolog host supplies closure invocation and exception recovery.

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
  unbound arithmetic operands raise errors.
- Programs with floats currently retain general LAM instructions.
- The low-level register `ArithmeticIs` instruction retains its integer-only
  `/` operation. The Prolog compiler uses typed term arithmetic instead.

Direct `.pl` and compiled `.lam` execution share these term-arithmetic rules.
Arbitrary-size integers, rationals, and a complete scientific function set
are not implemented. A runnable example is [iso_numeric.pl](languages/prolog/examples/iso_numeric.pl).

### Dynamic Clause Management

- **Runtime Clause Assertion & Retraction:**  
  Clauses can be dynamically added or removed at runtime. This feature enables flexible knowledge bases that can evolve during execution.
  
- **Clause Indexing:**  
  General instructions support dynamic updates. The tagged heap builds indexes for static clauses at load time.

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
./bin/examples            # run every example in languages/prolog/examples/
./bin/examples factorial  # run a single example by name
```

To compile and execute a Prolog file directly:

```bash
cargo run -- languages/prolog/examples/factorial.pl --execute
cargo run -- languages/prolog/examples/factorial.pl --check
```

Use `--check` to compile without executing or writing a sibling `.lam` file.
Both Prolog source and serialized LAM programs use `Program::load` and
`Program::run`. There is no engine selection flag.

To build and test the machine independently of Prolog, run

```sh
cargo build --no-default-features
cargo run --no-default-features -- examples/hello_world.lam
cargo test --no-default-features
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
./bin/benchmark                      # all 24 workloads, 5 samples each
./bin/benchmark --verify-engines     # check LAM and available Prolog implementations
./bin/benchmark-reference            # process time and peak RSS, including dynamic updates
./bin/benchmark --suite core         # original 12 workloads
./bin/benchmark --suite classics     # 12 portable classic programs
./bin/benchmark --filter quicksort   # one program
./bin/benchmark 9 --filter queens    # only the N-Queens workloads
./bin/benchmark --no-scryer          # compare with SWI-Prolog only
./bin/benchmark --baseline /path/to/previous/lamc
cargo bench --bench machine_bench    # Criterion, in-process Rust timings
```

For [profile-guided builds and performance checks](docs/PERFORMANCE.md#profile-guided-builds),
use `./bin/build-profiled` and pass its output path to `--candidate`. The
training inputs live under `scripts/profile`. Keep all evaluation workloads
out of the training set.

By default the Python 3 harness builds LAM in release mode and includes SWI-Prolog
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

The [classic programs](docs/PERFORMANCE.md#portable-classics) cover sorting,
term rewriting, symbolic algebra, unification, search, proof construction
and parsing. Each runs a Prolog correctness check before timing. The harness
also compares the complete first result across participating engines.
Run `cargo test --test test_classic_benchmarks` to check the 12 programs
with general instructions and tagged lowering without collecting timings.

The [reference suite](docs/PERFORMANCE.md#reference-suite) covers larger
fact tables, dynamic updates, meta-calls, text streams, allocation pressure,
finite domains, cyclic closure and independent worker processes. Run
`cargo test --test test_reference --test test_iso_database` for focused tests.

These small programs measure specific execution paths. They do not predict
performance on arbitrary Prolog programs.

### Datalog

```sh
cargo run -- examples/reachability.dl
cargo run --no-default-features --features datalog -- examples/reachability.dl --check
```

The default build includes both languages. The second command checks syntax
and rule safety with Prolog disabled. A bare build accepts serialized LAM.

```prolog
edge(a,b). edge(b,c).
path(X,Y) :- edge(X,Y).
path(X,Z) :- path(X,Y), edge(Y,Z).
?- path(a,Y).
```

The query prints `Y = b.` and `Y = c.` once each. Facts must be ground.
Use lowercase identifiers for atoms, signed integers, uppercase variables
and a fresh `_` for each anonymous position. Every head variable must occur
in the body. This subset excludes function terms, negation and deletion.

`lam::datalog::Database::parse` accepts facts, rules and queries.
`evaluate` computes the least fixed point and returns sorted distinct output
lines per query. Use `insert` for additional ground facts and `saturate` before
reading `rows("path/2")`. Each round joins changes against a frozen snapshot.
The runtime schedules rules by changed input position. For a combination
with several new rows, the first such position owns the combination.
Earlier inputs range over old rows and later inputs range over all rows.
A failed round leaves its changes pending. The planner can use a unique
bound column to prove at most one match within the current snapshot.
Repeated output variables share a projection register. Each join streams
immutable rows into the shared loader and builds indexes for that frozen
view. Prolog keeps ordered alternatives, including duplicate answers.

For large relations, use `shared_rows("path/2")` to borrow the stored rows.
The original `rows` method caches a copy as vectors on first access.
See the [graph measurements](docs/GRAPH_OPTIMIZATION.md) for the cost of
loading and querying up to ten million facts.

### Embedding and optional services

Use `lam_core::machine::Program::<()>::load(code).answers(width)` to iterate
ground scalar projections from consecutive output registers starting at zero.
Each request resumes the same query. A prior successful `run()` consumes the first solution. See [the cursor tests](crates/lam-core/tests/continuation.rs).
The independent `lam-runtime` crate provides round-robin iteration between
answers and [incremental positive tables](crates/lam-runtime/src/tables.rs).
Use `propagate` for a one-time consistency check or
[`FiniteDomains`](crates/lam-runtime/src/domains.rs) for reversible integer
search. Each successful `assign` creates a branch. `undo` restores domain
order and singleton bindings together. A rejected assignment leaves the
current branch unchanged. See [runtime examples](crates/lam-runtime/tests/services.rs).
The solver owns its binding store. Automatic Prolog choice-point hooks,
attributed variables and general SLG tabling remain open work.

### Execution engine

The [program loader](crates/lam-core/src/machine/program.rs) takes LAM instructions from
either frontend. The [driver](crates/lam-core/src/machine/driver.rs) handles progress,
failure and retry. The [host interface](crates/lam-core/src/machine/host.rs) lets a language
supply services. [Prolog](languages/prolog/src/host.rs) owns streams, flags, operators,
clause metadata and meta-call templates. Embedders can use `Vm<()>` for bare
instructions or implement `Host` for their own services.

Both frontends pass a replayable instruction source to `Program::load` for
immediate execution. The same assembler can produce a complete instruction
vector and address catalog for serialization. The machine consumes static
registrations before lowering, then translates the remaining clauses in
order. It retains the entry templates only while determining the initial
activation size. Source files are still read into memory.

Each program owns one [machine state](crates/lam-core/src/machine/core.rs)
parameterized by its host and storage. The loader fixes the representation
before execution. Eligible instructions use tagged cells. General instructions
use boxed terms and support host callbacks. Both share the state definition,
execution loop, general unification, cut validation and answer cursor.
Frame formats, indexing, head matching and rollback still depend on storage.
A failure never causes a program to restart.

The [tagged heap](crates/lam-core/src/machine/heap.rs) uses tagged 64-bit cells, a binding
trail, interned symbols and a copying collector. Choice points save argument
registers and a link to the current continuation. Suspended frames stay
in an arena until active calls and outstanding alternatives release them.
Set `LAM_GC_DEBUG=1` when running `lamc` directly to trace collections.

For larger predicates, [clause indexing](crates/lam-core/src/machine/heap/index.rs)
ranks the first eight arguments by estimated candidate count and builds
up to three indexes. Dense integer or atom keys use direct tables. Other
keys use hash tables. Ordinary predicate entry uses the
highest-ranked index with a bound key. Retries merge matching clauses
with variable heads in source order. Predicates with 3–64 clauses
can also use a bit mask keyed by an argument or the first element of
a list. A collision keeps extra candidates for full head matching.
Unbound keys fall back to other indexes or a source-order scan.
For two clauses with wildcard first arguments the loader can use a
later argument. A bit-mask index stores the first address directly
and reserves its mask for retries.

The heap loader stores variable-free list and structure arguments from
clause heads and bodies as immutable literals. The collector updates their
handles when it moves them. Terms containing variables still get fresh
bindings on each invocation. The loader can also reuse the continuation
for a final predicate call into a clause with a cut. Each predicate entry
sets its own cut boundary, so caller alternatives remain available.

The [storage allocator](crates/lam-core/src/machine/heap/allocate.rs) tracks definitions
and uses within straight-line clauses. Values defined and consumed between
calls can use temporary registers. Values that survive calls and retries
retain stable heap locations. Unbound variables that escape through a
constructed term get their own heap cells. The machine builds arguments
before collection so the collector sees escaping values even when their
temporary registers are about to be reused.

For local branches the loader keeps permanent slots across control flow.
A choice records a snapshot of its activation and registers. The collector
moves the snapshot's references along with live terms. A predicate retry
restores its argument registers and invalidates any additional registers
that a local choice, raw call or output cursor could observe. A compiled
call supplies its own arguments before the next collection.

When a variable fits in an argument register between its last incoming read
and the next outgoing write, the allocator can avoid a copy. Argument
swaps use scratch storage where needed. The engine can match or construct
both fields of a list cell together. A head followed by a predicate tail
call can prepare the outgoing arguments in the same instruction stream.
When the first argument's tag leaves only one possible clause, the machine
can enter that clause directly. It still checks the complete head. Facts
containing only atoms and integers match a row of tagged values against
the argument registers in order, with the usual binding and rollback rules.
For small structures, the loader can combine the functor check with
field matching. Call arguments are built from the inside out, so the
engine can append fields directly. Type tests on variables can read
their operands without a call.

The optimizer works on variable lifetimes, term operations and clause keys.
It does not replace whole recursive predicates with algorithm-specific loops.
Nested answer collection uses `Vm::with_isolated_search`. While the parent
is suspended, the child uses its code, host, predicate tables and caches.
Registers, choices, frames and bindings are isolated. The caller copies
each answer graph once. All exits restore ownership of the program,
including changes made by the child. Prolog supplies the grouping and
ordering rules for `bagof/3` and `setof/3`.

The [register API](crates/lam-core/src/machine/core.rs) supports stepping instructions and
inspecting bindings and registers.

---

## Project Structure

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
| `tests`, `bin`, `conformance` | Integration tests, comparison tools and Prolog audit records |

## Testing & Coverage

LAM is rigorously tested with a comprehensive suite that covers:

- **Arithmetic Evaluation**
- **Unification & Backtracking**
- **Lambda Calculus Operations**
- **Dynamic Clause Management**
- **Error Handling and Edge Cases**

Run all tests with:

```bash
cargo test --workspace
```

Arithmetic verification includes reproducible differential fuzz tests in
`tests/test_numeric_properties.rs`. They compare instruction forms (fused and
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
