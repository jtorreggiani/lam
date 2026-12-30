# LAM workspace measurements

The baseline was the uncommitted release build at the beginning of the
workspace migration, based on `c5cfef2`. Both releases used the same
benchmark scripts and workload sources on macOS arm64 with Rust 1.93.1,
SWI-Prolog 11.0.4 and Scryer 0.10.0. These are local observations.
Close medians can change order between runs.

| SHA-256 | Artifact |
| --- | --- |
| `6144770e28d682cbd3fa0ac49b4904020f26e5b627b1a4fdf0bb5278cec40a45` | Saved lamc |
| `0b0941ae0e185d7bf811b4c3a04f8388d5c3b4747ea098435d0c5d1776427a48` | Intermediate lamc |
| `a4f0e550f0f761916fc8fa9cb9668d66b26db1e13bddd666e539d55b108c6db7` | Workspace lamc |
| `0c7e5cfdb83380e1e8edc270b35c75b5ae22ea3cff8863a627f7f18c6b75b8c7` | Comparison script |
| `386c1b7ca73757839eb30e15367ca3ae3c5757c846cbc8cd5c70ee9977c14fb5` | Reference script |

## Findings

LAM recorded lower medians than SWI and Scryer on the 24 execution
workloads in the final run. Naive reverse changed rank against SWI across
builds and runs. Eight displayed medians increased relative to the saved
LAM build, including relational join (0.046 to 0.051 ms) and prover
(0.448 to 0.492 ms). Some differences are smaller than run-to-run variation.

In the end-to-end suite, loading and querying 20,000 facts took 21.82 ms
with LAM and 59.96 ms with SWI. LAM used 44.05 MiB of peak child RSS
versus 15.55 MiB for SWI. Meta-call times were effectively tied.
These measurements cover Prolog. The independent Datalog benchmark
measures saturation separately.

## Execution

`./bin/benchmark 5 --baseline "$baseline"` checks outputs before timing.
Each process pair runs with and without the timed goal. The reported
values remove startup and divide by the batch count. The baseline column
measures the change to LAM. The final column compares LAM with SWI.
Ratios use unrounded medians.

```text
Median ± MAD in ms over 5 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.188 ±  0.001     0.191 ±  0.000     0.342 ±  0.007     0.833 ±  0.008      0.55x
queens(9) all              3.564 ±  0.058     3.626 ±  0.026     6.065 ±  0.041    15.484 ±  0.092      0.59x
queens(10) all            17.318 ±  0.176    17.223 ±  0.208    29.756 ±  0.132    75.990 ±  0.125      0.58x
nrev(30) x2000             8.721 ±  0.090     9.015 ±  0.079     9.283 ±  0.051    48.914 ±  0.167      0.94x
fib(24)                    5.033 ±  0.038     5.008 ±  0.044     9.980 ±  0.031    16.929 ±  0.073      0.50x
graph paths                0.090 ±  0.001     0.087 ±  0.000     0.107 ±  0.007     0.344 ±  0.001      0.84x
tree reflection            0.265 ±  0.003     0.280 ±  0.007     0.375 ±  0.017     1.131 ±  0.022      0.71x
relational join            0.051 ±  0.001     0.046 ±  0.001     0.068 ±  0.004     3.454 ±  0.009      0.75x
counter                    0.278 ±  0.003     0.279 ±  0.002     0.556 ±  0.024     2.727 ±  0.015      0.50x
typed counter              0.324 ±  0.005     0.328 ±  0.004     0.575 ±  0.016     2.890 ±  0.009      0.56x
fixed lookup               0.544 ±  0.005     0.553 ±  0.003     1.026 ±  0.036     3.907 ±  0.012      0.53x
varying lookup             0.556 ±  0.010     0.550 ±  0.006     1.102 ±  0.015     4.076 ±  0.050      0.50x
quicksort                  0.073 ±  0.000     0.074 ±  0.003     0.111 ±  0.002     0.335 ±  0.002      0.66x
boyer                      0.021 ±  0.000     0.021 ±  0.001     0.022 ±  0.001     0.092 ±  0.001      0.95x
derive                     0.003 ±  0.000     0.003 ±  0.000     0.003 ±  0.000     0.016 ±  0.000      0.94x
unify                      0.015 ±  0.000     0.015 ±  0.000     0.030 ±  0.001     0.098 ±  0.002      0.49x
tak                        1.970 ±  0.098     1.938 ±  0.046     2.185 ±  0.084     6.377 ±  0.010      0.90x
zebra                      0.018 ±  0.001     0.018 ±  0.001     0.024 ±  0.001     0.074 ±  0.006      0.73x
sendmore                   0.555 ±  0.012     0.535 ±  0.034     0.871 ±  0.018     2.317 ±  0.165      0.64x
flatten                    0.191 ±  0.005     0.193 ±  0.009     0.234 ±  0.005     0.606 ±  0.036      0.82x
sieve                      0.430 ±  0.002     0.441 ±  0.021     0.744 ±  0.045     1.893 ±  0.050      0.58x
poly_10                    0.401 ±  0.020     0.436 ±  0.013     0.554 ±  0.022     1.904 ±  0.095      0.72x
prover                     0.492 ±  0.032     0.448 ±  0.016     0.665 ±  0.021     2.923 ±  0.096      0.74x
chat_parser                0.001 ±  0.000     0.001 ±  0.000     0.001 ±  0.000     0.006 ±  0.000      0.61x
```

