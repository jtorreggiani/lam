# Shared machine state and incremental evaluation

Local macOS arm64 results with Rust 1.93.1, SWI-Prolog 11.0.4 and Scryer 0.10.0.
The baseline includes uncommitted changes on top of `c5cfef2`. The saved and
current builds used identical benchmark programs and scripts.

| Artifact | SHA-256 |
| --- | --- |
| Saved lamc | `40075adef9cfd5cc18a54b4000c925294803c1c4fe1fbc4df9ff1b8ce47ab90f` |
| Intermediate lamc | `c2d4b6bf9574d491dc5cb8d27c1f4b1d234f913b7cf95597143204990b7ec60c` |
| Current lamc | `47e48b1668a7f317b43f118ca234fe67ceb961c49d9b15a2d1d5a94b1bdc906e` |
| Execution script | `0c7e5cfdb83380e1e8edc270b35c75b5ae22ea3cff8863a627f7f18c6b75b8c7` |
| Reference script | `386c1b7ca73757839eb30e15367ca3ae3c5757c846cbc8cd5c70ee9977c14fb5` |
| Loading script | `4321ff4dcb48a7d72869ffc52482ad06d3075e34f3cd34e9ffd84103544b43e3` |

## Results

All 24 execution medians were lower than SWI and Scryer in the three-pair
run. Boyer changed rank on a seven-pair repeat, from 0.96× to 1.03×
SWI time. A consistent lead on every workload remains unproven.
Fourteen displayed medians increased against the saved LAM release,
including Fibonacci, Takeuchi and the three queens workloads.

The 64-vertex Datalog closure fell from 39.93 to 25.47 ms (36%).
One-key enumeration was close to the baseline. The 256-key case
increased by 0.00117 ms, comparable to its median absolute deviation.
At 100,000 facts the load-and-query peak fell from 69.41 to 66.58 MiB,
while compile-only time rose from 70.64 to 71.47 ms. At 20,000 facts
LAM used 17.78 MiB against SWI's 15.56 MiB in the end-to-end check.

## Changes and limits

The loader instantiates a common machine state for either storage layout.
A cursor owns one execution position and validates projected columns in
order. The driver checks cut markers before trimming alternatives. Each
layout retains its own frame representation and restoration procedure.

Dense indexes are built directly from the key counts computed during
ranking. Reverse insertion keeps duplicates and wildcard chains in source
order. Isolated Prolog searches borrow the existing predicate catalog.
Scalar answers need no fresh variable node. Compound answers still copy
variable graphs to preserve sharing.

Positive tables wake consumers by input position. The first changed input
partitions each round into disjoint joins. Repeated output variables share a
register. A full projection of distinct variables can transfer the answer
vector directly. Singleton finite domains use a private LAM binding store.
These optional services have separate tests. The Prolog reference suite
still exercises its own libraries.

## Method

```sh
cargo build --release
./bin/benchmark 3 --baseline "$SAVED_LAMC"
./bin/benchmark-loading 5 --baseline "$SAVED_LAMC"
./bin/benchmark-reference 3
cargo bench -p lam-core --bench primitives
cargo bench -p lam-datalog --bench closure
```

Execution measures differences between two processes with identical batch
code. Each engine runs correctness checks first. The reference suite includes
startup and verifies end-to-end behavior. The loading comparison alternates
build order. Values after ± give median absolute deviation. Small samples
and rounded medians limit what can be inferred about close differences.

## Experiments

The intermediate release recorded lower medians than SWI on 22 of 24
execution workloads. Boyer and Takeuchi measured 1.01× and 1.03× SWI time.
A separate trial indexed leading integer comparisons. It agreed with SWI
on 864 generated probes, but the diagnostic runs showed inconsistent
benefits and slower Fibonacci. The trial was discarded.
Forcing the register and binding headers together with a fixed Rust
field order also showed no consistent improvement and was discarded.

In the intermediate build the 64-vertex closure rose from 39.87 to 43.22 ms.
The one-key enumeration rose from 3.16 to 3.39 ms. The follow-up removed
per-answer destination lookups and unnecessary projection copies, and moved
layout checks outside the loop over output columns.

