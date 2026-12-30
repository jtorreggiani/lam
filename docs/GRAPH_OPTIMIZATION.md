# Loading and joining immutable facts

The [graph baseline](KNOWLEDGE_GRAPH.md) exposed a slowdown on large
relations. This experiment compares the saved release at `3a8e7ed`
with a build that keeps immutable rows across rule activations and
changes how the loader represents ground facts. Both run through
`Program::load` and the shared answer cursor.

## Where the work went

- A growing hash table used to hash the full payload of stored rows
  again. An append-only vector now keeps one 64-bit hash per accepted
  row. A collision still requires equality of the complete row. A test
  counts calls to `Hash` across growth and duplicates. Another test uses
  non-cloneable values that all have the same hash.
- The Datalog parser shares atom text and relation indicators within a
  parse. An indicator includes arity. Separate insertions compare by
  value, so they need no global symbol registry. The interning table
  costs memory while parsing, especially for mostly unique atoms.
- Tables hold immutable `Rc<[Term]>` rows. Use `Database::shared_rows`
  for a borrowed slice of those handles. The original `rows` API
  materializes a vector view on demand, retaining a second copy for
  that relation until it changes. Large embedding applications should
  prefer the shared view. The CLI measurements below never call `rows`.
- A frozen join passes groups of rows to the compiler. Each row
  contributes one registration and two executable instructions, a
  zero-local head and a return. Streams and fallback materialization
  share the same generator. Regression tests compare the sequence with
  ordinary module assembly, including empty groups, repeated predicates,
  duplicate rows and an atom that requires general execution.
- The tagged loader stores up to four immediate values inline in the
  instruction array. Wider scalar facts use a shared slice. This requires
  a zero-local head of integers or atoms immediately followed by a return.
  The return keeps its address. Variables, compounds and rules retain
  the ordinary head matcher. Both kinds of head delimit register
  allocation and provide index keys and retry widths.

The compiler still prepares an executable image and indexes for each
join. Sharing rows removes the intermediate clause objects. It does
not allow a plan to reuse a uniqueness proof from another frozen view.

## Diagnostics

On the million-fact input, five alternating load-only pairs measured
318.58 ms for the saved build and 194.43 ms with cached hashes in the
index buckets. Median peak RSS increased from 163.16 to 181.56 MiB.
A subsequent comparison added parser interning and shared row storage.
Load time fell from 184.61 to 154.22 ms and memory rose from 181.56 to
182.94 MiB. These are separate paired comparisons with different
starting times.

The last storage experiment compared per-bucket hashes with a separate
contiguous hash vector. Median load time rose from 148.46 to 151.18 ms,
while peak RSS fell from 182.95 to 169.98 MiB. The final build uses the
vector to avoid reserving a full hash for every unoccupied bucket.

A one-pair diagnostic including query execution measured 1,022.98 MiB
for the saved release and 613.56 MiB after sharing and streaming.
A separate one-pair comparison of that intermediate build against
early scalar fact lowering measured 613.61 and 513.56 MiB. The paired
release comparisons below are the primary evidence.

## Correctness checks

A wide-fact parity test exposed a missing register bound in the general
loader. Static sizing now counts implicit argument registers in clause
heads and calls, and explicit registers in term operations. The test
compares the ordered answer streams of serialized general and lowered
programs for arities 2, 4, 5 and 12, with aliases, duplicate alternatives,
secondary keys and failed matches.

An independent seeded check generated 32 relations with one to fourteen
columns and eight queries per relation. The candidate matched all 256
expected outputs computed by matching and projecting rows in Python.
The saved release failed three programs with a register bounds error
at widths 12 and 14. Those failures are outside the timed inputs.

## Reproduce

Use ordinary locked releases and save the original binary before
editing. Run with the same benchmark scripts for both builds.
The 10-million-fact comparison requires substantial RAM and disk space.

```sh
cargo build --locked --release
cp target/release/lamc target/saved-lamc
# After applying the changes
cargo build --locked --release
bin/benchmark-graph 7 --observations 25000 --baseline target/saved-lamc --json target/graph-small.json
bin/benchmark-graph 7 --observations 250000 --baseline target/saved-lamc --json target/graph-medium.json
bin/benchmark-graph 3 --observations 2500000 --baseline target/saved-lamc --json target/graph-large.json
bin/benchmark 7 --baseline target/saved-lamc --gate --json target/paired.json
bin/benchmark-loading 5 --baseline target/saved-lamc
bin/benchmark-reference 3
```

## Results

These are local measurements on macOS arm64 with 64 GiB RAM, Rust
1.93.1, SWI-Prolog 11.0.4 and Scryer 0.10.0. Both LAM builds used
default features, fat LTO, one code generation unit, abort on panic
and no additional Rust flags. The [sample file](graph-optimization-results.json)
records binary and harness digests, graph and answer checksums, and raw
timings. The 100K and 1M inputs and expected answers have the same
digests as the original graph baseline.

The graph harness alternates process order after a warmup pair. Times
are median wall milliseconds ± median absolute deviation. Memory is
median peak child RSS in MiB. Each full query includes loading,
saturation, projection, sorting and printing. The load-only command
checks input and stages facts without evaluating rules. The two
measurements are independent.

| Facts | Case | Saved ms | Candidate ms | Saved MiB | Candidate MiB |
| ---: | --- | ---: | ---: | ---: | ---: |
| 100,320 | Load | 21.21 ± 0.16 | 15.67 ± 0.28 | 18.11 | 18.77 |
| 100,320 | Full query | 100.06 ± 0.59 | 57.00 ± 1.38 | 116.14 | 59.83 |
| 1,000,320 | Load | 307.83 ± 1.12 | 161.64 ± 0.32 | 163.16 | 169.94 |
| 1,000,320 | Full query | 1321.51 ± 45.23 | 664.09 ± 13.46 | 1022.97 | 502.27 |
| 10,000,320 | Load | 3934.51 ± 252.16 | 1976.55 ± 10.94 | 1666.92 | 1707.22 |
| 10,000,320 | Full query | 15199.55 ± 213.48 | 7952.71 ± 141.47 | 10274.11 | 4888.03 |

