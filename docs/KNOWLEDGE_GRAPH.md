# Knowledge graph baseline

The [benchmark](../bin/benchmark-graph) generates a synthetic Datalog graph
of 250,000 observations with four facts each (species, site, observer and
quality). Another 320 edges connect 256 species to 32 families and eight
orders. Every eighth species has a second path to its order. Recursive
inheritance produces 500,000 additional distinct memberships. The query
joins membership in order zero with quality one, site and observer.

The source has 1,000,320 facts and occupies 19,107,874 bytes. The harness
computes the expected observation IDs directly from their residues modulo
3 and 256. It checks all 10,422 projected lines byte for byte, including
sort order and duplicate elimination. It rejects stderr and nonzero exits.

## Reproduce

Save the current release before changing the engine. Run both executables
against the same generated source with the same harness.

```sh
cargo build --locked --release --bin lamc
cp target/release/lamc target/lamc-graph-baseline
# After changing the engine
bin/benchmark-graph 7 --baseline target/lamc-graph-baseline --json target/graph.json
```

Omit `--baseline` to record one build. Use `--candidate PATH` to reuse an
existing binary and `--observations 25000` for the smaller comparison.
The script uses Python 3 on macOS or Linux and the reference harness's
120-second per-process timeout. Allow more than 1.2 GiB of free memory
for the default size. Larger graphs may require substantially more.

## Measurements

Ordinary locked release builds of parent `d417ff5` and current `3a8e7ed`,
Rust 1.93.1 on macOS arm64. Each case runs a warmup pair followed by seven
measured pairs with alternating launch order. Values are median wall time
± median absolute deviation in milliseconds and median peak child RSS in
MiB. Source generation and output validation are outside the timer.

| Facts | Case | Parent ms | Current ms | Parent MiB | Current MiB |
| ---: | --- | ---: | ---: | ---: | ---: |
| 100,320 | Load | 27.09 ± 0.46 | 23.43 ± 0.94 | 28.95 | 18.11 |
| 100,320 | Full query | 119.60 ± 0.55 | 116.64 ± 1.29 | 134.77 | 116.17 |
| 1,000,320 | Load | 305.66 ± 4.91 | 369.74 ± 6.09 | 291.56 | 163.17 |
| 1,000,320 | Full query | 1410.36 ± 10.74 | 1489.91 ± 6.24 | 1206.42 | 1022.97 |

Load runs `--check`, which reads and parses source, checks rule safety and
inserts facts. Full query runs `-x`, including loading, saturation, query
execution, sorting and printing. Each sample starts a fresh process.
Subtracting these medians would not isolate inference.

The smaller graph showed lower median times, with some variability
including a 131.68 ms full query. The million-fact graph exposed a
regression in all seven pairs. Loading took 21.0% longer with 44.0% less
peak memory. The full query took 5.6% longer with 15.2% less peak memory.

A second seven-pair run confirmed the slowdown in every pair. Load went
from 303.82 ± 12.46 to 367.97 ± 14.59 ms and full query from
1415.27 ± 17.37 to 1509.50 ± 14.79 ms. Peak RSS changed by less than
0.1 MiB between runs for each case and binary. The [raw samples and
checksums](knowledge-graph-results.json) preserve both runs.

Use both sizes when evaluating changes. Profile insertion and hash table
growth first because the slowdown is already visible during loading.
Measure nonempty join preparation separately before attributing the rest
of the cost to the compiler. These measurements cover a uniform synthetic
graph with shallow inheritance. Skewed real data, deep hierarchies and
incremental updates need separate workloads.