## End-to-end workloads

`./bin/benchmark-reference 5` measures complete processes including
startup. The two-worker cases launch separate processes. Peak memory
is the largest individual child RSS. The compile row uses LAM alone.

```text
5 samples, 20000 facts. Median wall time, MAD and peak child RSS
startup      LAM             2.62 ms      0.32 MAD      2.80 MiB
startup      SWI            11.13 ms      1.30 MAD     11.09 MiB
compile      frontend       17.76 ms      0.30 MAD     33.23 MiB
knowledge    LAM            21.82 ms      0.31 MAD     44.05 MiB
knowledge    SWI            59.96 ms      0.34 MAD     15.55 MiB
database     LAM             3.55 ms      0.08 MAD      9.62 MiB
database     SWI            13.30 ms      0.08 MAD     12.59 MiB
meta         LAM            13.44 ms      0.14 MAD      5.30 MiB
meta         SWI            13.47 ms      0.24 MAD     12.41 MiB
text         LAM            11.24 ms      0.29 MAD      5.86 MiB
text         SWI            13.40 ms      0.15 MAD     12.08 MiB
domains      LAM            12.20 ms      0.14 MAD      3.78 MiB
domains      SWI            13.35 ms      0.13 MAD     12.11 MiB
closure      LAM             9.01 ms      0.16 MAD      6.66 MiB
closure      SWI            13.43 ms      0.07 MAD     12.09 MiB
pressure     LAM         20 collections during preflight
pressure     LAM             5.03 ms      0.04 MAD      5.84 MiB
pressure     SWI            16.17 ms      0.12 MAD     12.11 MiB
serial-2     LAM            10.06 ms      0.16 MAD      5.84 MiB
serial-2     SWI            32.21 ms      0.09 MAD     12.09 MiB
parallel-2   LAM             5.98 ms      0.11 MAD      5.84 MiB
parallel-2   SWI            17.26 ms      0.06 MAD     12.09 MiB
```

## Source loading check

The parser now borrows reader settings across a clause, including the
operator table. The compiler shares immutable head patterns with reflection
metadata and writes instructions into one buffer. To measure their combined
effect alongside the workspace migration before the register change, the reference harness's
`cases(20000)` and `sample` functions were run against both binaries.
One warmup pair was discarded and the execution order alternated over
seven measured pairs. Compile uses `--check` and knowledge uses `-x`
with a checked result.

