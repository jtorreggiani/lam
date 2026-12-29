# Performance measurements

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
cargo test --lib --test test_heap_optimization
cargo test --no-fail-fast
./bin/benchmark 5 --baseline "$baseline"
```

The comparison builds the candidate. It reports paired, startup-adjusted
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
`auto` selects the same supported heap/reference engine as the CLI, but excludes
selection/loading costs. Engine choices are printed in the benchmark log.

Workloads cover integer recursion, recursion with a type check, Fibonacci,
list reversal, exhaustive eight-queens search, and reading 4,096 characters from
a warm filesystem cache. These are workload measurements, not a universal
performance score. The tiny fresh-unification case includes its assertion and
measurement overhead. Compare confidence intervals and repeat runs before
interpreting small changes.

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
