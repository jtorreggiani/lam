# Relation storage and the cost of inference

For a worked example, run `cargo run -- examples/ontology.dl`. The puffin
reaches the animal class through two parents. Set semantics give one answer.
Property ranges also imply that the cliff is a site. The last query prints
`false.` because the rules cannot derive that fern is an animal. This is a
query result for this database. It supplies no evidence for a negative fact
in an open-world ontology.

The [integration test](../languages/datalog/tests/relations.rs) then adds a
new specimen and a cycle to the hierarchy without resetting the database.
This example covers a positive, function-free rule fragment. It makes no
claim to implement OWL or complete RDF semantics.

## What changed

- **Store each accepted row once.** The old table cloned each incoming row
  into a hash set, including unsuccessful duplicate insertions. The new
  hash table holds row positions. Append-only storage keeps them valid
  through vector growth. Equality still checks the complete row, even if
  hashes collide. A table can now store a value that has no Rust `Clone`
  implementation. A failed round still drops its pending set before it
  publishes anything. The index would need a different design for deletion
  or compaction.
- **Check all inputs before building clauses.** An empty relation makes a
  pure conjunction empty. The planner checks the actual old, changed or
  full view for each position first. A future insertion can wake the same
  rule again. This shortcut would be unsound for arbitrary Prolog goals
  with effects, errors or divergence.
- **Keep choice and enumeration separate.** Prolog labeling selects one
  domain, then enumerates its values outside the condition of the if-then-else.
  This preserves the original traversal order and the public `fd_split/2`
  behavior. A separate check compared 48 seeded combinations of three
  domains, inequalities and disequalities against exhaustive Cartesian
  products on both LAM and SWI, including order and unsatisfiable cases.
- **Unify explicit index lookup.** Single and composite keys now use one
  lookup and snapshot procedure. The single-key call uses a slice without
  a temporary vector. Retry still sees the addresses present at invocation.
  The Rust API now reports an empty register list as invalid, matching
  the parser's precondition.
- **Keep serialized text round-trippable.** Both initial whitespace and
  comma separators use the same scanner. A terminating backslash in a
  numeric escape cannot hide the closing quote. Tests execute the decoded
  instruction stream through the shared loader.

## Where further work is likely to pay off

1. **Measure image construction per frozen join.** A nonempty join still
   creates a clause per visible fact and copies the terms into the IR.
   Count rows copied, lowering time, probes and answers separately for
   sparse updates, skewed keys, and wide relations. Experiment with sharing
   immutable row payloads through the existing loader. Keep the current
   slice API and measure the cost of extra indirection for small tables.
   Never reuse uniqueness evidence after the view changes.
2. **Define proof identity before adding explanations.** Two routes to
   `animal` justify the same fact. An optional explanation store could
   associate a fact ID with rule and premise IDs. Test multiple derivations,
   cycles, and rollback of a failed round. Avoid enumerating all proof
   paths through cycles. Keep the cost out of ordinary queries.
3. **Keep truth and search contracts explicit.** The positive table service
   cannot retract conclusions. A mutable ontology needs support tracking
   or recomputation with a defined snapshot boundary. Test any incremental
   deletion algorithm against full recomputation, including cycles that
   lose their final external support. Preserve Prolog's ordered duplicates,
   cuts and exceptions separately.
4. **Reduce the risk of changing the VM.** Tagged lowering, dispatch,
   output and collection share a large implementation in
   [heap.rs](../crates/lam-core/src/machine/heap.rs). Separate the
   load-time code first. Compare the ordered answers of generated small
   modules through both eligible and general forms, including serialized
   input and forced collections with live choices. Keep one public loader.

## Measurement method

Ordinary release builds on macOS arm64 with Rust 1.93.1, SWI-Prolog
11.0.4 and Scryer 0.10.0. The saved build used the checkout at
`30b8c7a3895c70f0756c47e08b44992d544e680b` with existing network example,
test and documentation edits. The final candidate used a copy of that
snapshot plus the machine, runtime and Datalog changes to isolate concurrent
frontend edits. Both use default features, fat LTO, one codegen unit,
abort on panic and no additional Rust flags.

| Release | SHA-256 |
| --- | --- |
| Saved | `54752ca5dbf2428bd1e42ee3fa1fe99da135472dcda87f055a553d0ff80f4b53` |
| Candidate | `3fda25aab7408cc4613fd325959a3766658ef3a62264049061dc9cf29315978e` |

The table experiment inserts four passes of 250,000 vectors of four
unsigned 64-bit values, with columns `i`, `i % 31`, `i % 7` and `i % 1000`.
It checks the final length and insertion order. The same standalone Rust
driver was linked to each release library with `-C opt-level=3 -C panic=abort`.
Wall time includes process startup and teardown. The new
`cargo bench -p lam-runtime --bench table` diagnostic also checks each
insertion result and reports individual passes, so its internal timings
cover a different interval.