All full queries ran faster and used less peak memory in each measured
pair. The smaller sizes had seven pairs each. At the largest size,
three measured pairs checked all 104,171 output lines each time. The
first candidate pair was slower than the next two (3.20 s to load and
9.10 s for the full query). Both samples are retained. The smaller
sample count limits precision at this size.

Load-only peak memory rose by 3.6%, 4.2% and 2.4% respectively. The
cache trades space for lower insertion time. The full query showed
the opposite memory trend because the loader avoided transient clause
objects and match streams. The graph results measure the combined changes.

A separate seven-pair comparison with the pre-regression release
`d417ff5` checked the original million-fact workload. Load time fell
from 264.98 ± 2.39 to 158.72 ± 0.58 ms. Full query time fell from
1201.16 ± 5.07 to 643.21 ± 6.70 ms. Peak RSS fell from 291.56 to
169.94 MiB during loading and from 1206.59 to 502.27 MiB for the
full query. The candidate therefore recovered the original time
regression on this input.

A separate holdout used 100,000 five-column lot facts with distinct
atom identifiers and 25,000 duplicate assertions. Four fifths shared a
depot. The query derived flagged lots by joining with 102 depot-to-region
facts and checking two other columns. All 86 answers matched independent
expectations. Across seven pairs, full query time changed from
87.44 ± 0.42 to 56.32 ± 0.22 ms and peak memory from 121.64 to 69.73 MiB.
These synthetic graphs do not establish performance for real ontologies,
deep recursion or repeated incremental updates.

### Independent diagnostics

Seven alternating pairs after warmup. The table bench times 250,000
new four-integer vectors followed by three duplicate passes. The ring
bench excludes parsing. The core bench measures 20 probes of preloaded
images with ordered answer checks. All times below are median milliseconds.

| Case | Saved | Candidate |
| --- | ---: | ---: |
| Unique table insertions | 16.110 | 8.060 |
| Duplicate passes 1, 2, 3 | 6.416, 6.485, 6.302 | 6.653, 6.329, 6.335 |
| 16-vertex closure | 0.878 | 0.640 |
| 32-vertex closure | 4.101 | 3.439 |
| 64-vertex closure | 24.582 | 23.128 |
| One million binds, dereferences and rollbacks | 6.775 | 7.625 |
| One key | 3.017 | 3.039 |
| 256 keys | 0.018916 | 0.015627 |
| 4,096 keys | 0.002751 | 0.002708 |

The isolated bind loop slowed by about 13% although its implementation
was unchanged. The first and third duplicate passes also took longer,
as did single-key enumeration. The smallest probes are sensitive to
timer noise. These results do not establish a general VM speedup.

### Full Prolog comparison

**The performance gate failed.** Thirteen of the 24 execution medians
increased. Boyer missed the saved-release limit at +5.37%, with four
of seven pairs inside the limit. A separate seven-pair repeat measured
+4.49% and four pairs inside the limit. Keep the first failure. The SWI
target of 0.80 failed for nrev, graph paths, relational join, Boyer,
derive and tak. On the repeat Boyer took 1.013 times SWI's median.
Every engine returned valid answers and all medians were available.

Positive percentages indicate slower execution. Ratios divide the
candidate time by the other engine's time.

| Workload | Change vs saved | LAM/SWI | LAM/Scryer |
| --- | ---: | ---: | ---: |
| queens(12) first | -4.80% | 0.553 | 0.225 |
| queens(9) all | -2.25% | 0.613 | 0.237 |
| queens(10) all | -3.05% | 0.585 | 0.230 |
| nrev(30) x2000 | +1.75% | 0.960 | 0.188 |
| fib(24) | +0.27% | 0.526 | 0.313 |
| graph paths | +2.52% | 0.990 | 0.272 |
| tree reflection | -0.84% | 0.685 | 0.237 |
| relational join | +4.51% | 0.844 | 0.015 |
| counter | -0.44% | 0.533 | 0.106 |
| typed counter | -0.99% | 0.589 | 0.116 |
| fixed lookup | +3.99% | 0.607 | 0.146 |
| varying lookup | +0.74% | 0.533 | 0.146 |
| quicksort | -3.90% | 0.627 | 0.202 |
| boyer | +5.37% | 0.999 | 0.247 |
| derive | +1.08% | 0.902 | 0.178 |
| unify | -0.12% | 0.476 | 0.148 |
| tak | +0.98% | 0.878 | 0.298 |
| zebra | -0.84% | 0.772 | 0.259 |
| sendmore | +0.22% | 0.694 | 0.266 |
| flatten | -1.48% | 0.756 | 0.294 |
| sieve | +0.25% | 0.536 | 0.247 |
| poly_10 | -0.35% | 0.723 | 0.213 |
| prover | +0.37% | 0.722 | 0.169 |
| chat_parser | +1.25% | 0.624 | 0.142 |

In five loading pairs the 20K and 100K Prolog knowledge queries went
from 18.64 to 17.88 ms and 83.17 to 78.88 ms. Compilation alone increased
from 16.26 to 16.66 ms and 72.44 to 73.23 ms. Nested and collected
workloads rose by 0.07 and 0.05 ms. Grouping was unchanged at the
reported precision. The three-sample reference suite passed, with 20
collections in the preflight that keeps an alternative alive.
