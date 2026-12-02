# Performance measurements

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

## Buffered file input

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