The ring diagnostic uses the unchanged Datalog bench. It excludes parsing
and checks each closure's cardinality. The two additional CLI workloads
include parsing and printing. Each uses 20,000 `kind(iN,cK)` facts with
K equal to N modulo 100. The first joins them with an absent relation and
must print exactly `false.`. The taxonomy holdout adds 100 class-to-group
edges by class number modulo 10 and a recursive inheritance rule. It checks
all 2,000 sorted answers for group 4 against independently generated text.
Each diagnostic uses a warmup pair and seven measured pairs in alternating
order. Peak resident memory comes from child process resource usage.

The full comparison uses the unchanged `bin/benchmark` harness with
`7 --gate --baseline` and `--candidate`. It exercises Prolog execution.
It cannot establish the speed of Datalog or isolate a change to an external
Prolog library. The separate loading comparison uses five measured pairs.

## Results

Time is the median ± median absolute deviation in milliseconds. Memory is
median peak RSS in MiB. The three rings run in one process, so only that
process has a memory measurement.

| Workload | Saved time | Candidate time | Saved MiB | Candidate MiB |
| --- | ---: | ---: | ---: | ---: |
| One million insert attempts | 65.721 ± 1.522 | 42.772 ± 1.026 | 51.06 | 28.53 |
| 16-vertex closure | 0.971 ± 0.018 | 0.925 ± 0.023 | | |
| 32-vertex closure | 4.474 ± 0.058 | 4.186 ± 0.025 | | |
| 64-vertex closure | 25.191 ± 0.168 | 24.658 ± 0.121 | | |
| Entire ring process | 32.645 ± 0.234 | 31.795 ± 0.042 | 8.47 | 7.70 |
| Empty second input | 8.681 ± 0.126 | 6.882 ± 0.054 | 16.92 | 7.20 |
| Taxonomy holdout | 41.401 ± 0.771 | 39.748 ± 0.328 | 49.88 | 46.89 |

The insertion result applies to heap-backed rows. Small inline values
may see less benefit or extra cost from indirect comparisons. The 4% drop
in median taxonomy time is much smaller than the 35% drop for insertion
alone. A profile separating compilation from joins would help identify
the remaining cost. These runs do not isolate a labeling speedup.

### Prolog execution

The following comparison reports changes in median time from the saved
release. Positive percentages indicate slower runs. Engine ratios divide
candidate time by the other engine's time. The gate requires both median
and paired thresholds, so a favorable median alone can still fail.

| Workload | Change vs saved | LAM/SWI | LAM/Scryer |
| --- | ---: | ---: | ---: |
| queens(12) first | +3.45% | 0.599 | 0.238 |
| queens(9) all | +5.92% | 0.640 | 0.247 |
| queens(10) all | +5.55% | 0.622 | 0.243 |
| nrev(30) x2000 | +0.28% | 0.957 | 0.185 |
| fib(24) | +0.47% | 0.507 | 0.312 |
| graph paths | +0.62% | 0.919 | 0.269 |
| tree reflection | -3.87% | 0.669 | 0.235 |
| relational join | -2.78% | 0.836 | 0.014 |
| counter | +2.85% | 0.506 | 0.104 |
| typed counter | +3.63% | 0.587 | 0.118 |
| fixed lookup | +1.50% | 0.581 | 0.143 |
| varying lookup | +2.11% | 0.521 | 0.142 |
| quicksort | +0.35% | 0.659 | 0.215 |
| boyer | -1.16% | 0.961 | 0.233 |
| derive | -0.03% | 0.889 | 0.176 |
| unify | +0.60% | 0.475 | 0.141 |
| tak | -7.16% | 0.846 | 0.291 |
| zebra | +0.88% | 0.784 | 0.265 |
| sendmore | +1.68% | 0.704 | 0.265 |
| flatten | -0.01% | 0.823 | 0.301 |
| sieve | +6.01% | 0.548 | 0.257 |
| poly_10 | +0.21% | 0.736 | 0.212 |
| prover | +1.46% | 0.723 | 0.170 |
| chat_parser | -0.94% | 0.625 | 0.145 |

**The gate failed.** All engines returned valid results and all medians
were available. Seventeen of 24 median times increased. The four failures
against the saved release were queens(12) first, queens(9) all, queens(10)
all and sieve. Only 3, 2, 3 and 3 of their respective seven pairs met the
1.05 limit. The SWI target of 0.80 failed for nrev, graph paths, relational
join, Boyer, derive, tak, zebra and flatten. Zebra missed the paired
criterion despite its median. An intermediate build before the VM cleanup
missed the same SWI targets except flatten and had no baseline gate misses.
This comparison cannot attribute the changes to an individual edit.

The loading check showed two slower medians. Compiling 100,000 facts
went from 71.73 to 72.12 ms and the nested case went from 24.88 to
25.23 ms. The other five loading medians decreased. Peak RSS increased by
at most 0.06 MiB in that comparison. The three-sample reference run passed
its correctness checks, including 20 collections in the live-choice
preflight. The candidate used 17.83 MiB on its 20,000-fact knowledge
query versus 15.58 MiB for SWI.

A second seven-pair run restricted to the four baseline misses measured
+3.50%, +6.68%, +5.40% and +4.68% in the same order. The two exhaustive
queens cases still exceeded the threshold. The first-answer and sieve
cases met it in four pairs each. These repeats leave the original failed
gate in place. Profile the shared retry and dispatch paths before treating
this change set as an execution performance improvement.
