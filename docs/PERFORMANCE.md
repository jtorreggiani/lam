# Performance measurements

The [next optimization phase](NEXT_OPTIMIZATIONS.md) covers persistent
relation indexes, repeated-query measurements and acceptance criteria.

See the [dispatch and profile experiments](DISPATCH_PROFILES.md) for the latest
ordinary and profile-guided comparisons.

The [shared state measurements](SHARED_STATE.md) compare the common VM
state, revised answer cursor and incremental Datalog scheduler with the saved
streaming loader build.

The [streaming loader results](STREAMING_LOADER.md) compare that loader
with the saved workspace build and include peak memory for larger inputs.

See the [workspace migration measurements](WORKSPACE_BENCHMARKS.md) for
the full comparison, source loading times, peak memory and follow-up runs.

## Profile-guided builds

The ordinary release remains the default. The optional native build uses
[Rust profile-guided optimization](https://doc.rust-lang.org/rustc/profile-guided-optimization.html).
It compiles once with counters, runs independent programs for scheduling,
telemetry, a warehouse ledger and grouped queries, merges the counts with
the toolchain's `llvm-profdata`, and compiles again. Each training program
must produce the expected output on both builds. No benchmark is used
as a training input. Keep `scripts/profile` independent of timed inputs
and report any corpus changes. The script uses the host toolchain on
macOS or Linux and sets its own Rust flags.

```sh
# Install once if llvm-profdata is missing.
rustup component add llvm-tools-preview
candidate="$(./bin/build-profiled)"
./bin/benchmark 7 --candidate "$candidate" --baseline "$baseline" --json target/paired.json --gate
./bin/benchmark-reference 5 --candidate "$candidate"
./bin/benchmark-loading 5 --candidate "$candidate" --baseline "$baseline"
```

Save `baseline` before making changes as described in
[Fair comparisons](#fair-comparisons). All three scripts also accept a
previously built executable via `--candidate` without rebuilding it.
Measure the ordinary release separately to distinguish VM changes from
the effect of the training profile.

The optional gate checks every workload after timing completes. It requires
the full suite, at least seven measured pairs, a separate saved executable
and SWI. LAM must take at most 80% of SWI time and at most 105% of baseline
time. Each threshold must hold for the ratio of unrounded medians and for
a strict majority of individual pairs with positive timings. Missing or
noisy required medians fail the gate. Scryer is reported independently.
These thresholds are engineering targets. A passing result describes one
machine and run. Use repeated runs to check variability.

`--json` writes per-workload arrays of startup-adjusted batch durations in
milliseconds even if the gate misses its targets. Divide by `repeats` for
per-operation times. A noisy engine retains its samples but has no entry in
`medians`. Invalid answers abort the comparison.

## Independent measurements

The [immutable fact experiments](GRAPH_OPTIMIZATION.md) follow up on the
loading regression and extend the comparison to ten million facts.

The [knowledge graph baseline](KNOWLEDGE_GRAPH.md) compares loading and
recursive inference on 100,320 and 1,000,320 Datalog facts.

See [relation storage and inference](RELATION_STORAGE.md) for the table
experiment, its limitations and the ontology example.

```sh
cargo bench -p lam-core --bench primitives
cargo bench -p lam-datalog --bench closure
cargo bench -p lam-runtime --bench table
```

The first command times binding and rollback in the general store and checked
answer enumeration on preloaded LAM images. Different key counts change both
selectivity and answer count. The second times saturation of directed rings,
including join preparation and projection, with parsing excluded. The third
times one pass of new rows and three duplicate passes over an append-only
table, checking the delta boundary and the final insertion order. All are
single-run diagnostics. Repeat measurements before drawing conclusions.

## Fair comparisons

Follow [AGENTS.md](../AGENTS.md) and the [LAM performance skill](../.agents/skills/lam-performance/SKILL.md).
Describe the shared VM operation, identify its cost and state why the change
preserves semantics before using timing as evidence. Reject optimizations
that recognize workloads, bypass a predicate body or substitute an algorithm.
A general instruction optimization must still work with different predicates,
data sizes, term shapes and binding modes. Exercise the cases where it must
decline to apply.

Save the actual binary, including pending changes. A commit ID alone cannot
identify a dirty build. Record the build flags, compiler, hardware, installed
engines, harness and workload versions, and any edits to the working tree.

```sh
cargo build --release
baseline="$(mktemp -d)/lamc"
cp target/release/lamc "$baseline"
git status --short
rustc -Vv
swipl --version
scryer-prolog --version
# Make the engine changes. Keep the same shell and benchmark sources.
cargo test -p lam-core
cargo test --test test_heap_optimization
cargo test --workspace --no-fail-fast
./bin/benchmark 5 --baseline "$baseline"
./bin/benchmark-loading 5 --baseline "$baseline"
```

The loading comparison uses alternating processes after a warmup pair.
It checks every collected value and every group against independently
generated expectations. Its time includes startup and source loading.
Peak memory is measured per child with `wait4`. Run on macOS or Linux.

The execution comparison builds the candidate. It reports paired, startup-adjusted
medians and median absolute deviations (MAD) in milliseconds. Compare the
LAM column to Baseline for the effect of a change. LAM/SWI measures a
different question. See [the workload definitions](../README.md#benchmarks).
Use filters for diagnosis only. Repeat close results, include an unrelated
holdout, and disclose regressions. Never discard a slower case, change
inputs between binaries, accept execution errors as exhaustion or include
a failed correctness check in a speed claim. If the harness needs correction,
rerun both binaries with the corrected version.

Measure allocations and dispatch separately from elapsed time. For example,
`LAM_GC_DEBUG=1 target/release/lamc benches/prolog/nrev.pl --execute`
prints collection events. Disable tracing for timing. Compare answer streams
and exception behavior outside the timed section. A lower collection count
alone does not establish a speedup.

## Portable classics

The [SWI-Prolog benchmark inventory](https://github.com/SWI-Prolog/bench/blob/master/programs.pl)
inspired this selection. These are independent implementations with local
inputs. In particular, Boyer uses a smaller rewrite system and Chat Parser
uses a small geography grammar. Use these results to compare engines running
the same files, and keep them separate from upstream Van Roy suite scores.

Run all twelve with `./bin/benchmark --suite classics` or select a single
row by name with `./bin/benchmark --filter poly_10`. The default includes
both suites. Use `--suite core` to reproduce the original workload list.

| File in [benches/prolog](../benches/prolog) | One timed invocation | Preflight check |
| --- | --- | --- |
| quicksort.pl | Sort 256 values with first-pivot partitioning | Every integer from 0 to 127 appears twice in order |
| boyer.pl | Rewrite a chain of seven implications and prove transitivity by cases | Inspect the first test and reject a false implication |
| derive.pl | Differentiate the product of 32 linear factors | Check the derivative at each root modulo 1009 |
| unify.pl | Match a shared chain of 160 links, fail and retry | Verify the successful tag and every endpoint |
| tak.pl | Takeuchi recursion on 18, 12, 6 with the return-Z base case | Result equals 7 |
| zebra.pl | Solve the five-house puzzle by relational search | Match every attribute of all five houses |
| sendmore.pl | Solve SEND + MORE = MONEY using digit selection and carries | Match the eight digits for 9567 + 1085 = 10652 |
| flatten.pl | Build and flatten a depth-nine nested list with empty branches | Verify all 512 integers in order |
| sieve.pl | Sieve integers from 2 through 2000 | Compare each inclusion and exclusion with trial division |
| poly_10.pl | Expand (1+x+y+z) to the tenth power as a sparse polynomial | Check all 286 ordered monomials and multinomial coefficients |
| prover.pl | Refute a contradiction over seven pairs by tableau expansion | Inspect all proof branches and reject an open tableau |
| chat_parser.pl | Parse four geography questions with difference lists | Match all four syntax trees and reject trailing words |

Each file has a standalone `?- bench_check.` query. The timed goal calls
`bench_case(_)` once per repetition and commits to its first answer.
Preflight separately prints the first answer and runs the program's checks.
The harness compares the printed terms across engines after removing
whitespace. These terms use simple atoms without embedded spaces. Keep
inputs identical across engines and keep printing out of the timed goal.
The `CLASSICS` mapping in [bin/benchmark](../bin/benchmark) specifies the
batch sizes. Very short tasks run in groups of 100 to limit clause size.

## What to review in the heap engine

- Register reuse must respect both incoming reads and outgoing writes.
  Test swaps, fan-out, a consumed argument that shares a variable with a
  later field, and an alias that escapes through a constructed term.
- Fusing adjacent term instructions must preserve left-to-right binding,
  read and write modes, unification errors and rollback. A direct return
  or tail transfer must honor the continuation, cut boundary and GC check.
- An in-place retry must keep the original arguments, trail position and
  protected frames until the last candidate. Compare complete ordered
  streams including duplicates. Validate final exhaustion separately.
- Run `cargo test --release --lib --test test_heap_optimization` as in CI.
  The release checks are semantic. Machine speed is too variable for a
  fixed wall-clock CI threshold.

## In-process Criterion measurements

Run on an otherwise idle machine, using the same compiler and benchmark harness
for both revisions:

```sh
cargo bench --bench machine_bench -- --save-baseline before
# Apply the optimization, leaving the benchmark harness unchanged.
cargo bench --bench machine_bench -- --save-baseline after
```

Criterion stores estimates and samples under `target/criterion`. The harness uses
30 samples, a 500 ms warmup and a two-second measurement target per benchmark.
It uses the CLI's mimalloc allocator. Unification starts with fresh bindings on
every iteration. Execution measurements exclude compilation, machine creation
and destruction; startup benchmarks measure those costs separately. Execution
has no console output and checks success or expected logical exhaustion.
The historical `auto` ID now runs `Program::load` during setup and times
`Program::run`. The log reports whether tagged lowering applied.

Workloads cover integer recursion, recursion with a type check, Fibonacci,
list reversal, exhaustive eight-queens search, and reading 4,096 characters from
a warm filesystem cache. These are workload measurements, not a universal
performance score. The tiny fresh-unification case includes its assertion and
measurement overhead. Compare confidence intervals and repeat runs before
interpreting small changes.

## Literal sharing, tail calls and indexing

Both release executables came from working trees based on `c5cfef2`.
The baseline included the preceding compound matching and clause
selection changes. The harness and inputs were saved before editing
and compared byte for byte after the changes. Measurements used Rust
1.93.1 on arm64 macOS with SWI-Prolog 11.0.4 and Scryer 0.10.0.

An instrumented encoding query on the baseline created 244 choice
points and backtracked 80 times. Inspection of the instructions also
showed a new continuation for a final call into a predicate with a cut,
and repeated construction of a fixed list. Enabling last-call optimization
for those calls alone reduced the observed gap to about 5% in one
development run. These are the general changes in the measured build.

- A predicate call followed by a bare return inside a clause can reuse
  the current continuation. The heap machine sets the callee's cut
  boundary on entry. A callee cut can still discard its own alternatives
  without pruning the caller's.
- The loader builds immutable ground compounds once per literal site.
  It stores their handles as garbage collection roots before any choice
  point exists. Open terms retain ordinary construction. This moves some
  work into loading, which the harness largely subtracts. It also retains
  literals throughout execution, including literals in unused clauses.
- The allocator tracks the last read of a temporary in outgoing arguments.
  An input register can retain it until the register is overwritten.
- A two-clause predicate with no first-argument keys can discriminate
  on a later argument. Mask indexes precompute the first matching address,
  retaining a mask of alternatives in source order. This adds 128 bytes
  for the 32 addresses per such index.

The encoding test from the previous measurement became a development
case. A separate diagnostic binds its list tail at runtime to prevent
ground literal sharing. A fresh holdout constructs a depth-eight tree
from seed 1, with child labels 2x and 2x+1 and leaves x² modulo 101.
It evaluates each parent as the left value plus the negated right value.
Python independently calculated the expected answer. Each batch runs
400 tree constructions and evaluations.

SHA-256 identifiers follow. The release binary grew by 336 bytes.

```text
baseline  88c6e1574bf6c18c9e1bf6227296dc0b7f97d6183d5fd5ee0f13ac37e907541e
candidate cb41fa409fc19c3f5b9e760e75f6b46bc31c0c36ac1c673823578e4a4e366ae6
harness   a197d44dbe5ffa7cb1095fea7ad97ee7e2eb2b7efd2d97c01cba6f9ecad5850b
```

The first comparison used seven pairs. The three rows after Chat Parser
ran separately with the same measurement procedure. The first five suite
rows showed particularly large timing shifts across engines.

```text
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.288 ±  0.069     0.298 ±  0.070     0.519 ±  0.136     1.239 ±  0.189      0.55x
queens(9) all              6.765 ±  0.710     6.732 ±  0.989    10.479 ±  2.955    33.592 ±  2.519      0.65x
queens(10) all            31.137 ±  2.189    33.514 ±  4.245    67.058 ±  2.176   145.426 ± 17.474      0.46x
nrev(30) x2000            19.240 ±  0.608    17.323 ±  2.349    18.598 ±  2.671    92.904 ± 16.518      1.03x
fib(24)                   11.167 ±  0.438    12.487 ±  0.217    23.170 ±  2.082    42.019 ±  4.211      0.48x
graph paths                0.089 ±  0.002     0.091 ±  0.002     0.112 ±  0.013     0.351 ±  0.002      0.79x
tree reflection            0.277 ±  0.002     0.283 ±  0.007     0.404 ±  0.011     1.137 ±  0.010      0.69x
relational join            0.043 ±  0.001     0.043 ±  0.002     0.063 ±  0.008     3.533 ±  0.005      0.68x
counter                    0.255 ±  0.002     0.306 ±  0.004     0.554 ±  0.012     2.769 ±  0.005      0.46x
typed counter              0.294 ±  0.002     0.342 ±  0.001     0.575 ±  0.009     2.922 ±  0.004      0.51x
fixed lookup               0.507 ±  0.004     0.496 ±  0.006     0.989 ±  0.016     3.949 ±  0.015      0.51x
varying lookup             0.512 ±  0.004     0.509 ±  0.004     1.092 ±  0.029     3.986 ±  0.006      0.47x
quicksort                  0.070 ±  0.001     0.077 ±  0.002     0.108 ±  0.003     0.328 ±  0.003      0.64x
boyer                      0.020 ±  0.000     0.021 ±  0.000     0.023 ±  0.001     0.093 ±  0.001      0.86x
derive                     0.003 ±  0.000     0.003 ±  0.000     0.003 ±  0.000     0.016 ±  0.000      0.90x
unify                      0.014 ±  0.000     0.014 ±  0.000     0.029 ±  0.001     0.096 ±  0.001      0.47x
tak                        1.671 ±  0.027     1.815 ±  0.005     2.154 ±  0.057     6.326 ±  0.034      0.78x
zebra                      0.011 ±  0.000     0.012 ±  0.000     0.014 ±  0.001     0.045 ±  0.001      0.80x
sendmore                   0.376 ±  0.004     0.380 ±  0.005     0.577 ±  0.022     1.568 ±  0.015      0.65x
flatten                    0.118 ±  0.001     0.122 ±  0.002     0.161 ±  0.004     0.417 ±  0.004      0.73x
sieve                      0.241 ±  0.005     0.272 ±  0.004     0.478 ±  0.012     1.050 ±  0.007      0.50x
poly_10                    0.229 ±  0.002     0.236 ±  0.002     0.321 ±  0.004     1.115 ±  0.004      0.71x
prover                     0.255 ±  0.001     0.279 ±  0.005     0.372 ±  0.014     1.593 ±  0.010      0.69x
chat_parser                0.001 ±  0.000     0.001 ±  0.000     0.001 ±  0.000     0.005 ±  0.000      0.60x
run-length encoding        0.008 ±  0.000     0.010 ±  0.000     0.009 ±  0.000     0.040 ±  0.001      0.87x
runtime list tail          0.008 ±  0.000     0.010 ±  0.000     0.009 ±  0.000     0.040 ±  0.001      0.99x
expression evaluation      0.038 ±  0.000     0.040 ±  0.000     0.064 ±  0.001     0.138 ±  0.001      0.59x
```

The full repeat used 11 pairs with the saved executable and SWI.
Ratios use unrounded medians. Both runs exclude most loading time.

```text
Median ± MAD in ms over 11 paired samples, startup subtracted
workload                              LAM           Baseline                SWI    LAM/SWI
queens(12) first           0.178 ±  0.002     0.187 ±  0.003     0.335 ±  0.004      0.53x
queens(9) all              3.288 ±  0.019     3.577 ±  0.025     6.027 ±  0.031      0.55x
queens(10) all            16.034 ±  0.107    17.340 ±  0.198    30.105 ±  0.296      0.53x
nrev(30) x2000             8.801 ±  0.018     8.682 ±  0.038     9.443 ±  0.136      0.93x
fib(24)                    4.780 ±  0.027     5.466 ±  0.099    10.130 ±  0.081      0.47x
graph paths                0.089 ±  0.001     0.089 ±  0.000     0.099 ±  0.005      0.90x
tree reflection            0.273 ±  0.004     0.272 ±  0.004     0.391 ±  0.005      0.70x
relational join            0.042 ±  0.001     0.042 ±  0.001     0.062 ±  0.004      0.68x
counter                    0.250 ±  0.001     0.298 ±  0.004     0.552 ±  0.031      0.45x
typed counter              0.290 ±  0.003     0.338 ±  0.004     0.557 ±  0.003      0.52x
fixed lookup               0.515 ±  0.008     0.502 ±  0.002     0.972 ±  0.023      0.53x
varying lookup             0.515 ±  0.002     0.514 ±  0.003     1.088 ±  0.023      0.47x
quicksort                  0.068 ±  0.001     0.075 ±  0.001     0.105 ±  0.003      0.65x
boyer                      0.019 ±  0.000     0.020 ±  0.001     0.021 ±  0.001      0.91x
derive                     0.003 ±  0.000     0.003 ±  0.000     0.003 ±  0.000      0.92x
unify                      0.013 ±  0.000     0.014 ±  0.000     0.028 ±  0.000      0.47x
tak                        1.686 ±  0.018     1.805 ±  0.020     2.136 ±  0.051      0.79x
zebra                      0.011 ±  0.000     0.012 ±  0.000     0.014 ±  0.000      0.80x
sendmore                   0.371 ±  0.003     0.377 ±  0.011     0.575 ±  0.004      0.65x
flatten                    0.117 ±  0.001     0.118 ±  0.002     0.154 ±  0.004      0.76x
sieve                      0.241 ±  0.006     0.277 ±  0.003     0.474 ±  0.004      0.51x
poly_10                    0.225 ±  0.002     0.235 ±  0.001     0.313 ±  0.003      0.72x
prover                     0.249 ±  0.003     0.273 ±  0.003     0.348 ±  0.009      0.72x
chat_parser                0.001 ±  0.000     0.001 ±  0.000     0.001 ±  0.000      0.60x
```

A 15-pair follow-up checked the variable results against both engines.

```text
Median ± MAD in ms over 15 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
nrev(30) x2000             8.758 ±  0.016     8.700 ±  0.046     9.452 ±  0.076    48.911 ±  0.116      0.93x
run-length encoding        0.008 ±  0.000     0.009 ±  0.000     0.008 ±  0.001     0.041 ±  0.001      0.93x
runtime list tail          0.008 ±  0.000     0.010 ±  0.000     0.008 ±  0.001     0.040 ±  0.001      1.01x
```

LAM had lower medians on all 24 workloads against Scryer and 23 against
SWI in the first run. Naive reverse was 3% slower than SWI in that run,
within SWI's MAD. The 11-pair repeat favored LAM on all 24, and both longer
comparisons put naive reverse 7% ahead of SWI. Against the saved LAM
build, naive reverse still took about 1% longer in the extended checks.
Fixed lookup took 2–3% longer in both full runs. The small differences
on varying lookup, tree reflection and nine queens were within run
variation or changed direction.

The original encoding input favored LAM by 13%, 1% in another seven-pair
repeat, and 7% in the 15-pair run. The runtime-tail variant changed from
1% faster to 1% slower than SWI. Treat that variant as a tie. Avoid
extrapolating the literal speedup to arbitrary dynamically produced data.
The new expression holdout took 41% less time than SWI.

## Compound matching and clause selection

The engine baseline was the release build of `c5cfef2` with the expanded
suite already present in the working tree. Both executables ran the same
24 workloads and the same harness. The harness and all benchmark sources
matched the saved copies byte for byte. The host used arm64 macOS,
Rust 1.93.1, SWI-Prolog 11.0.4 and Scryer 0.10.0.

Instrumentation of a single untimed `bench_case(_)` on the original
engine counted 10,812 saved choice points and 14,007 backtracks for
Prover. Derive saved one choice point and dispatched 1,260 match or
build operations. The counters were removed before timing.

- A two-clause predicate can save a single retry directly. For 3–64
  clauses the loader can map an argument or the first element of a list
  to a 64-bit mask. Each bit represents a clause in source order. All
  wildcard clauses remain eligible. Hash collisions leave more clauses
  to check. No candidate skips head matching.
- When the primary index has no wildcard, selection can reuse its
  linked chain after the first probe. Unbound keys still use the
  existing fallback.
- The interpreter matches common unary, binary and ternary structures
  in one instruction. A first occurrence creates a binding and a
  repeated occurrence still unifies. Escaping variables retain stable
  heap addresses. Compound unification follows a single outstanding
  field pair directly and keeps the work stack for branching terms.
- Calls construct terms bottom-up. Because each argument field is ready
  when appended, the builder needs no placeholder initialization.
  Adjacent permanent slots can be copied to consecutive argument
  registers together. Arithmetic accepts immediate integers directly
  and retains expression evaluation and exceptions for other operands.

Additional differential checks generated 1,200 queries over predicates
with 2–100 clauses and compared 5,600 ordered answers with the saved
engine and SWI. Regression tests cover repeated variables, partial
failure, open terms, duplicate keys, mask collisions, the 64th clause,
retry order and collection with suspended alternatives.

SHA-256 identifiers for the comparison follow. The release executable
grew by 16,608 bytes. Each selected mask index stores 32 eight-byte
masks plus its argument information.

```text
baseline  5bfc4d4f477bd1f39b3c3811a9389189b5d3dfeba1afffbafeee4cff5b5bb543
candidate 88c6e1574bf6c18c9e1bf6227296dc0b7f97d6183d5fd5ee0f13ac37e907541e
harness   a197d44dbe5ffa7cb1095fea7ad97ee7e2eb2b7efd2d97c01cba6f9ecad5850b
```

The first table shows `./bin/benchmark 7 --baseline "$baseline"` and a
separately measured holdout on the last line. Times are milliseconds
per invocation. The harness computes ratios before rounding the times.

```text
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.191 ±  0.002     0.194 ±  0.008     0.335 ±  0.007     0.848 ±  0.009      0.57x
queens(9) all              3.560 ±  0.037     3.646 ±  0.024     6.013 ±  0.042    15.656 ±  0.046      0.59x
queens(10) all            17.251 ±  0.125    17.758 ±  0.317    29.840 ±  0.232    76.203 ±  0.260      0.58x
nrev(30) x2000             8.916 ±  0.224     8.169 ±  0.051     9.607 ±  0.218    49.180 ±  0.233      0.93x
fib(24)                    5.693 ±  0.200     5.635 ±  0.058    10.504 ±  0.321    16.958 ±  0.149      0.54x
graph paths                0.089 ±  0.002     0.086 ±  0.003     0.103 ±  0.006     0.354 ±  0.005      0.86x
tree reflection            0.285 ±  0.005     0.352 ±  0.010     0.398 ±  0.017     1.162 ±  0.011      0.72x
relational join            0.043 ±  0.001     0.044 ±  0.002     0.064 ±  0.003     3.496 ±  0.019      0.67x
counter                    0.303 ±  0.001     0.317 ±  0.002     0.546 ±  0.014     2.749 ±  0.010      0.55x
typed counter              0.340 ±  0.005     0.346 ±  0.002     0.558 ±  0.006     2.901 ±  0.015      0.61x
fixed lookup               0.496 ±  0.006     0.540 ±  0.004     0.981 ±  0.012     3.976 ±  0.031      0.51x
varying lookup             0.516 ±  0.004     0.551 ±  0.009     1.078 ±  0.021     3.999 ±  0.025      0.48x
quicksort                  0.080 ±  0.001     0.080 ±  0.002     0.110 ±  0.003     0.326 ±  0.004      0.72x
boyer                      0.021 ±  0.000     0.028 ±  0.000     0.024 ±  0.001     0.092 ±  0.004      0.88x
derive                     0.003 ±  0.000     0.004 ±  0.000     0.003 ±  0.000     0.016 ±  0.001      0.91x
unify                      0.014 ±  0.000     0.017 ±  0.000     0.029 ±  0.001     0.098 ±  0.001      0.47x
tak                        1.834 ±  0.010     2.151 ±  0.032     2.126 ±  0.060     6.325 ±  0.038      0.86x
zebra                      0.012 ±  0.000     0.014 ±  0.000     0.015 ±  0.001     0.046 ±  0.001      0.85x
sendmore                   0.384 ±  0.002     0.401 ±  0.008     0.588 ±  0.018     1.587 ±  0.009      0.65x
flatten                    0.121 ±  0.001     0.135 ±  0.002     0.165 ±  0.004     0.427 ±  0.012      0.73x
sieve                      0.275 ±  0.003     0.284 ±  0.001     0.483 ±  0.006     1.051 ±  0.007      0.57x
poly_10                    0.240 ±  0.002     0.283 ±  0.002     0.322 ±  0.011     1.132 ±  0.006      0.75x
prover                     0.286 ±  0.001     0.436 ±  0.008     0.373 ±  0.007     1.590 ±  0.025      0.77x
chat_parser                0.001 ±  0.000     0.002 ±  0.000     0.001 ±  0.000     0.005 ±  0.000      0.69x
run-length encoding        0.010 ±  0.000     0.011 ±  0.000     0.008 ±  0.001     0.041 ±  0.000      1.19x
```

Eleven-pair repeats of close results and possible regressions follow.

```text
Median ± MAD in ms over 11 paired samples, startup subtracted
workload                              LAM           Baseline                SWI    LAM/SWI
nrev(30) x2000             8.720 ±  0.061     8.180 ±  0.058     9.557 ±  0.062      0.91x
boyer                      0.021 ±  0.000     0.028 ±  0.000     0.022 ±  0.001      0.96x
derive                     0.003 ±  0.000     0.004 ±  0.000     0.003 ±  0.000      0.96x
graph paths                0.089 ±  0.001     0.079 ±  0.003     0.105 ±  0.005      0.85x
fib(24)                    5.736 ±  0.081     5.814 ±  0.107    11.387 ±  0.373      0.50x
```

LAM had lower medians than SWI and Scryer on all 24 suite workloads.
The Boyer and Derive leads over SWI narrowed to 4% in the repeat.
Relative to the previous LAM build, naive reverse took 9% longer and
graph paths took 3% longer in the first run. Both regressions persisted
in the repeat, at 7% and 13% respectively. The small Fibonacci slowdown
did not persist. These measurements do not isolate the cause of the
regressions.

The holdout encoded runs of equal integers with a cut and a counting
accumulator. Python's `random.Random(9842)` generated 90 successive
pairs of `randint(0,7)` and `randint(1,4)` for the value and repetition
count. The preflight compared every run with `itertools.groupby`.
The first holdout driver produced a singleton-variable warning in SWI
and was rejected before timing. The corrected driver discards the
unused output with an anonymous variable on every engine. Each batch
ran 750 encodings. LAM took 19% longer than SWI, then 15% longer in
a second seven-pair run. A separate check comparing predicates with
and without an immediate cut did not reproduce the deficit on its
own. The cause remains open. Keep future holdouts independent of
these measurements.

## Expanded suite baseline

The first expanded run used the unchanged release executable from
`c5cfef2` on arm64 macOS with Rust 1.93.1, SWI-Prolog 11.0.4 and Scryer
0.10.0. The saved baseline and LAM columns used byte-identical binaries.
Differences between those two columns show run-to-run variation. The
harness SHA-256 was
`a197d44dbe5ffa7cb1095fea7ad97ee7e2eb2b7efd2d97c01cba6f9ecad5850b`.
The first 12 workload definitions were unchanged. All three engines
produced matching first results on the 12 additions. Ratios use the
unrounded medians, which matters for short tasks such as Chat Parser.

```text
Median ± MAD in ms over 5 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.192 ±  0.001     0.199 ±  0.001     0.335 ±  0.002     0.855 ±  0.012      0.57x
queens(9) all              3.726 ±  0.016     3.695 ±  0.013     6.135 ±  0.070    15.742 ±  0.013      0.61x
queens(10) all            17.760 ±  0.222    17.955 ±  0.220    30.155 ±  0.222    77.175 ±  0.368      0.59x
nrev(30) x2000             8.161 ±  0.012     8.225 ±  0.029     9.654 ±  0.082    49.529 ±  0.049      0.85x
fib(24)                    5.665 ±  0.025     5.687 ±  0.035    10.632 ±  0.103    17.226 ±  0.025      0.53x
graph paths                0.083 ±  0.002     0.079 ±  0.002     0.103 ±  0.004     0.357 ±  0.003      0.81x
tree reflection            0.344 ±  0.003     0.354 ±  0.003     0.418 ±  0.007     1.161 ±  0.014      0.82x
relational join            0.043 ±  0.001     0.047 ±  0.000     0.073 ±  0.004     3.530 ±  0.011      0.60x
counter                    0.319 ±  0.008     0.321 ±  0.000     0.557 ±  0.005     2.828 ±  0.022      0.57x
typed counter              0.357 ±  0.006     0.353 ±  0.004     0.569 ±  0.014     2.941 ±  0.005      0.63x
fixed lookup               0.540 ±  0.006     0.543 ±  0.007     0.993 ±  0.021     3.953 ±  0.030      0.54x
varying lookup             0.583 ±  0.012     0.589 ±  0.013     1.109 ±  0.009     4.132 ±  0.014      0.53x
quicksort                  0.086 ±  0.008     0.092 ±  0.010     0.120 ±  0.009     0.360 ±  0.007      0.72x
boyer                      0.028 ±  0.001     0.029 ±  0.001     0.022 ±  0.002     0.097 ±  0.001      1.23x
derive                     0.004 ±  0.000     0.004 ±  0.000     0.003 ±  0.000     0.018 ±  0.000      1.30x
unify                      0.018 ±  0.001     0.018 ±  0.000     0.033 ±  0.002     0.107 ±  0.004      0.55x
tak                        2.461 ±  0.107     2.402 ±  0.103     2.469 ±  0.192     7.068 ±  0.177      1.00x
zebra                      0.019 ±  0.003     0.020 ±  0.003     0.015 ±  0.000     0.068 ±  0.032      1.23x
sendmore                   0.470 ±  0.031     0.464 ±  0.005     0.673 ±  0.023     2.250 ±  0.280      0.70x
flatten                    0.202 ±  0.016     0.186 ±  0.011     0.210 ±  0.030     0.527 ±  0.067      0.96x
sieve                      0.405 ±  0.062     0.418 ±  0.019     0.672 ±  0.060     1.401 ±  0.258      0.60x
poly_10                    0.331 ±  0.018     0.354 ±  0.028     0.375 ±  0.011     1.347 ±  0.020      0.88x
prover                     0.615 ±  0.044     0.656 ±  0.017     0.409 ±  0.007     1.911 ±  0.057      1.50x
chat_parser                0.002 ±  0.000     0.002 ±  0.000     0.001 ±  0.000     0.006 ±  0.000      1.26x
```

A repeat with `./bin/benchmark 9 --suite classics --no-scryer` checked
the closest margins.

```text
Median ± MAD in ms over 9 paired samples, startup subtracted
workload                              LAM                SWI    LAM/SWI
quicksort                  0.091 ±  0.002     0.125 ±  0.006      0.72x
boyer                      0.034 ±  0.002     0.024 ±  0.002      1.43x
derive                     0.005 ±  0.000     0.003 ±  0.000      1.42x
unify                      0.020 ±  0.001     0.033 ±  0.001      0.61x
tak                        2.458 ±  0.031     2.282 ±  0.091      1.08x
zebra                      0.017 ±  0.002     0.016 ±  0.002      1.08x
sendmore                   0.446 ±  0.009     0.640 ±  0.019      0.70x
flatten                    0.158 ±  0.008     0.186 ±  0.008      0.85x
sieve                      0.331 ±  0.007     0.557 ±  0.013      0.59x
poly_10                    0.322 ±  0.006     0.382 ±  0.027      0.84x
prover                     0.663 ±  0.108     0.483 ±  0.075      1.37x
chat_parser                0.002 ±  0.000     0.001 ±  0.000      1.26x
```

LAM had lower medians than SWI on all 12 core workloads and lower
medians than Scryer on all 24 in the first run. On the new programs,
Quicksort, Unify, SEND+MORE, Flatten, Sieve and Poly-10 favored LAM
in both comparisons. Boyer, Derive, Zebra, Prover and Chat Parser
favored SWI in both, though the Zebra gap in the repeat was within
the median absolute deviation. TAK was effectively tied on the first
run and favored SWI on the repeat. These are measurements of specific
programs and inputs. Identifying the causes requires separate profiling.

## List operations, tail calls and facts

This follow-up used the previous candidate as its baseline. Both release
builds came from working trees based on `9778a50` on arm64 macOS, using
Rust 1.93.1, SWI-Prolog 11.0.4 and Scryer 0.10.0. The unchanged harness
and workload sources were saved with the baseline. SHA-256 identifiers
for the binaries and harness are below.

```text
baseline  bac4ba7439519773f2b68aeadbaa1517c0a68c6421424626b9999a1aeb95efd0
candidate 5bfc4d4f477bd1f39b3c3811a9389189b5d3dfeba1afffbafeee4cff5b5bb543
harness   bd328245d95fcc5f22413b9572f6eea6783dacaa6c2beb8990c0050e239c45b0
```

Naive reverse repeatedly copies growing list prefixes. On a 30-element
input, each reversal copies 435 cells. Across 2,000 iterations, even a
small per-cell dispatch cost accumulates over 870,000 copies. Combining
tail argument construction with head matching alone left reverse near
10.7 ms. Register operands let the interpreter avoid testing the storage
location of both fields on each match. When a variable escapes through
a newly built list, its stable heap cell is allocated alongside the pair.
The interpreter also inlines the match stream. The algorithm and number
of prefix copies stay the same.

A tail call can use the first argument's outer tag to select a single
candidate. References and overlapping candidates use ordinary entry.
The selected head still unifies every argument. For facts consisting
entirely of immediate constants, the loader stores a row of tagged values.
Matching proceeds in register order and trails bindings for retry.
Dense atom indexes check the tag before using an interned ID as a key.

The table reports milliseconds per unit, median ± MAD over five paired
samples after warm-up. Insertion sort repeats the earlier diagnostic.
The new holdout grows a depth-seven binary tree starting at zero, labels
each pair of children with twice the parent value and its successor, and
collects the leaves using a difference list. Every invocation unifies
the result with the integers from 0 through 127 in order. Each batch
contains 500 invocations.

```text
Median ± MAD in ms over 5 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.197 ±  0.005     0.206 ±  0.002     0.339 ±  0.002     0.863 ±  0.006      0.58x
queens(9) all              3.669 ±  0.007     4.095 ±  0.074     6.083 ±  0.005    15.762 ±  0.098      0.60x
queens(10) all            17.672 ±  0.081    19.429 ±  0.113    30.064 ±  0.025    77.407 ±  0.232      0.59x
nrev(30) x2000             8.252 ±  0.033    11.112 ±  0.328     9.581 ±  0.104    49.642 ±  0.051      0.86x
fib(24)                    6.267 ±  0.465     7.290 ±  0.776    11.740 ±  0.782    17.433 ±  0.249      0.53x
graph paths                0.084 ±  0.003     0.101 ±  0.001     0.105 ±  0.000     0.366 ±  0.004      0.79x
tree reflection            0.372 ±  0.011     0.387 ±  0.005     0.446 ±  0.005     1.266 ±  0.023      0.83x
relational join            0.049 ±  0.003     0.069 ±  0.002     0.072 ±  0.003     3.937 ±  0.027      0.68x
counter                    0.538 ±  0.054     0.633 ±  0.050     1.044 ±  0.116     5.912 ±  0.383      0.52x
typed counter              0.772 ±  0.005     0.948 ±  0.002     1.302 ±  0.022     6.556 ±  0.003      0.59x
fixed lookup               1.269 ±  0.011     1.667 ±  0.057     2.335 ±  0.087    11.218 ±  1.101      0.54x
varying lookup             1.537 ±  0.251     1.961 ±  0.270     2.772 ±  0.124     9.029 ±  0.093      0.55x
insertion sort             0.325 ±  0.009     0.367 ±  0.001     0.378 ±  0.012     1.232 ±  0.012      0.86x
tree leaves                0.037 ±  0.001     0.038 ±  0.002     0.039 ±  0.004     0.156 ±  0.006      0.94x
```

A second run used seven pairs and omitted Scryer.

```text
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI    LAM/SWI
queens(12) first           0.431 ±  0.006     0.473 ±  0.009     0.765 ±  0.006      0.56x
queens(9) all              8.344 ±  0.083     9.157 ±  0.256    19.538 ±  5.396      0.43x
queens(10) all            39.845 ±  0.304    43.418 ±  0.301    69.546 ±  2.329      0.57x
nrev(30) x2000            18.689 ±  0.320    24.687 ±  0.287    21.434 ±  0.110      0.87x
fib(24)                   13.372 ±  0.454    14.908 ±  1.211    26.089 ±  5.455      0.51x
graph paths                0.187 ±  0.008     0.225 ±  0.010     0.237 ±  0.007      0.79x
tree reflection            0.756 ±  0.007     0.804 ±  0.016     0.899 ±  0.028      0.84x
relational join            0.103 ±  0.001     0.138 ±  0.004     0.157 ±  0.007      0.66x
counter                    0.700 ±  0.011     0.856 ±  0.010     1.242 ±  0.114      0.56x
typed counter              0.597 ±  0.066     0.722 ±  0.070     0.970 ±  0.021      0.62x
fixed lookup               0.545 ±  0.003     0.705 ±  0.011     1.055 ±  0.062      0.52x
varying lookup             0.546 ±  0.003     0.706 ±  0.011     1.074 ±  0.012      0.51x
insertion sort             0.136 ±  0.001     0.154 ±  0.002     0.152 ±  0.003      0.89x
tree leaves                0.015 ±  0.000     0.015 ±  0.001     0.017 ±  0.001      0.90x
```

LAM had lower median execution times than SWI on the 12 suite workloads
in both runs. Reverse took 26% less time than the saved LAM build and
14% less than SWI in the first run, then 24% and 13% less in the repeat.
Absolute times shifted considerably across engines, sometimes by more
than a factor of two. Compare within each run. The first tree-leaves
margin was within SWI's MAD, and the repeat tied the LAM baseline to
the displayed precision. Treat that result as inconclusive. The release
executable grew by 16,512 bytes. These timings exclude most loading
costs and cover a subset of Prolog execution.

## Register allocation and dispatch measurements

On 2026-12-28, both release binaries came from working trees based on
`9778a50` with pending changes. The saved baseline already had general
lifetime analysis, multiple indexes and linked frames. Neither binary
contained the earlier algorithm-specific loops. The candidate coalesces
argument registers, combines adjacent list-field operations and control
transfers, evaluates type guards in place, and updates retries in place.

The host was arm64 macOS with Rust 1.93.1, SWI-Prolog 11.0.4 and Scryer
0.10.0. The same `bin/benchmark` ran five paired samples after warm-up.
Values are milliseconds per unit, median ± MAD. The first 12 rows comprise
the suite. The final row was measured separately after tuning.

```text
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.204 ±  0.003     0.249 ±  0.002     0.339 ±  0.008     0.844 ±  0.008      0.60x
queens(9) all              4.045 ±  0.054     4.805 ±  0.025     6.092 ±  0.009    15.644 ±  0.057      0.66x
queens(10) all            19.138 ±  0.095    23.047 ±  0.145    30.291 ±  0.113    77.120 ±  0.169      0.63x
nrev(30) x2000            11.371 ±  0.267    19.571 ±  0.127     9.457 ±  0.142    49.156 ±  0.208      1.20x
fib(24)                    6.054 ±  0.024     5.864 ±  0.041    10.490 ±  0.308    17.078 ±  0.178      0.58x
graph paths                0.094 ±  0.000     0.109 ±  0.003     0.104 ±  0.004     0.354 ±  0.005      0.91x
tree reflection            0.343 ±  0.001     0.392 ±  0.007     0.391 ±  0.008     1.146 ±  0.018      0.88x
relational join            0.061 ±  0.002     0.082 ±  0.002     0.064 ±  0.011     3.471 ±  0.044      0.95x
counter                    0.381 ±  0.005     0.403 ±  0.001     0.567 ±  0.040     2.760 ±  0.007      0.67x
typed counter              0.417 ±  0.002     0.519 ±  0.001     0.562 ±  0.007     2.924 ±  0.010      0.74x
fixed lookup               0.704 ±  0.004     0.747 ±  0.006     0.974 ±  0.005     3.955 ±  0.013      0.72x
varying lookup             0.706 ±  0.001     0.768 ±  0.003     1.095 ±  0.010     4.028 ±  0.014      0.64x
insertion sort             0.171 ±  0.001     0.249 ±  0.009     0.148 ±  0.008     0.501 ±  0.023      1.15x
```

Reverse took 42% less time than the saved baseline. SWI still led on reverse
and the sorting holdout. The join margin over SWI was smaller than SWI's
MAD in the first run. Seven-pair repeats measured 0.063 vs 0.071 ms for
the join and 10.985 vs 9.945 ms for reverse. Fibonacci regressed against
the saved LAM baseline in both runs, from 5.864 to 6.054 ms and from
5.936 to 6.159 ms. The cause remains unresolved.

For the holdout, Python's `random.Random(1415)` supplied 96 successive
`randrange(30)` values. Each invocation insertion-sorted the list recursively
from the tail, inserting before the first equal or greater element using a
cut. Each result unified with Python's sorted list including duplicates.
Each batch contained 100 invocations. Future experiments should select
a fresh holdout.

## Historical case study on buffered file input

File streams now use `BufReader` to amortize OS reads previously performed once
per byte. Stream positions still count consumed bytes; seeking discards both
read-ahead and pending character bytes. Standard input retains its existing
behavior. Output writes still reach the underlying file immediately. Each file
stream now owns a standard-library read buffer, trading memory for fewer reads.

Regression tests cover Unicode crossing the buffer boundary, peeking, seeking
after read-ahead, binary reads spanning multiple buffers, and EOF reset after
an append. Existing stream tests also cover non-backtrackable consumption,
malformed UTF-8, output, append, and generated cursor-model comparisons.

The adjacent `performance-results.json` records the local machine/compiler,
benchmark source hash, and before/after Criterion mean estimates (nanoseconds,
with 95% confidence intervals). The baseline uses commit `bef003a` plus the
corrected benchmark harness; the after run adds buffering and its tests.
These results do not establish ISO compliance.

Local macOS arm64 measurements (Criterion means):

| Automatic engine workload | Before | After |
| --- | ---: | ---: |
| Read 4,096 characters | 2,092 µs | 902 µs |
| Integer counter | 65.7 µs | 69.2 µs |
| Typed counter | 169.3 µs | 170.3 µs |
| Fibonacci 18 | 370.4 µs | 375.4 µs |
| List reversal | 546.7 µs | 547.6 µs |
| Exhaustive eight queens | 1,320.1 µs | 1,368.7 µs |

The input workload improved 2.32× (57% less elapsed execution time). A second
after run measured 883 µs for input and 68.2 µs for the counter. Non-I/O timings
were up to 5% slower in these runs; their execution code was unchanged, but
these measurements alone cannot distinguish system/compiler-layout variation
from a regression. No engine-wide speedup or zero-regression claim is made.

### Investigation of the non-I/O slowdown

Three alternating before/after rounds using saved executables and the same
harness reproduced a smaller but consistent difference. Each measurement used
30 samples, 0.5 s warmup, 2 s measurement and 10,000 bootstrap resamples. Round
orders were unbuffered/buffered, buffered/unbuffered, unbuffered/buffered.

| Workload | Unbuffered mean across rounds | Buffered mean across rounds | Change |
| --- | ---: | ---: | ---: |
| Integer counter | 67.0 µs | 69.3 µs | +3.5% |
| Exhaustive eight queens | 1,325.2 µs | 1,368.6 µs | +3.3% |
| Read 4,096 characters | 2,088.0 µs | 899.6 µs | −56.9% |

The counter and queens workloads use `HeapMachine`, which has no Prolog stream
state and never opens a file in these workloads. They do not allocate or read
the new buffer. The benchmark harness was identical in both versions, so its
fresh-state correction does not explain this before/after difference either.

Inspection with `nm -n` and `otool -tvV` found the same instruction counts for
`HeapMachine::run` (826) and `run_hops` (691). Their instruction sequences match
after normalizing address operands and page relocations. However, their
addresses shifted: `run` moved from `0x1001784e0` to `0x100178a54`, and `run_hops`
from `0x100179670` to `0x100179be4`. Release builds use fat LTO and one codegen
unit, so changes elsewhere can alter code placement and alignment.

Code placement, instruction-cache effects, and branch prediction are plausible
explanations for the persistent small difference, rather than extra stream work
in those loops. This is a hypothesis, not a hardware-profiled cause; the
comparison does not inspect every called function or eliminate system effects.
Treat the 3–4% non-I/O slowdown as a measured regression in these binaries, not
as proven noise. The input improvement is substantial, but a future optimization
should retain these workloads as guards and use hardware profiling or controlled
layout experiments before attempting a fix.

Per-round estimates and executable hashes are included in
`performance-results.json` under `alternating_followup`.

## Reference suite

```sh
cargo test --test test_reference --test test_iso_database --test test_classic_benchmarks
./bin/benchmark --verify-engines
./bin/benchmark-reference 5
./bin/benchmark-reference 5 --facts 100000
```

The first benchmark command checks LAM and available comparison systems
without timing batches. The second harness measures separate workloads from
[benches/reference](../benches/reference) using the normal LAM loader.
It requires Python 3.9+ on macOS or Linux. SWI participates when available
unless `--no-swi` is set. A failed goal, wrong output, unexpected diagnostic
or timeout invalidates the run. Every executing child must print exactly one
success line. The pressure preflight also checks that collections occurred
with an outstanding alternative.

| Case | Work and correctness check |
| --- | --- |
| startup | Launch a fresh process, load a minimal goal and print success |
| compile | Run LAM `--check` on the knowledge source without execution or serialization |
| knowledge | Generate 20,000 facts by default, check 100 computed keys and one miss |
| database | Assert 500 facts, retract in insertion order and verify emptiness |
| meta | Apply a closure with two solutions 500 times, checking cardinality and total |
| text | Read 4,096 Unicode characters through a file stream to EOF and verify the code point sum |
| domains | Propagate two binary constraints in both directions and enumerate 56 assignments |
| closure | Expand a cyclic graph from repeated seeds and check all 128 ordered answers |
| pressure | Allocate lists of compound terms, backtrack and verify the saved value |
| serial-2, parallel-2 | Run two independent copies of pressure sequentially and concurrently |

Each row reports median wall time including startup, loading, checks and
shutdown. MAD is median absolute deviation in milliseconds. Engine order
rotates between samples. Peak resident memory comes from `wait4` for each
child. For two workers the statistic is the median of the larger individual
peak in each pair. It does not measure concurrent total memory. Process
parallelism does not exercise shared predicates or Prolog threads. Compare
allocation pressure without equating collection counts across systems.

These timings include frontend costs, so keep them separate from the paired,
startup-subtracted tables above. To measure individual VM operations in an
already running process, use `cargo bench --bench machine_bench`.

### Portable Prolog libraries

Use `:- include('path/to/domains.pl').` or `:- include('path/to/closure.pl').`
relative to the including source. The [libraries](../lib/prolog) use ordinary
Prolog on both LAM and SWI. The workloads do not measure native CLP(FD),
SLG tabling or SWI's specialized libraries.

- `fd_reduce(Domains, Arcs, Reduced)` removes values lacking support until
  stable and fails on an empty domain. `fd_label/3` branches on the first
  remaining nonsingleton domain and returns singleton domains in input order.
  Supply ground lists of `dom(Key, Values)` with unique atom keys and distinct
  integer values. Each `arc(A, Relation, B)` names two different existing keys
  and a pure terminating relation called with their values in that order.
  See [domains.pl](../benches/reference/domains.pl) for a complete example.
- `closure(Step, Seeds, Answers)` uses a worklist and a per-call list of seen
  ground terms. Each distinct term is expanded once. Supply a finite reachable
  set and a terminating successor relation. Seeds are included in the sorted
  result. No state persists across calls. See [closure.pl](../benches/reference/closure.pl).

### Dynamic database measurement

Historical results below predate the shared loader and unifier. The current
CLI reports one LAM result for each case. The original measurements used
forced execution paths that are no longer CLI options.

The boxed engine formerly constructed a disjunction of fresh copies of every
candidate for each `clause/2` or `retract/1` call. It now retains the original
address list on a choice point and freshens one candidate at a time. Failed
matches restore both the binding trail and the fresh-variable counter.
Retractions still copy the address vector when shared. Many outstanding
logical update views can therefore still consume quadratic space.

On arm64 macOS with rustc 1.93.1 and SWI 11.0.4, five fresh-process samples
of the database case before and after this change gave the following medians.
Both release builds included the explicit engine option and used the same
fixture. These are local observations, not test thresholds.

| Engine | Wall ms | MAD ms | Peak MiB |
| --- | ---: | ---: | ---: |
| Reference before | 125.91 | 0.10 | 314.70 |
| Reference after | 3.84 | 0.03 | 9.66 |
| SWI in the second run | 14.69 | 0.39 | 12.61 |

The same second run measured 82.38 ms for reference knowledge versus 61.23 ms
for SWI. LAM compile alone took 78.78 ms including startup. Pressure took
24.70 ms on reference, 5.73 ms on heap and 17.72 ms on SWI. The heap declined
database, meta, text, domains and closure. A separate three-pair comparison
of the 24 default workloads with the pre-CLI release showed mixed changes,
including slower medians for relational join, tak and sieve. Repeat with more
samples before drawing conclusions about small movements on heap workloads.

### Shared driver and unifier

The release comparison for the loader migration used the previous working
tree binary (SHA-256 `a241391f416b1076ac30464bad8a0546303c5abf197346ed37c98a70a1ec9e4e`)
with the same 24 workloads, three pairs each, on arm64 macOS. The first
shared loop introduced a per-instruction function call. Inspecting the
generated code and using statically dispatched instruction methods reduced
this overhead. The final comparison still showed regressions against LAM's
previous release build, even where SWI was slower.

| Workload | Before ms | Shared driver ms | SWI ms |
| --- | ---: | ---: | ---: |
| Counter | 0.251 | 0.291 | 0.542 |
| Typed counter | 0.288 | 0.345 | 0.565 |
| Queens 9, all | 3.262 | 3.732 | 6.191 |
| Naive reverse | 8.830 | 9.285 | 9.612 |
| Graph paths | 0.089 | 0.088 | 0.098 |

The median of the 24 ratios calculated from the rounded LAM times was
about 1.05. LAM had the lower median against SWI in all 24 comparisons.
Some spreads were wide, and three pairs are insufficient to establish small
differences. The separate 20,000-fact process benchmark still favored SWI.
