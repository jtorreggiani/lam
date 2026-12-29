# Measuring general-core conformance

The machine-readable source of truth is `requirements.json`. Version 0.10.0
contains 103 tracked requirement records and a separate **255-task work
inventory**. The work breakdown covers the identified general-core surfaces
and the steps required to finish the audit. It is not an assertion that every
normative obligation has been extracted: full-text reconciliation is explicitly
scheduled, and `inventory_complete` remains false.

The target is ISO/IEC 13211-1:1995 and all three corrigenda (2007, 2012,
2017). Modules and DCGs are not part of this target. Clause locations were
cross-checked with the published edition's public table of contents. The
full normative text has not yet been reviewed. No entry is marked verified.

## Commands

From the repository root, using Python 3.10+ and the Rust toolchain:

```sh
python3 -m unittest discover -s scripts -p 'test_*.py' -v
python3 scripts/conformance.py                         # validate/report without evidence
python3 scripts/conformance.py --run                   # execute mapped tests, both profiles
python3 scripts/conformance.py --evidence target/conformance/evidence.json --require-local-tests
python3 scripts/conformance.py --evidence target/conformance/evidence.json --require-complete
```

The last command deliberately exits **1** while completion is blocked.
Normal CI runs `--run`: failures, skipped tests, missing results and timeouts
fail CI, while known implementation gaps remain visible in the report.
Invalid ledger data exits 2. Do not make the completion gate pass by dropping
requirements, relaxing the target, suppressing failures or relabeling gaps
as nonapplicable.

Outputs live under `target/conformance/`: Markdown and JSON reports,
per-target/profile logs and machine-readable evidence. CI publishes the
report in its job summary and retains all these files as artifacts. Evidence
records the commit, dirty state, source-content digest, ledger digest,
platform, compiler, generation seeds and actual named-test outcomes. A
source or ledger change invalidates old evidence. Merely having a test
function in the repository does not count as a passing run.

Linux x86_64 and macOS arm64 are the declared platforms. The
`--require-local-tests` gate checks only current-host execution evidence;
it does not require or imply normative completion. Local Mac results do not
discharge the Linux gate, and Linux results do not discharge the Mac gate.
Additional platforms must be declared explicitly and provide both debug and
release results. Pass multiple `--evidence` arguments to combine results
from different platforms with matching source and ledger digests.

## Requirement lifecycle

- `unreviewed`: an identified requirement or audit placeholder awaiting analysis.
- `missing`: a known required behavior is absent.
- `implemented`: code exists, but supporting tests are not yet linked.
- `tested`: behavior has test mappings; current execution results are reported separately.
- `verified`: reviewed against the normative text, with a reviewer, date and evidence note.
- `not_applicable`: a documented, normatively reviewed exclusion, not an unimplemented feature.

Each requirement has a stable ID, references to the standard/corrigenda,
a concrete behavioral statement, implementation paths, named tests and
review metadata. Split audit placeholders into individual obligations as
the published text is examined. Keep IDs stable; bump `inventory_version`
when the inventory changes and document splits/removals in its history.
Never silently replace an old denominator with a newly favorable one.

A verified declaration alone does not complete an entry: every mapped test
must also pass on every declared platform in both profiles. The overall
gate additionally requires complete area/document audits, a complete
inventory, no open deviations, and complete independent-suite coverage.
The gate tests include synthetic complete fixtures to verify that it can
both pass valid evidence and reject misleading evidence; those fixtures
are not normative reviews of this implementation.

## Reading progress

The report exposes these separately:

1. Tracked items by lifecycle status.
2. Tracked items with current passing evidence, by platform.
3. Normatively verified items with required execution evidence.
4. Open deviations and explicit completion blockers.
5. Global verified percentage, **unknown** until the inventory is complete.

Audit placeholders are present for visibility, not counted as reviewed
standard obligations. Do not interpret the passing tracked fraction as an
estimate of overall ISO compliance. Generated tests and cross-engine
agreement are regression evidence, not substitutes for normative review.

## Independent evidence

`test_iso_external` adapts sixteen WG17 syntax cases (5, 6, 7, 9, 10, 11,
16, 17, 101, 102, 104, 108, 116, 117, 177, 213),
recording provenance in the test and ledger. They run through read/2 and
call/1 in both source and serialized execution. The external-suite record
is explicitly incomplete. Expansion must preserve each case's identity,
expected result, prerequisites and interpretation of EOF versus interactive
waiting. A passing subset does not mean the complete WG17 suite passes.

Sources:

