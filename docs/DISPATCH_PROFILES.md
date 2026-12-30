# Dispatch and profile experiments

The baseline is the uncommitted working tree based on `c5cfef2` before
these changes. A saved binary identifies the exact baseline. All runs
used macOS arm64, Rust 1.93.1, SWI-Prolog 11.0.4 and, where included,
Scryer 0.10.0. See [the protocol](PERFORMANCE.md#profile-guided-builds)
for the build and comparison commands.

## Results

Counts show how many workloads had a lower unrounded LAM median. Each
denominator includes only usable comparisons. The ratio column gives the
median across workloads of each LAM/SWI time ratio. The last column counts
workloads that met both the SWI margin and baseline tolerance, including
the paired checks.

| Comparison | Pairs | vs SWI | vs Scryer | vs saved | Median ratio | Gate |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Profiled | 7 | 24/24 | 24/24 | 20/24 | 0.615 | 17/24 |
| Repeat | 9 | 24/24 | — | 21/24 | 0.629 | 17/24 |
| Ordinary | 7 | 24/24 | — | 19/24 | 0.677 | 17/24 |
| Both profiled | 7 | 24/24 | — | 10/24 | 0.627 | 18/24 |

The first two comparisons use the same profile-guided executable and the
saved ordinary release. The third compares ordinary releases. The fourth
uses the same build script and independent training corpus on both source
trees. This control helps separate the benefit of profiling from the VM
changes. The Scryer comparison was included in the first run only.

See [all paired samples](dispatch-pairs.csv). Times there are in milliseconds
per batch, after subtracting startup. Divide by the repeats column to
obtain the per-operation time. The trials use the same workload sources,
batch generation, validation, warmup and timing loop as the baseline.

All 24 SWI medians were lower for LAM in each of the four comparisons.
The profiled executable was faster than SWI in 165 of 168 pairs in
the first run and 209 of 216 in the repeat. On Boyer the ordinary build
used 98.3% of SWI time. Such small margins can change sign across runs.

The ordinary build improved 19 of 24 medians against the saved release,
with a median time ratio of 0.991. The profiled build improved 20 in the
first comparison and 21 in the repeat, with ratios of 0.884 and 0.908.
With both builds profiled, the ratio was 1.006 and 14 medians increased.
The largest consistent gains came from the build method. The measurements
do not support attributing the overall gain to changes in the VM alone.

In the same-profile comparison, relational join took 17.3% longer than the
older source. A separate 15-pair check reproduced an 11.6% slowdown while
remaining faster than SWI. The ordinary build's largest regression was
Zebra at 6.0%. Against the ordinary baseline, profiled flattening slowed
by 8.7% and 5.1% in the two full runs. Knowledge loading used more peak
memory than SWI despite lower wall time. None of the four runs met the
complete performance gate.

## Diagnosis

An instrumented copy of the baseline counted instruction addresses,
choice creation, retries, collections, bindings and calls to general
unification. These counters were excluded from the timed builds.

| Single goal | Instructions | Choices | Retries | Collections |
| --- | ---: | ---: | ---: | ---: |
| Naive reverse batch | 1,122,132 | 2 | 0 | 44 |
| Fibonacci | 675,224 | 75,025 | 0 | 2 |
| Graph paths | 10,244 | 2,048 | 2,048 | 0 |
| Boyer | 1,856 | 334 | 332 | 0 |
| Takeuchi | 349,856 | 63,609 | 15,902 | 2 |

One register-only clause head accounted for 870,000 instructions on the
list workload. The arithmetic trace also showed first assignments to
permanent slots going through general unification. Instruction counts
locate frequent operations. They do not measure cycles per instruction.

## Changes

- Heads with zero permanent slots skip activation initialization. They
  still clear the live slot count. Heap collection follows registers and
  escaping variables as before.
- Straight-line allocation can store the first arithmetic result directly
  into a previously unseen permanent slot before the first call. Reading
  the target while evaluating the expression rules this out. After a call,
  a retry can revisit the assignment and a permanent slot still requires
  trailed unification. Branching clauses retain conservative allocation.
- A comparison of two slots evaluates its operands left to right, including
  expressions referenced by variables. The VM can execute an adjacent
  type test or simple comparison after a successful head match. A cut
  immediately followed by a return can complete both operations. Original
  instruction addresses remain valid for other entry paths.
- The optional native build collects LLVM profiles from four separate
  programs in `scripts/profile`. They exercise grouped catalog queries,
  schedules, telemetry and a shipment ledger. No benchmark, reference case
  or measured input file contributes execution counts to the profile.
  The training corpus evolved during development. The suite guided
  engineering decisions and is not a blind evaluation.

The instruction changes draw on the discussion of instruction merging and
specialization in [Description and Optimization of Abstract Machines in a
Dialect of Prolog](https://arxiv.org/abs/1411.5573). The build follows the
[Rust profile-guided optimization workflow](https://doc.rust-lang.org/rustc/profile-guided-optimization.html).
[SWI's indexing documentation](https://www.swi-prolog.org/pldoc/man?section=db)
also informed the review. LAM's existing indexes already cover several
argument positions. No changes here depend on particular predicate names,
data sets or algorithms.

## Alternatives and checks

Moving the head interpreter out of line and specializing small argument
copies regressed several probes. An additional opcode for register-only
tail transfers improved the ordinary release on one list probe but the
profiled version regressed. Both trials were discarded. A follow-up experiment
unrolled comparisons for small scalar facts. In a five-pair check the
relational join took 0.052 ms versus 0.049 ms for the current profiled
build. The experiment was discarded. An intermediate
build without the final instruction merging passed all SWI median
comparisons in two runs but missed the stricter margin. Its ordinary
release had six regressions above 5% in a five-pair comparison.

A separate differential check compared 1,168 output lines from generated
queries against SWI, through both source and serialized LAM. It combined
six comparison operators, ground and compound arithmetic operands,
repeated head variables, cuts, and duplicate alternatives. Permanent tests
also cover erroneous arithmetic, failed head matches and retries across
calls in [bare LAM](../crates/lam-core/tests/continuation.rs) and
[Prolog](../tests/test_heap_optimization.rs).


## Follow-up measurements

With identical training, the 15-pair relational join repeat measured
0.776 times SWI time and 1.116 times the saved profiled build. An
11-pair Boyer repeat measured 0.924 and 0.992 respectively. These
two focused runs are labeled Follow-up in the CSV and excluded from
the full-suite counts.

## Per-workload ratios

Each pair of columns compares one build against SWI and against its own
baseline from the same run. Lower is faster. The gate checks unrounded
numbers. A displayed 1.000 can include a small difference.

| Workload | Profiled / SWI | / saved | Repeat / SWI | / saved | Ordinary / SWI | / saved | Both profiled / SWI | / saved |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| queens(12) first | 0.489 | 0.859 | 0.476 | 0.845 | 0.591 | 1.018 | 0.494 | 1.027 |
| queens(9) all | 0.528 | 0.835 | 0.530 | 0.867 | 0.618 | 0.998 | 0.526 | 1.014 |
| queens(10) all | 0.514 | 0.867 | 0.509 | 0.858 | 0.605 | 0.998 | 0.496 | 1.003 |
| nrev(30) x2000 | 0.837 | 0.887 | 0.845 | 0.893 | 0.934 | 0.995 | 0.834 | 0.989 |
| fib(24) | 0.517 | 0.952 | 0.519 | 0.954 | 0.522 | 0.961 | 0.515 | 0.997 |
| graph paths | 0.786 | 0.849 | 0.803 | 0.854 | 0.900 | 0.996 | 0.794 | 1.017 |
| tree reflection | 0.636 | 0.876 | 0.663 | 0.900 | 0.690 | 0.943 | 0.682 | 0.995 |
| relational join | 0.778 | 1.012 | 0.785 | 0.990 | 0.838 | 0.988 | 0.813 | 1.173 |
| counter | 0.304 | 0.599 | 0.303 | 0.599 | 0.479 | 0.995 | 0.303 | 0.988 |
| typed counter | 0.380 | 0.657 | 0.378 | 0.651 | 0.579 | 0.989 | 0.372 | 1.010 |
| fixed lookup | 0.502 | 0.909 | 0.497 | 0.916 | 0.549 | 1.026 | 0.487 | 1.023 |
| varying lookup | 0.444 | 0.881 | 0.453 | 0.873 | 0.529 | 1.027 | 0.445 | 1.029 |
| quicksort | 0.543 | 0.828 | 0.548 | 0.802 | 0.664 | 0.940 | 0.552 | 0.988 |
| boyer | 0.932 | 0.880 | 0.971 | 0.932 | 0.983 | 0.969 | 0.960 | 0.971 |
| derive | 0.910 | 0.968 | 0.941 | 0.953 | 0.941 | 0.953 | 0.893 | 0.975 |
| unify | 0.486 | 1.008 | 0.490 | 0.994 | 0.489 | 0.998 | 0.477 | 1.034 |
| tak | 0.928 | 0.990 | 0.951 | 0.971 | 0.901 | 0.934 | 0.932 | 0.975 |
| zebra | 0.778 | 0.957 | 0.819 | 1.039 | 0.931 | 1.060 | 0.799 | 1.027 |
| sendmore | 0.593 | 0.862 | 0.595 | 0.852 | 0.722 | 1.009 | 0.597 | 1.029 |
| flatten | 0.822 | 1.087 | 0.869 | 1.051 | 0.792 | 0.956 | 0.819 | 0.980 |
| sieve | 0.442 | 0.848 | 0.463 | 0.871 | 0.510 | 0.952 | 0.462 | 1.048 |
| poly_10 | 0.698 | 0.951 | 0.698 | 0.938 | 0.733 | 0.993 | 0.709 | 1.043 |
| prover | 0.690 | 0.934 | 0.676 | 0.933 | 0.759 | 0.971 | 0.700 | 0.952 |
| chat_parser | 0.687 | 1.079 | 0.672 | 1.036 | 0.632 | 0.980 | 0.657 | 1.003 |

## Missed thresholds

### Profiled

```text
nrev(30) x2000  LAM/SWI 0.837, 1/7 within 0.80
relational join  LAM/SWI 0.778, 3/7 within 0.80
boyer  LAM/SWI 0.932, 0/7 within 0.80
derive  LAM/SWI 0.910, 0/7 within 0.80
tak  LAM/SWI 0.928, 0/7 within 0.80
flatten  LAM/SWI 0.822, 2/7 within 0.80
flatten  LAM/Baseline 1.087, 2/7 within 1.05
chat_parser  LAM/Baseline 1.079, 3/7 within 1.05
```

### Repeat

```text
nrev(30) x2000  LAM/SWI 0.845, 1/9 within 0.80
graph paths  LAM/SWI 0.803, 4/9 within 0.80
boyer  LAM/SWI 0.971, 0/9 within 0.80
derive  LAM/SWI 0.941, 0/9 within 0.80
tak  LAM/SWI 0.951, 0/9 within 0.80
zebra  LAM/SWI 0.819, 3/9 within 0.80
zebra  LAM/Baseline 1.039, 4/9 within 1.05
flatten  LAM/SWI 0.869, 0/9 within 0.80
flatten  LAM/Baseline 1.051, 4/9 within 1.05
```

### Ordinary

```text
nrev(30) x2000  LAM/SWI 0.934, 0/7 within 0.80
graph paths  LAM/SWI 0.900, 0/7 within 0.80
relational join  LAM/SWI 0.838, 2/7 within 0.80
boyer  LAM/SWI 0.983, 0/7 within 0.80
derive  LAM/SWI 0.941, 0/7 within 0.80
tak  LAM/SWI 0.901, 0/7 within 0.80
zebra  LAM/SWI 0.931, 1/7 within 0.80
zebra  LAM/Baseline 1.060, 4/7 within 1.05
```

### Both profiled

```text
nrev(30) x2000  LAM/SWI 0.834, 0/7 within 0.80
relational join  LAM/SWI 0.813, 3/7 within 0.80
relational join  LAM/Baseline 1.173, 0/7 within 1.05
boyer  LAM/SWI 0.960, 0/7 within 0.80
derive  LAM/SWI 0.893, 0/7 within 0.80
tak  LAM/SWI 0.932, 0/7 within 0.80
flatten  LAM/SWI 0.819, 2/7 within 0.80
```

## End-to-end checks against SWI

```text
5 samples, 20000 facts. Median wall time, MAD and peak child RSS
startup      LAM             2.71 ms      0.24 MAD      2.66 MiB
startup      SWI             9.70 ms      0.12 MAD     11.09 MiB
compile      frontend       12.81 ms      0.31 MAD     22.61 MiB
knowledge    LAM            15.09 ms      0.05 MAD     17.69 MiB
knowledge    SWI            60.77 ms      0.41 MAD     15.58 MiB
database     LAM             4.04 ms      0.14 MAD      9.33 MiB
database     SWI            14.57 ms      0.12 MAD     12.62 MiB
meta         LAM             8.85 ms      0.14 MAD      4.73 MiB
meta         SWI            15.17 ms      0.26 MAD     12.47 MiB
text         LAM            14.08 ms      1.01 MAD      5.81 MiB
text         SWI            14.98 ms      0.11 MAD     12.09 MiB
domains      LAM             7.32 ms      0.28 MAD      3.53 MiB
domains      SWI            14.98 ms      0.38 MAD     12.12 MiB
closure      LAM             7.99 ms      0.28 MAD      6.14 MiB
closure      SWI            14.41 ms      0.24 MAD     12.09 MiB
pressure     LAM         20 collections during preflight
pressure     LAM             5.23 ms      0.03 MAD      5.67 MiB
pressure     SWI            17.08 ms      0.05 MAD     12.09 MiB
serial-2     LAM            11.02 ms      0.12 MAD      5.67 MiB
serial-2     SWI            35.79 ms      0.78 MAD     12.09 MiB
parallel-2   LAM             6.42 ms      0.22 MAD      5.69 MiB
parallel-2   SWI            18.86 ms      0.49 MAD     12.09 MiB
```

## Loading and collection against the saved release

```text
5 pairs after warmup. Median wall time, MAD and peak child RSS
compile       20000 saved       16.44 ms   0.25 MAD    22.64 MiB
compile       20000 current     13.30 ms   0.18 MAD    22.61 MiB
knowledge     20000 saved       18.53 ms   0.16 MAD    17.78 MiB
knowledge     20000 current     15.00 ms   0.20 MAD    17.69 MiB
compile      100000 saved       73.02 ms   0.95 MAD    84.75 MiB
compile      100000 current     56.83 ms   0.41 MAD    84.73 MiB
knowledge    100000 saved       82.59 ms   0.42 MAD    66.58 MiB
knowledge    100000 current     65.07 ms   0.58 MAD    66.48 MiB
nested        12000 saved       24.61 ms   0.11 MAD    22.45 MiB
nested        12000 current     20.14 ms   0.04 MAD    22.38 MiB
collect       12000 saved       26.31 ms   0.38 MAD    30.28 MiB
collect       12000 current     21.89 ms   0.22 MAD    30.52 MiB
groups         1200 saved        3.63 ms   0.06 MAD     5.55 MiB
groups         1200 current      3.43 ms   0.05 MAD     5.45 MiB
```

## Artifact hashes

| Artifact | SHA-256 |
| --- | --- |
| Saved release | `47e48b1668a7f317b43f118ca234fe67ceb961c49d9b15a2d1d5a94b1bdc906e` |
| Current release | `05c4ccecdff1d18fefed416cdaa74fcd7787d5bcbceb70d5a5dc986f5388adfb` |
| Saved source with profiling | `ae630739e1572505efd71f004a6ddbc54f3a2f39adc83b4b013a8028adc9cbbe` |
| Current profiled release | `c9c964256d9b4becd3cd8142f86d3417bab2d40b9a5fd2829b60d3e0be53b204` |
| bin/benchmark | `002b5bfc5023398d00b2bb2cc42a5116fe8dcc50088976445da370a93d9e3b4b` |
| bin/build-profiled | `ac30dcd78b8d6613340b1e60e9d5503c03aa67a67531b6c1aaef9da8be13da4b` |
| scripts/profile/catalog.pl | `eafbf6e7e06e1cc542eb1687ec65e7574c2be498a87a282e47df87e8a03e7f4d` |
| scripts/profile/schedule.pl | `961a26626fe1079a8c28d93bd57df960451c2f1f3a866a4867e7fbd54ffb7c72` |
| scripts/profile/telemetry.pl | `530decf0ab00d8e0da722896a7736b7406e589412bbdb73b6433b4bd2377f6ae` |
| scripts/profile/warehouse.pl | `d518ebbbd119581920fc2369ae04debeb782f3611bb8c50ecd01246534ab1025` |