```text
compile    saved       90.70 ms   0.85 MAD  30.78 MiB
compile    current     21.13 ms   0.41 MAD  33.23 MiB
knowledge  saved       92.47 ms   1.26 MAD  45.72 MiB
knowledge  current     26.14 ms   0.42 MAD  44.06 MiB
```

## Register clearing experiment

The following seven pairs compare selective invalidation with the
intermediate build, which cleared the entire unused portion of the register
bank on each retry. The compiler and workload were held constant. The
cursor API was subsequently adjusted to skip an already consumed answer.
The final comparison above uses the saved original baseline.

```text
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
relational join            0.053 ±  0.002     0.067 ±  0.003     0.068 ±  0.005     3.631 ±  0.120      0.77x
```

## Intermediate build

These results include the parser and assembler changes before the register
experiment. The nine-pair follow-ups below also used this build.

```text
Median ± MAD in ms over 5 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.205 ±  0.007     0.196 ±  0.003     0.341 ±  0.011     0.882 ±  0.041      0.60x
queens(9) all              3.785 ±  0.020     3.723 ±  0.058     6.151 ±  0.019    15.863 ±  0.037      0.62x
queens(10) all            18.218 ±  0.074    18.150 ±  0.395    30.302 ±  0.442    77.866 ±  0.098      0.60x
nrev(30) x2000            12.485 ±  0.937    11.764 ±  0.835    11.777 ±  0.371    64.914 ±  1.077      1.06x
fib(24)                    8.642 ±  0.099     8.583 ±  0.574    18.520 ±  1.589    26.050 ±  1.449      0.47x
graph paths                0.171 ±  0.003     0.155 ±  0.002     0.186 ±  0.005     0.618 ±  0.028      0.92x
tree reflection            0.497 ±  0.017     0.564 ±  0.034     0.698 ±  0.065     2.039 ±  0.087      0.71x
relational join            0.091 ±  0.004     0.072 ±  0.011     0.091 ±  0.012     6.496 ±  0.195      1.00x
counter                    0.333 ±  0.004     0.343 ±  0.012     0.650 ±  0.020     3.322 ±  0.093      0.51x
typed counter              0.399 ±  0.002     0.411 ±  0.014     0.684 ±  0.017     3.519 ±  0.036      0.58x
fixed lookup               0.684 ±  0.002     0.696 ±  0.004     1.229 ±  0.016     4.830 ±  0.008      0.56x
varying lookup             0.749 ±  0.116     0.727 ±  0.106     1.592 ±  0.259     4.721 ±  0.059      0.47x
quicksort                  0.091 ±  0.002     0.085 ±  0.002     0.126 ±  0.002     0.371 ±  0.002      0.72x
boyer                      0.024 ±  0.001     0.024 ±  0.001     0.025 ±  0.001     0.103 ±  0.000      0.96x
derive                     0.003 ±  0.000     0.003 ±  0.000     0.003 ±  0.000     0.018 ±  0.001      0.93x
unify                      0.028 ±  0.005     0.024 ±  0.001     0.055 ±  0.009     0.175 ±  0.011      0.50x
tak                        2.431 ±  0.048     2.335 ±  0.043     2.528 ±  0.066     7.947 ±  0.291      0.96x
zebra                      0.015 ±  0.001     0.014 ±  0.000     0.017 ±  0.000     0.054 ±  0.003      0.88x
sendmore                   0.480 ±  0.024     0.460 ±  0.004     0.673 ±  0.004     1.882 ±  0.022      0.71x
flatten                    0.148 ±  0.002     0.147 ±  0.006     0.206 ±  0.011     0.487 ±  0.012      0.72x
sieve                      0.351 ±  0.078     0.339 ±  0.083     0.683 ±  0.097     1.197 ±  0.014      0.51x
poly_10                    0.248 ±  0.003     0.238 ±  0.006     0.318 ±  0.006     1.127 ±  0.000      0.78x
prover                     0.272 ±  0.008     0.270 ±  0.003     0.378 ±  0.013     1.575 ±  0.013      0.72x
chat_parser                0.001 ±  0.000     0.001 ±  0.000     0.001 ±  0.000     0.005 ±  0.000      0.59x
```

