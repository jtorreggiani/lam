# Next phase: persistent indexes and reusable queries

Start from `adf0e56`. The goal is to load a knowledge graph once and
answer selective queries without rebuilding an executable representation
of every visible fact. **First measure repeated lookups and count index
builds.** Then make one immutable relation reusable across queries.
The design below is proposed work.

## Why start here

The [last graph experiment](GRAPH_OPTIMIZATION.md) cut the median time
for a 10,000,320-fact query from 15.20 to 7.95 seconds and peak memory
from 10.03 to 4.77 GiB. Load-only memory rose 2.4%. The wider Prolog
performance gate still failed. Preserve those results and compare future
changes against a freshly saved release.

The current [Datalog evaluator](../languages/datalog/src/lib.rs) shares
immutable rows. For each nonempty [join](../languages/datalog/src/join.rs)
it calls `load_facts`. The [compiler](../crates/lam-compiler/src/facts.rs)
streams one registration, head and return per visible row. The
[loader](../crates/lam-core/src/machine/heap.rs) constructs a new image
and [indexes](../crates/lam-core/src/machine/heap/index.rs). This happens
even when the next query changes only a bound key.

A local diagnostic on the candidate from the graph experiment measured
the following median process times. Each process loaded the facts once.
Each query used a different key and returned exactly one answer.

| Facts | One query | Two queries | Five queries | Estimated cost per additional query |
| ---: | ---: | ---: | ---: | ---: |
| 25,000 | 8.25 ms | 10.83 ms | 18.31 ms | 2.56 ms |
| 250,000 | 70.47 ms | 100.24 ms | 181.90 ms | 27.64 ms |

The additional cost grew roughly elevenfold for ten times as many facts.
This suggests repeated preparation dominates selective lookups. The
experiment did not isolate compilation, indexing, execution or output.

## First deliverable

Add a permanent repeated-query harness alongside [benchmark-graph](../bin/benchmark-graph).
Reproduce the diagnostic before changing the runtime.

1. Generate `record(i,i % 997).` with evaluated integers for each
   `i` from 0 through `N - 1`. Append 1, 2 or 5 queries of the form
   `?- record(k,Y).` using `k = (N - 1 - 3701*j) % N` for zero-based
   query number `j`. Verify every output line against `Y = k % 997.`
   with the remainder evaluated independently.
2. Use the existing reference sampler with one warmup and seven measured
   rounds. Reverse the order of query counts each round. Estimate marginal
   cost as the median of the paired differences `(T5 - T1) / 4`.
   Retain raw wall times, peak RSS, build and input hashes.
3. Add an in-process measurement on an already saturated database.
   Separate first preparation, repeated probes, answer projection and
   updates. In a separate diagnostic run count index builds, rows examined
   during preparation, candidates visited and answers emitted. Disable
   counters for timing.
4. Include misses, skewed keys, repeated variables, wide tuples and an
   independent multi-hop holdout. Test a small insertion between probes
   and a duplicate-only insertion.

## Implementation order

1. **Reuse relation indexes.** Start in [the table service](../crates/lam-runtime/src/tables.rs).
   Give an index a relation identity, indexed columns and a precise view
   of committed rows. Append-only tables can use row positions and frozen
   ranges. A full view, old prefix and new suffix can have different
   uniqueness properties. Never carry a uniqueness proof across views
   without validation. Start with safe invalidation, then measure extending
   indexes only for appended rows. Allocate indexes on demand.
2. **Separate query plans from execution state.** Reuse immutable structure
   across parameter values. Each execution owns its bindings, registers,
   trail and retry state. Preserve alias patterns and projection order.
   Never reuse machine-local atom IDs or clause addresses in another image
   without a validated mapping.
3. **Connect the shared VM to indexed rows.** Begin with a single bound
   column over flat ground facts. Return candidate positions from the
   index and perform full matching through shared unification. Keep the
   current path when preconditions fail. Use `Program::load` and the shared
   driver throughout. If new instructions prove necessary, update the
   specification, parser, display, dispatch, both layouts and round-trip
   tests together.
4. **Measure storage and planning next.** Track resident bytes per fact,
   including dictionaries and indexes. Evaluate compact scalar columns
   and use cardinality and key-frequency statistics to plan pure set
   joins. Revisit parallel evaluation or native compilation only after
   profiling the remaining costs.
5. **Extend incremental reasoning separately.** Preserve frozen-round
   publication and retry after failure. For future provenance and
   retractions, test multiple independent proofs and cycles losing their
   last external support against full recomputation.

## Acceptance criteria

- An unchanged relation builds a given index once. Subsequent selective
  probes do not scan or re-emit the entire relation. Confirm this with
  counters as well as timings. Report cold-start and memory costs.
- Existing and incremental answers agree with independent expectations.
  Live alternatives retain their snapshot through updates and forced
  collection. Preserve Prolog order, duplicates, cuts, errors and effects.
  Keep optional services out of plain queries.
- Follow [AGENTS.md](../AGENTS.md) and the [measurement protocol](PERFORMANCE.md).
  Run focused, bare, core, heap, workspace and release checks. Run bare
  and workspace tests sequentially or in separate target directories,
  since both can replace the same CLI executable.
- Repeat the [100K, 1M and 10M comparisons](GRAPH_OPTIMIZATION.md#reproduce),
  the full paired Prolog gate, loading and reference suites. Report every
  regression, noisy sample and failed gate. The earlier Boyer and SWI
  target misses remain part of the baseline record.
