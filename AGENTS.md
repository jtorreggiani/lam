# Working on LAM

Read [the specification](SPECIFICATION.md) for machine semantics. Keep the public instruction format, parser, display, dispatch and tests in sync. Keep LAM buildable without Prolog. Place language-specific state and callbacks in `languages/prolog/src` behind `machine::host::Host`. All executable input uses `Program::load` and the shared driver. Extend the shared unifier and instruction semantics before adding layout-specific operations. Preserve parity between tagged lowering and general instructions. Do not add an engine selector or restart a program after side effects.

## Architecture rules

1. Route executable code through one LAM loader and execution contract. Move remaining general operations onto shared state as their semantics become representable.
2. Keep language syntax, libraries, error policy and search semantics in the frontends. The core must build and run independently of every frontend.
3. Justify optimizations by instruction semantics, data flow or checked runtime properties. Preserve observable behavior including order, multiplicity and effects.
4. Keep optional capabilities opt-in. Plain queries must avoid allocating tables, constraint domains or scheduler queues.
5. Test and measure machine primitives independently. Also verify each frontend end to end, including serialized instructions where applicable.

## Performance integrity

- Improve reusable operations such as unification, storage allocation, indexing, dispatch and rollback. Every optimization needs a semantic precondition that applies independently of the benchmark.
- Never select behavior by file, predicate name, dataset, benchmark size, expected answer or an instruction sequence that identifies a particular algorithm. Do not replace user predicates with native implementations of benchmark algorithms. Renaming a pattern matcher does not make it general.
- Local instruction fusion, register allocation and indexing are appropriate when justified by data flow or term semantics. Retain ordinary execution when a precondition fails. No assumptions about input modes, determinism or closed lists without a proof or runtime guard.
- Preserve answer order and multiplicity, variable sharing, failure versus exceptions, side effects, cut scope and retry behavior. Never weaken checks, omit work, change timed inputs, or switch execution tiers just to obtain a better number.
- Test the affected operation with unrelated programs and adverse modes. Include forced collections with live alternatives for storage changes. Compare against the reference implementation where semantics overlap.
- Keep profile training independent of benchmarks and holdouts. Report profiled and ordinary releases separately. Preserve all failed gates, including regressions against the saved release.
- Save a release baseline before editing. Keep the harness identical for both binaries. Run focused tests, the full suite and the full comparison. Include a workload outside the tuning loop. Report slowdowns, noisy or invalid samples, and missing engines as well as gains. Never infer universal superiority from a benchmark suite.

See the [measurement protocol](docs/PERFORMANCE.md) and [project skill](.agents/skills/lam-performance/SKILL.md). When an optimization only benefits a known algorithm, remove it and investigate the underlying operation.

## Verification

```sh
cargo test --no-default-features
cargo test -p lam-core
cargo test --test test_heap_optimization
cargo test --workspace --no-fail-fast
git diff --check
```

Use `cargo test --release` for changes sensitive to release code generation. Follow [the conformance process](conformance/README.md) for ISO claims. Performance evidence cannot establish conformance.