```text
5 samples, 20000 facts. Median wall time, MAD and peak child RSS
startup      LAM             2.44 ms      0.19 MAD      2.81 MiB
startup      SWI             9.92 ms      0.41 MAD     11.09 MiB
compile      frontend       19.07 ms      0.18 MAD     33.23 MiB
knowledge    LAM            22.75 ms      0.31 MAD     44.06 MiB
knowledge    SWI            61.65 ms      0.01 MAD     15.58 MiB
database     LAM             3.79 ms      0.17 MAD      9.58 MiB
database     SWI            14.25 ms      0.16 MAD     12.59 MiB
meta         LAM            13.85 ms      0.19 MAD      5.27 MiB
meta         SWI            14.00 ms      0.21 MAD     12.41 MiB
text         LAM            12.88 ms      0.85 MAD      5.84 MiB
text         SWI            14.98 ms      0.69 MAD     12.09 MiB
domains      LAM            13.59 ms      0.11 MAD      3.77 MiB
domains      SWI            15.71 ms      0.23 MAD     12.11 MiB
closure      LAM            10.51 ms      0.31 MAD      6.64 MiB
closure      SWI            16.06 ms      0.91 MAD     12.08 MiB
pressure     LAM         20 collections during preflight
pressure     LAM             6.52 ms      0.19 MAD      5.88 MiB
pressure     SWI            19.38 ms      0.25 MAD     12.08 MiB
serial-2     LAM            12.49 ms      0.26 MAD      5.86 MiB
serial-2     SWI            38.42 ms      1.45 MAD     12.09 MiB
parallel-2   LAM             9.36 ms      0.20 MAD      5.86 MiB
parallel-2   SWI            25.38 ms      2.73 MAD     12.11 MiB
```

## Earlier run

The following three-sample measurements preceded the reader and assembly
changes. CPU speed and process startup varied substantially between runs.
Use the paired check above to compare source loading.

