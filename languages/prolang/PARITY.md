# Prolang and the LAM Prolog frontend

The comparison target is the Prolog frontend in this repository. Its
[conformance inventory](../../docs/ISO_CONFORMANCE.md) tracks ISO work
separately.

| Capability | Prolang English | Evidence |
| --- | --- | --- |
| Facts and positive rules | Typed English relations and positional predicates with a declared signature | [Projects](examples/projects.pln) |
| Unification | Shared variables, repeated arguments, nested compound patterns and constructed values in conclusions | `nested_data_preserves_sharing_and_distinguishes_symbols_text_and_entities` |
| Recursive predicates | Multiple clauses and depth-first search in source order | [Routes](examples/routes.pln) |
| Arithmetic | Bound numeric expressions, comparisons, fresh result variables and nonrecursive formulas | [Payroll](examples/payroll.pln) |
| Conjunction and search | Left-to-right joins, backtracking and projection of several variables in proof order | `projected_costs_match_the_equivalent_prolog_query` |
| Ground queries | Stop at the first proof. Unproved knowledge claims use the unknown-information response | [Team](examples/team.pln) |
| Type checks | Entity kinds, declared argument types, typed properties, and runtime number tests for untyped fields | `ordered_goals_allow_refinement_and_derived_properties` |
| Serialization | Direct and serialized programs use the shared LAM execution path | `every_example_runs_directly_and_from_its_image` |

The [CLI tests](../../tests/test_prolang.rs) include a paired Prolog and
Prolang program for the same cost query. It checks both answer order and
multiplicity against the Prolog output. New comparisons should cover failure,
repeated variables, adverse argument modes and exceptions where relevant.

## Remaining gaps

- Lists, anonymous variables, explicit term unification, general clause-head
  patterns and unbound results. Prolang facts are ground and conclusion
  variables must be bound in the conditions.
- Disjunction within a goal, negation as failure, cut, conditional execution,
  meta-calls and exception handling.
- Collection and aggregation of solutions, recursive formula definitions,
  mutable clauses, programmable streams and application entry points.
- Arbitrary English sentence templates for formal relations. Their positional
  syntax is available alongside the existing English verbs and properties.