## Machine and Datalog diagnostics

Five runs of each saved and current benchmark executable in alternating
order. Each measurement includes the work specified in the benchmark source.
The closure benchmark checks every expected row count.

| Diagnostic | Saved ms | Current ms |
| --- | ---: | ---: |
| 1M binds, dereferences and rollbacks | 6.75913 ± 0.08175 | 6.73542 ± 0.05533 |
| 20 probes over 4096 rows with 1 distinct key including projection and retry | 3.20658 ± 0.09324 | 3.18396 ± 0.09192 |
| 20 probes over 4096 rows with 256 distinct keys including projection and retry | 0.01758 ± 0.00083 | 0.01875 ± 0.00129 |
| 20 probes over 4096 rows with 4096 distinct keys including projection and retry | 0.00346 ± 0.00024 | 0.00312 ± 0.00034 |
| closure of 16-vertex ring | 1.25033 ± 0.04079 | 0.91371 ± 0.01133 |
| closure of 32-vertex ring | 6.28662 ± 0.18821 | 4.31796 ± 0.07767 |
| closure of 64-vertex ring | 39.92737 ± 0.67183 | 25.46671 ± 0.20475 |

## Loading and collection

```text
5 pairs after warmup. Median wall time, MAD and peak child RSS
compile       20000 saved       16.18 ms   0.17 MAD    22.73 MiB
compile       20000 current     16.09 ms   0.21 MAD    22.64 MiB
knowledge     20000 saved       18.54 ms   0.26 MAD    17.97 MiB
knowledge     20000 current     18.36 ms   0.10 MAD    17.78 MiB
compile      100000 saved       70.64 ms   0.32 MAD    84.84 MiB
compile      100000 current     71.47 ms   0.91 MAD    84.75 MiB
knowledge    100000 saved       84.31 ms   0.54 MAD    69.41 MiB
knowledge    100000 current     82.47 ms   0.47 MAD    66.58 MiB
nested        12000 saved       25.60 ms   0.23 MAD    22.50 MiB
nested        12000 current     25.10 ms   0.17 MAD    22.45 MiB
collect       12000 saved       26.94 ms   0.03 MAD    30.31 MiB
collect       12000 current     26.83 ms   0.20 MAD    30.27 MiB
groups         1200 saved        3.91 ms   0.02 MAD     5.86 MiB
groups         1200 current      3.80 ms   0.03 MAD     5.55 MiB
```

## End-to-end Prolog checks

```text
3 samples, 20000 facts. Median wall time, MAD and peak child RSS
startup      LAM             3.10 ms      0.33 MAD      2.78 MiB
startup      SWI            13.52 ms      2.31 MAD     11.09 MiB
compile      frontend       16.11 ms      0.00 MAD     22.64 MiB
knowledge    LAM            18.55 ms      0.22 MAD     17.78 MiB
knowledge    SWI            60.25 ms      0.45 MAD     15.56 MiB
database     LAM             3.45 ms      0.06 MAD      9.38 MiB
database     SWI            14.01 ms      0.36 MAD     12.61 MiB
meta         LAM             8.63 ms      0.04 MAD      4.84 MiB
meta         SWI            14.23 ms      0.07 MAD     12.41 MiB
text         LAM            11.92 ms      0.06 MAD      5.88 MiB
text         SWI            13.62 ms      0.20 MAD     12.06 MiB
domains      LAM             7.02 ms      0.09 MAD      3.59 MiB
domains      SWI            13.72 ms      0.08 MAD     12.11 MiB
closure      LAM             7.96 ms      0.11 MAD      6.19 MiB
closure      SWI            13.88 ms      0.19 MAD     12.09 MiB
pressure     LAM         20 collections during preflight
pressure     LAM             5.20 ms      0.07 MAD      5.77 MiB
pressure     SWI            16.76 ms      0.07 MAD     12.08 MiB
serial-2     LAM            11.28 ms      0.14 MAD      5.77 MiB
serial-2     SWI            34.16 ms      0.16 MAD     12.12 MiB
parallel-2   LAM             5.87 ms      0.09 MAD      5.78 MiB
parallel-2   SWI            17.54 ms      0.01 MAD     12.08 MiB
```