```text
Median ± MAD in ms over 3 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.194 ±  0.003     0.203 ±  0.001     0.357 ±  0.020     0.853 ±  0.002      0.54x
queens(9) all              3.682 ±  0.033     3.687 ±  0.019     6.097 ±  0.015    15.793 ±  0.005      0.60x
queens(10) all            17.917 ±  0.114    17.955 ±  0.008    30.458 ±  0.010    77.134 ±  0.097      0.59x
nrev(30) x2000             9.547 ±  0.136     9.231 ±  0.003     9.792 ±  0.030    49.853 ±  0.333      0.97x
fib(24)                    5.306 ±  0.047     5.285 ±  0.035    11.117 ±  0.049    17.117 ±  0.035      0.48x
graph paths                0.096 ±  0.002     0.090 ±  0.001     0.105 ±  0.001     0.350 ±  0.002      0.92x
tree reflection            0.299 ±  0.002     0.284 ±  0.006     0.408 ±  0.014     1.161 ±  0.000      0.73x
relational join            0.062 ±  0.001     0.044 ±  0.003     0.069 ±  0.000     3.531 ±  0.022      0.90x
counter                    0.290 ±  0.000     0.299 ±  0.003     0.579 ±  0.015     2.782 ±  0.013      0.50x
typed counter              0.339 ±  0.006     0.340 ±  0.001     0.571 ±  0.013     2.966 ±  0.007      0.59x
fixed lookup               0.577 ±  0.002     0.564 ±  0.002     1.004 ±  0.015     3.989 ±  0.001      0.57x
varying lookup             0.979 ±  0.069     1.063 ±  0.042     1.727 ±  0.149     6.528 ±  0.356      0.57x
quicksort                  0.118 ±  0.001     0.107 ±  0.016     0.173 ±  0.012     0.506 ±  0.007      0.68x
boyer                      0.037 ±  0.002     0.040 ±  0.002     0.039 ±  0.000     0.155 ±  0.007      0.95x
derive                     0.005 ±  0.000     0.005 ±  0.000     0.005 ±  0.000     0.032 ±  0.001      0.87x
unify                      0.032 ±  0.001     0.042 ±  0.008     0.075 ±  0.010     0.325 ±  0.014      0.43x
tak                        4.450 ±  1.025              noisy              noisy    14.963 ±  0.007          —
zebra                      0.024 ±  0.001     0.022 ±  0.000     0.029 ±  0.000     0.087 ±  0.000      0.82x
sendmore                   0.699 ±  0.021     0.686 ±  0.016     1.005 ±  0.000     2.719 ±  0.009      0.70x
flatten                    0.193 ±  0.000     0.195 ±  0.000     0.249 ±  0.003     0.648 ±  0.002      0.77x
sieve                      0.407 ±  0.002     0.387 ±  0.004     0.760 ±  0.008     1.609 ±  0.004      0.54x
poly_10                    0.375 ±  0.004     0.371 ±  0.000     0.495 ±  0.001     1.712 ±  0.016      0.76x
prover                     0.486 ±  0.019     0.450 ±  0.022     0.617 ±  0.013     2.973 ±  0.020      0.79x
chat_parser                0.001 ±  0.000     0.001 ±  0.000     0.002 ±  0.000     0.009 ±  0.000      0.60x
```

```text
3 samples, 20000 facts. Median wall time, MAD and peak child RSS
startup      LAM             4.15 ms      0.36 MAD      2.80 MiB
startup      SWI            15.99 ms      0.03 MAD     11.09 MiB
compile      frontend      124.76 ms      1.25 MAD     41.89 MiB
knowledge    LAM           144.93 ms      0.82 MAD     50.11 MiB
knowledge    SWI           104.12 ms      0.79 MAD     15.56 MiB
database     LAM             6.19 ms      0.08 MAD      9.86 MiB
database     SWI            23.04 ms      0.14 MAD     12.61 MiB
meta         LAM            22.34 ms      0.41 MAD      5.25 MiB
meta         SWI            22.53 ms      0.12 MAD     12.41 MiB
text         LAM            21.14 ms      1.84 MAD      5.86 MiB
text         SWI            22.62 ms      0.05 MAD     12.08 MiB
domains      LAM            20.46 ms      0.16 MAD      3.78 MiB
domains      SWI            23.17 ms      0.10 MAD     12.00 MiB
closure      LAM            15.41 ms      0.46 MAD      6.48 MiB
closure      SWI            22.94 ms      0.20 MAD     12.08 MiB
pressure     LAM         20 collections during preflight
pressure     LAM             9.11 ms      0.15 MAD      5.84 MiB
pressure     SWI            27.47 ms      0.02 MAD     12.09 MiB
serial-2     LAM            17.94 ms      0.04 MAD      5.84 MiB
serial-2     SWI            54.95 ms      0.13 MAD     12.08 MiB
parallel-2   LAM            10.12 ms      0.14 MAD      5.84 MiB
parallel-2   SWI            28.09 ms      0.16 MAD     12.11 MiB
```

## Follow-up for nrev

```text
Median ± MAD in ms over 9 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
nrev(30) x2000            11.825 ±  0.679    11.798 ±  1.291    12.574 ±  1.097    65.761 ±  3.389      0.94x
```

## Follow-up for relational join

```text
Median ± MAD in ms over 9 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
relational join            0.121 ±  0.005     0.086 ±  0.006     0.133 ±  0.019     6.618 ±  0.362      0.91x
```
