---
name: lam-performance
description: Optimize or review LAM compiler and engine performance, investigate benchmark regressions, and compare LAM with SWI or Scryer without tuning to benchmark algorithms.
---

Read the repository AGENTS.md and docs/PERFORMANCE.md. Follow the project's benchmark integrity rules for every optimization.

1. Preserve the exact release binary and workload sources before editing. Record the current revision and any uncommitted differences. Check lowering coverage and host requirements. Test the machine operation without a frontend, then exercise the relevant language integrations.
2. Identify the shared operation responsible for cost. Use counters, a profiler, or a controlled experiment. Explain the proof that the transformation applies across unrelated predicates, argument modes, and inputs. Reject whole-algorithm matchers and any benchmark-aware dispatch.
3. Test the primitive on independent predicates. Exercise open terms, aliases, duplicates, answer order, failure, exceptions, retry and cut where relevant. For storage changes force collection with live alternatives and verify escaping variables.
4. Run focused tests and cargo test -p lam-core and cargo test --workspace --no-fail-fast. Use bin/benchmark with --baseline and the saved binary. Compare the full suite on an idle machine. Include a holdout workload outside the tuning loop. Preserve unfavorable and noisy results.
5. Report the exact scope, methodology, regressions and unresolved gaps. Separate measured effects from explanations. Do not claim a universal engine ranking from microbenchmarks.

For profile-guided experiments keep training programs independent of all
benchmarks and holdouts. Measure the default release separately. Use
`bin/benchmark 7 --candidate "$candidate" --baseline "$baseline" --gate --json target/paired.json`
to check the full performance targets. Report every gate failure even
when all execution medians are faster than SWI.
