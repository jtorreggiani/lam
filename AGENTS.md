# Working on LAM

Read [the specification](SPECIFICATION.md) for machine semantics. Keep the public instruction format, parser, display, dispatch and tests in sync. The Prolog frontend lives under `src/prolog`. The tagged heap runs eligible programs. The boxed machine handles other programs and provides a reference for shared semantics.

## Performance integrity

- Improve reusable operations such as unification, storage allocation, indexing, dispatch and rollback. Every optimization needs a semantic precondition that applies independently of the benchmark.
- Never select behavior by file, predicate name, dataset, benchmark size, expected answer or an instruction sequence that identifies a particular algorithm. Do not replace user predicates with native implementations of benchmark algorithms. Renaming a pattern matcher does not make it general.
- Local instruction fusion, register allocation and indexing are appropriate when justified by data flow or term semantics. Retain ordinary execution when a precondition fails. No assumptions about input modes, determinism or closed lists without a proof or runtime guard.
- Preserve answer order and multiplicity, variable sharing, failure versus exceptions, side effects, cut scope and retry behavior. Never weaken checks, omit work, change timed inputs, or switch execution tiers just to obtain a better number.
- Test the affected operation with unrelated programs and adverse modes. Include forced collections with live alternatives for storage changes. Compare against the reference implementation where semantics overlap.
- Save a release baseline before editing. Keep the harness identical for both binaries. Run focused tests, the full suite and the full comparison. Include a workload outside the tuning loop. Report slowdowns, noisy or invalid samples, and missing engines as well as gains. Never infer universal superiority from a benchmark suite.

See the [measurement protocol](docs/PERFORMANCE.md) and [project skill](.agents/skills/lam-performance/SKILL.md). When an optimization only benefits a known algorithm, remove it and investigate the underlying operation.

## Verification

```sh
cargo test --lib --test test_heap_optimization
cargo test --no-fail-fast
git diff --check
```

Use `cargo test --release` for changes sensitive to release code generation. Follow [the conformance process](conformance/README.md) for ISO claims. Performance evidence cannot establish conformance.