- [ISO target](https://www.iso.org/standard/21413.html)
- [Published table-of-contents preview](https://webstore.ansi.org/preview-pages/ISO/preview_ISO%2BIEC%2B13211-1-1995.pdf)
- [WG17 syntax cases](https://www.complang.tuwien.ac.at/ulrich/iso-prolog/conformity_testing)
- [WG17 corrections and work index](https://www.complang.tuwien.ac.at/ulrich/iso-prolog/)

## Inventory history

- **0.1.0:** initial partial ledger, stream/term I/O and conversion mappings,
  four external reader cases, explicit remaining audit placeholders;
  fixed curly-bracket parsing and processor termination with exit status.

- **0.2.0:** retained all 0.1.0 IDs and audit placeholders; added source-loading,
  once/1, flag-validation and eight external lexical requirements. Debug tracing
  now has execution evidence. Added the Mac platform and a separately named
  local-test gate. These additions change the tracked denominator, not an
  overall compliance estimate.

- **0.3.0:** retained every earlier ID; added 17 focused Corrigendum 3
  requirements and an adapted WG17 variable-names subset. Fixed writer names,
  notation/reader mismatches, option errors, integer negative powers and
  clause-body metadata. See [the focused review](CORRIGENDUM_3.md) for
  evidence and unresolved obligations. The inventory remains incomplete.

- **0.4.0:** retained prior IDs; added power boundary/parity and the generated
  operator matrix requirements. Added a reproducible Linux x86-64 container
  runner. Platform evidence still requires a matching source/ledger fingerprint.

## Performance changes

Follow [the measurement protocol](../docs/PERFORMANCE.md). Keep correctness
expectations independent of performance targets. Never weaken the ledger,
skip cases or count fewer answers to improve a timing.

## Local Linux validation from a Mac

With Docker running, execute `scripts/conformance-linux.sh`. It uses a pinned
Rust 1.93.1 Linux x86-64 image, mounts source read-only, writes reports under
`target/conformance-linux`, and removes its container when done. On Apple
silicon this uses emulation; it supplies correctness evidence, not native
performance evidence. The first run downloads/builds dependencies. Do not edit
source or the ledger during either platform's evidence collection.

After collecting Mac evidence with `--run --require-local-tests`, combine it:

```sh
python3 scripts/conformance.py \
  --evidence target/conformance/evidence.json \
  --evidence target/conformance-linux/evidence.json \
  --output target/conformance-combined
```

Passing both platforms does not remove the normative inventory/review blockers.

- **0.5.0:** added four numeric-text mode/error requirements and a WG17
  subset. Recorded the separately identified numeric lexical gap as `missing`
  with an open deviation; the general term parser remains too permissive.

- **0.6.0:** closed the recorded numeric lexical-isolation gap with a dedicated
  numeric entry point sharing token scanning with the source parser. Added
  leading-layout/comment, full-consumption, nonnumeric-syntax and reader-setting
  regressions. No requirements were removed or promoted to normative verification.

- **0.7.0:** added character-code quote/control and continued-operator
  requirements. The source/stream scanners and numeric conversion agree on
  the corrected lexical forms. Four additional WG17 reader cases are mapped.

- **0.8.0:** distinguished unrepresentable numeric literals from malformed syntax,
  with conversion and stream-recovery requirements. Added WG17 floating-limit
  cases and processor integer/binary64 boundary regressions. Normative review
  and the complete external suites remain open.

- **0.9.0:** expanded evidence for the existing three read-metadata requirements;
  no requirements added or promoted. Covered nested traversal, original occurrence
  counts after output aliasing, all six option orders, and WG17 read cases 32/29.
  Strengthened the failed-option rollback test to reject unexpected success.

## Remaining work inventory (0.10.0)

`work_inventory.items` assigns concrete work to every existing broad audit.
The old requirement IDs and test history are retained. Tasks are audits, not
255 missing features: much of the implementation already exists. Candidate
suite names are starting points for review, not claims that all relevant
behaviors have tests. A task can uncover multiple normative requirements.

| Work area | Tasks | Scope |
| --- | ---: | --- |
| Syntax | 15 | Each notation/token family, characters and collation |
| Semantics | 21 | Types, order, unification, execution, individual controls, I/O, flags and errors |
| Loading | 8 | Each directive family, replacement, dependencies and diagnostics |
| Builtins | 119 | Explicit predicate/arity entries, including Cor.2 additions |
| Arithmetic | 42 | Individual evaluable functors, numeric axioms and error interactions |
| Corrigenda | 33 | Correction groups, supersession and editorial dispositions |
| Documentation | 7 | Invocation, characters, numbers, streams, limits, extensions and undefined behavior |
| Normative reconciliation | 5 | Four published documents and the formal-semantics annex |
| Validation and closure | 5 | Independent suites, generated tests, execution paths, platforms and final review |

Each item has a stable ID, priority, scope, clause references, parent requirement
IDs, code paths, candidate test targets, specific acceptance criteria and a
closure record. `common_acceptance` applies to every item. States are `pending`,
`in_progress` and `closed`. Closure needs reviewer, date, evidence and mapped
requirement IDs. Closing tasks does not automatically verify requirements.
The gate rejects dangling references, uncovered audit placeholders and
unsupported closure claims, and blocks completion while any task remains open.

Suggested execution order:

1. Reconcile the published documents and classify every obligation, editorial
   change and implementation-defined choice. Drafts and contents previews are
   indexing aids; their limitations are recorded with the sources.
2. Finish read-option duplicates, control conversion/cut scope and the shared
   error model (`semantics.read-options`, `semantics.clauses`, `semantics.cut`,
   `semantics.errors`); these affect many later predicate checks.
3. Audit the explicit builtin, arithmetic, syntax and loading entries. For each,
   map existing tests, add missing cases, fix demonstrated defects and record
   permitted alternatives. Apply corrigendum tasks alongside affected features.
4. Complete implementation-choice documentation and independent-suite coverage.
5. Freeze the source and collect both profiles on both platforms; close the
   final review only when the existing normative completion gate also passes.

Generate the browsable task table and full JSON details with
`python3 scripts/conformance.py --output target/conformance-inventory`.
This validates and reports without rerunning Rust tests. Source/ledger edits
invalidate previous evidence; task inventory work is not new runtime evidence.

The work breakdown is complete for the feature families identified from the
published contents, correction material and repository. Exhaustive normative
coverage remains a separate, unresolved claim until full-document reconciliation
is finished. No overall compliance percentage can yet be justified.