## Paired execution

```text
Median ± MAD in ms over 3 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.205 ±  0.000     0.193 ±  0.001     0.350 ±  0.017     0.846 ±  0.004      0.59x
queens(9) all              3.806 ±  0.014     3.651 ±  0.112     6.046 ±  0.012    15.657 ±  0.009      0.63x
queens(10) all            17.986 ±  0.054    17.516 ±  0.009    30.033 ±  0.014    76.835 ±  0.022      0.60x
nrev(30) x2000             9.077 ±  0.032     9.045 ±  0.040     9.491 ±  0.009    48.752 ±  0.024      0.96x
fib(24)                    5.442 ±  0.008     5.104 ±  0.052    10.172 ±  0.052    16.898 ±  0.197      0.54x
graph paths                0.093 ±  0.000     0.092 ±  0.002     0.115 ±  0.001     0.350 ±  0.002      0.82x
tree reflection            0.285 ±  0.003     0.298 ±  0.003     0.389 ±  0.003     1.151 ±  0.001      0.73x
relational join            0.052 ±  0.001     0.051 ±  0.001     0.068 ±  0.000     3.462 ±  0.011      0.77x
counter                    0.277 ±  0.000     0.282 ±  0.001     0.632 ±  0.071     2.748 ±  0.001      0.44x
typed counter              0.331 ±  0.001     0.330 ±  0.004     0.564 ±  0.017     2.931 ±  0.004      0.59x
fixed lookup               0.539 ±  0.000     0.549 ±  0.002     0.986 ±  0.003     3.949 ±  0.009      0.55x
varying lookup             0.571 ±  0.009     0.552 ±  0.001     1.087 ±  0.016     3.992 ±  0.015      0.53x
quicksort                  0.071 ±  0.000     0.073 ±  0.001     0.106 ±  0.002     0.329 ±  0.002      0.67x
boyer                      0.022 ±  0.000     0.021 ±  0.000     0.023 ±  0.000     0.093 ±  0.001      0.96x
derive                     0.003 ±  0.000     0.003 ±  0.000     0.003 ±  0.000     0.016 ±  0.000      0.92x
unify                      0.014 ±  0.000     0.014 ±  0.000     0.029 ±  0.001     0.096 ±  0.000      0.47x
tak                        1.993 ±  0.027     1.875 ±  0.018     2.226 ±  0.084     6.381 ±  0.002      0.90x
zebra                      0.012 ±  0.000     0.012 ±  0.000     0.015 ±  0.000     0.046 ±  0.001      0.78x
sendmore                   0.416 ±  0.006     0.389 ±  0.010     0.598 ±  0.016     1.559 ±  0.002      0.70x
flatten                    0.126 ±  0.000     0.124 ±  0.002     0.150 ±  0.002     0.417 ±  0.001      0.84x
sieve                      0.249 ±  0.002     0.265 ±  0.005     0.483 ±  0.010     1.040 ±  0.000      0.51x
poly_10                    0.239 ±  0.003     0.239 ±  0.003     0.321 ±  0.003     1.113 ±  0.003      0.74x
prover                     0.273 ±  0.001     0.272 ±  0.005     0.371 ±  0.000     1.577 ±  0.016      0.74x
chat_parser                0.001 ±  0.000     0.001 ±  0.000     0.001 ±  0.000     0.005 ±  0.000      0.64x
```

## Repeat measurements

The four closest SWI ratios from the full run were rechecked with
`./bin/benchmark 7 --no-scryer --filter "$NAME" --baseline "$SAVED_LAMC"`.
The ratios use unrounded measurements.

```text
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI    LAM/SWI
nrev(30) x2000             9.261 ±  0.139     9.007 ±  0.104     9.622 ±  0.052      0.96x
boyer                      0.023 ±  0.000     0.020 ±  0.001     0.023 ±  0.001      1.03x
derive                     0.003 ±  0.000     0.003 ±  0.000     0.003 ±  0.000      0.92x
tak                        2.015 ±  0.046     1.873 ±  0.021     2.091 ±  0.075      0.96x
```
