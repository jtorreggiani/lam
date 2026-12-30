# Streaming loader measurements

Local release builds on macOS arm64 using Rust 1.93.1, SWI-Prolog 11.0.4
and Scryer 0.10.0. The saved baseline includes the uncommitted workspace
migration based on `c5cfef2`. The original comparison scripts and workload sources match the saved
copies byte for byte. The new loading script uses the existing reference
sampler for additional paired experiments.

| Artifact | SHA-256 |
| --- | --- |
| Saved lamc | `a4f0e550f0f761916fc8fa9cb9668d66b26db1e13bddd666e539d55b108c6db7` |
| Current lamc | `40075adef9cfd5cc18a54b4000c925294803c1c4fe1fbc4df9ff1b8ce47ab90f` |
| bin/benchmark-loading | `4321ff4dcb48a7d72869ffc52482ad06d3075e34f3cd34e9ffd84103544b43e3` |
| bin/benchmark | `0c7e5cfdb83380e1e8edc270b35c75b5ae22ea3cff8863a627f7f18c6b75b8c7` |
| bin/benchmark-reference | `386c1b7ca73757839eb30e15367ca3ae3c5757c846cbc8cd5c70ee9977c14fb5` |

## Findings

On 20,000 facts the paired peak RSS fell from 44.03 MiB to 17.97 MiB
(59% lower). In the separate SWI comparison LAM used 17.97 MiB and SWI
used 15.47 MiB, putting LAM 16% higher on this workload. On 100,000 facts
the saved and current LAM builds used 169.64 and 69.41 MiB respectively.
The 100,000-fact timing difference is small relative to the variation.

The checked collection workload took 45.97 ms versus 170.62 ms for the
saved build. Nested grouping took 8.89 ms versus 134.97 ms. Both cases
verify complete results. A large answer list still requires memory
proportional to the answers returned.

In the three-pair execution suite LAM had lower medians than SWI on 23
of 24 rows and Scryer on all 24. Boyer rounded to a tie against SWI.
Ten displayed medians were higher than the saved LAM build. The repeat
measurements below show why a single ranking is insufficient.

## Changes

The assembler counts instructions before emission. A replayable compiler
plan lets the loader consume clauses in order, without an intermediate
instruction vector for eligible programs. Registration records feed the
predicate table directly. The executable image retains the original
relative offsets and rebases absolute addresses. General programs still
materialize their instructions and host metadata.

The Prolog reader uses UTF-8 cursor lookahead, unit identifiers and a
completion order for separately loaded sources. Includes share their
owner. Parsed terms are released as their IR counterparts become available.
The general VM stores pointers per program counter and allocates payloads
only for arithmetic instructions and resolved call sites. Each nested search
temporarily owns the program, caches, host and catalog. The parent keeps
its own registers, continuations and variable state. Only answer graphs
need to cross the search boundary for each successful answer.

## Controlled checks

The initial loader experiments ran `./bin/benchmark-reference 3`. The
last two measurements used five samples. The table shows
peak child RSS for loading a 20,000-fact source and running its probes.
These cumulative measurements help distinguish the sources of memory
pressure. Timings can vary with other activity on the machine.

| Build | Peak RSS (MiB) |
| --- | ---: |
| Saved workspace | 44.05 |
| Exact image sizing, compact registration and incremental lowering | 28.05 |
| Plus UTF-8 scanning and unit IDs | 25.16 |
| Plus streaming immediate execution | 18.55 |
| Token and AST ownership changes | 17.94 |
| Final build with isolated searches and smaller caches | 17.97 |

## Paired loading results

Run `./bin/benchmark-loading 5 --baseline "$baseline"` with a separate
saved release executable. Five measured pairs followed one warmup pair.
Binary order alternated. Timings include startup. Compile rows run
`--check` and construct the serialized image. Knowledge rows use `-x`
to load and execute the same inputs. Each row reports median wall time,
median absolute deviation and median peak child RSS.

The two nested-term workloads share 12,000 source-ordered facts with
repeated keys. The first probes the last matching row by retrying earlier
matches. The second uses `findall/3` and checks all 145 results against
the expected list. A separate 1,200-fact workload nests `setof/3` inside
`findall/3` and checks each group's key, contents and ordering.


```text
5 pairs after warmup. Median wall time, MAD and peak child RSS
compile       20000 saved       54.33 ms   2.07 MAD    33.23 MiB
compile       20000 current     44.95 ms   0.17 MAD    22.72 MiB
knowledge     20000 saved       69.11 ms   1.20 MAD    44.03 MiB
knowledge     20000 current     50.36 ms   0.87 MAD    17.97 MiB
compile      100000 saved      197.00 ms   6.50 MAD   157.86 MiB
compile      100000 current    162.50 ms   0.98 MAD    84.84 MiB
knowledge    100000 saved      181.90 ms  24.36 MAD   169.64 MiB
knowledge    100000 current    157.44 ms  18.14 MAD    69.41 MiB
nested        12000 saved       43.46 ms   0.29 MAD    41.59 MiB
nested        12000 current     39.30 ms   0.13 MAD    22.52 MiB
collect       12000 saved      170.62 ms  18.81 MAD    71.09 MiB
collect       12000 current     45.97 ms   4.96 MAD    30.31 MiB
groups         1200 saved      134.97 ms   1.20 MAD     9.97 MiB
groups         1200 current      8.89 ms   0.52 MAD     5.86 MiB
```

## Earlier loading experiment

Seven measured pairs before the cache and nested-search changes used
the same loading and nested-term inputs. The earlier collector probe
checked only the first three list elements. Its regression prompted
the investigation into per-answer copying. CPU speeds varied across
runs. Compare each build to the paired baseline in the same experiment.

```text
compile       20000 saved      100.71 ms   2.61 MAD    33.23 MiB
compile       20000 current     86.63 ms   0.81 MAD    22.72 MiB
knowledge     20000 saved      124.66 ms   1.72 MAD    44.05 MiB
knowledge     20000 current    106.67 ms   4.41 MAD    17.94 MiB
compile      100000 saved      521.86 ms  20.10 MAD   157.86 MiB
compile      100000 current    410.76 ms  24.48 MAD    84.83 MiB
knowledge    100000 saved      103.99 ms   0.33 MAD   169.62 MiB
knowledge    100000 current     85.93 ms   0.43 MAD    69.38 MiB
nested        12000 saved       29.03 ms   0.18 MAD    41.58 MiB
nested        12000 current     26.02 ms   0.21 MAD    22.47 MiB
reflect       12000 saved      101.54 ms   0.22 MAD    61.06 MiB
reflect       12000 current    101.80 ms   0.41 MAD    65.59 MiB
```

## Full comparison

`./bin/benchmark 3 --baseline "$baseline"` measures paired processes and
subtracts startup. The baseline column is the saved LAM build. LAM/SWI
uses unrounded medians. Small differences within the displayed deviations
should be treated as inconclusive.

```text
Median ± MAD in ms over 3 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
queens(12) first           0.421 ±  0.017     0.420 ±  0.006     0.764 ±  0.011     1.878 ±  0.006      0.55x
queens(9) all              8.453 ±  0.023     8.202 ±  0.050    14.060 ±  0.280    40.758 ±  0.334      0.60x
queens(10) all            39.483 ±  0.049    39.555 ±  0.133    66.811 ±  0.284   169.872 ±  0.838      0.59x
nrev(30) x2000            20.312 ±  0.022    19.705 ±  0.044    21.796 ±  0.157   111.704 ±  1.537      0.93x
fib(24)                   12.174 ±  0.117    11.909 ±  0.036    24.885 ±  0.230    39.970 ±  0.003      0.49x
graph paths                0.232 ±  0.001     0.235 ±  0.001     0.244 ±  0.013     0.975 ±  0.023      0.95x
tree reflection            0.664 ±  0.008     0.595 ±  0.005     0.944 ±  0.037     2.606 ±  0.079      0.70x
relational join            0.116 ±  0.001     0.120 ±  0.014     0.154 ±  0.004     8.196 ±  0.006      0.75x
counter                    0.639 ±  0.002     0.653 ±  0.004     1.235 ±  0.053     6.669 ±  0.024      0.52x
typed counter              0.742 ±  0.006     0.757 ±  0.009     1.318 ±  0.010     6.816 ±  0.030      0.56x
fixed lookup               1.227 ±  0.001     1.232 ±  0.028     2.198 ±  0.063     8.738 ±  0.040      0.56x
varying lookup             1.716 ±  0.469     1.634 ±  0.335     2.792 ±  0.225     9.936 ±  0.821      0.61x
quicksort                  0.179 ±  0.015     0.178 ±  0.010     0.258 ±  0.006     0.788 ±  0.006      0.70x
boyer                      0.045 ±  0.002     0.049 ±  0.000     0.045 ±  0.002     0.218 ±  0.004      1.00x
derive                     0.006 ±  0.000     0.006 ±  0.000     0.007 ±  0.001     0.038 ±  0.000      0.86x
unify                      0.028 ±  0.000     0.033 ±  0.000     0.065 ±  0.001     0.228 ±  0.001      0.43x
tak                        4.270 ±  0.071     4.327 ±  0.062     4.419 ±  0.177    14.895 ±  0.764      0.97x
zebra                      0.025 ±  0.001     0.026 ±  0.001     0.036 ±  0.002     0.103 ±  0.000      0.70x
sendmore                   0.824 ±  0.017     0.923 ±  0.028     1.321 ±  0.031     3.722 ±  0.094      0.62x
flatten                    0.292 ±  0.013     0.280 ±  0.009     0.380 ±  0.012     1.000 ±  0.009      0.77x
sieve                      0.578 ±  0.005     0.567 ±  0.008     1.095 ±  0.061     2.532 ±  0.030      0.53x
poly_10                    0.557 ±  0.004     0.544 ±  0.002     0.754 ±  0.011     2.521 ±  0.029      0.74x
prover                     0.576 ±  0.004     0.601 ±  0.011     0.836 ±  0.030     3.697 ±  0.085      0.69x
chat_parser                0.002 ±  0.000     0.002 ±  0.000     0.003 ±  0.000     0.012 ±  0.000      0.66x
```

## Reference workloads

`./bin/benchmark-reference 5` includes process startup. The two-worker
measurements launch separate processes.

```text
5 samples, 20000 facts. Median wall time, MAD and peak child RSS
startup      LAM             7.32 ms      0.78 MAD      2.83 MiB
startup      SWI            26.71 ms      1.16 MAD     10.98 MiB
compile      frontend       45.45 ms      0.55 MAD     22.72 MiB
knowledge    LAM            57.41 ms      6.31 MAD     17.97 MiB
knowledge    SWI           229.08 ms     18.52 MAD     15.47 MiB
database     LAM            11.81 ms      0.55 MAD      9.38 MiB
database     SWI            40.03 ms      0.45 MAD     12.44 MiB
meta         LAM            24.72 ms      1.12 MAD      5.28 MiB
meta         SWI            37.62 ms      1.63 MAD     12.27 MiB
text         LAM            32.21 ms      0.90 MAD      5.89 MiB
text         SWI            38.25 ms      1.62 MAD     11.94 MiB
domains      LAM            19.08 ms      0.32 MAD      3.66 MiB
domains      SWI            38.64 ms      0.90 MAD     12.22 MiB
closure      LAM            20.97 ms      0.74 MAD      6.83 MiB
closure      SWI            39.16 ms      1.53 MAD     12.20 MiB
pressure     LAM         20 collections during preflight
pressure     LAM            12.86 ms      0.35 MAD      5.80 MiB
pressure     SWI            42.17 ms      0.75 MAD     12.19 MiB
serial-2     LAM            24.12 ms      0.43 MAD      5.80 MiB
serial-2     SWI            78.35 ms      1.57 MAD     12.11 MiB
parallel-2   LAM            12.73 ms      0.32 MAD      5.80 MiB
parallel-2   SWI            38.35 ms      0.51 MAD     12.09 MiB
```

## Focused repeats

Boyer had a higher LAM median than SWI on repeat, with a difference
comparable to the sample variation. Naive reverse beat SWI on both runs
while consistently taking about 3% longer than the saved build. The tree
reflection difference against the saved build narrowed from 11.6% to 1.3%
on repeat, within the observed variability. All repeats use the same
candidate and baseline as the full comparison.

```text
Median ± MAD in ms over 9 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
boyer                      0.054 ±  0.003     0.050 ±  0.004     0.051 ±  0.005     0.203 ±  0.036      1.07x
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
nrev(30) x2000            20.749 ±  0.146    20.102 ±  0.302    21.456 ±  0.106   116.498 ±  1.191      0.97x
Median ± MAD in ms over 7 paired samples, startup subtracted
workload                              LAM           Baseline                SWI             Scryer    LAM/SWI
tree reflection            0.646 ±  0.086     0.638 ±  0.053     0.877 ±  0.170     2.575 ±  0.042      0.74x

```
