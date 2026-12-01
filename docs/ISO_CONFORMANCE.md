# Prolog frontend: ISO conformance target and implementation inventory

**Status: not ISO compliant.** This repository is implementing the general
core in tested milestones. Passing the current suites is not certification
or a proof that all requirements have been met. This inventory is organized
by standards area; it is not yet an exhaustive normative-clause audit.

## Target and sources

The initial target is [ISO/IEC 13211-1:1995, General core](https://www.iso.org/standard/21413.html),
including Cor 1:2007, Cor 2:2012, and Cor 3:2017. These corrections supplement
the original edition; they must not be treated as optional extensions.

[Part 2:2000, Modules](https://www.iso.org/standard/20775.html) and
[TS 13211-3:2025, DCGs](https://committee.iso.org/standard/83635.html?browse=ics)
are separate future targets. Their absence is recorded separately from the
core language gaps.

The [WG17 public work index](https://www.complang.tuwien.ac.at/ulrich/iso-prolog/)
provides correction drafts and testing material. Drafts and other systems'
manuals help implement and test features but do not replace the published
normative documents. A complete review against those documents remains
required before claiming compliance. Even SWI-Prolog with `iso=true` retains
some extensions and deviations; agreement with SWI alone is not sufficient.

## Architecture for other languages

`src/prolog/` owns source syntax, named predicates, variable scope, and
lowering into LAM instructions. Machine term representations, numeric
operations, unification, and backtracking are reusable capabilities.
`Machine::eval_arith_term` now returns `Number`, so Rust callers must handle
integer and float results explicitly.

Other frontends should define their own language contract and lower it into
those capabilities rather than copying Prolog's surface syntax. Prolog-specific
runtime predicate naming, callable validation, and control lowering live in
`src/prolog/runtime.rs`. `MetaCall` enters that runtime; branch instructions,
frames, binding rollback, and exception snapshots are the underlying VM
facilities. Meta-calls and exception handling currently use the reference
engine, without the heap engine's GC or performance characteristics.

Term arithmetic (`IsTerm`, `Compare`, and the example arithmetic builtins)
now distinguishes integer and float results. The older register-expression
instruction `ArithmeticIs` still offers explicitly integer-only arithmetic;
its `/` remains truncating division for compatibility. Prolog `/` is not
lowered to that instruction. Frontends must choose operations deliberately.

The reference engine supports finite binary64 terms. The tagged heap remains
integer-only. The loader chooses the reference engine before execution when
it sees unsupported values, numeric functions, or type-test builtins. This
is a correctness fallback, not float support in the heap. It can also select
the reference engine conservatively when arithmetic-looking terms are only
data. Workloads with floats therefore do not inherit the heap's speed or GC.

## Current inventory

“Partial” means specific functionality exists, not that the whole standards
area has passed a conformance audit.

| Area | Status | Implemented / remaining |
|---|---|---|
| Text, tokens, syntax (clause 6) | Partial | Facts, rules, lists, basic operators, signed integers, decimal/exponent floats, line/block comments. Full operator table, `op/3`, escapes, alternate integer notation, character-code constants, double-quoted text, and lexical edge cases remain. |
| Terms and variable scope (clause 7) | Partial | Variables renamed per clause activation; anonymous variables fresh; batch queries now have independent variables and choice points. Full cyclic-term behavior remains unaudited. |
| Execution and control | Partial | Static conjunction/disjunction, if-then-else, negation, repeat, source-order clauses, recursion, backtracking, true/false/fail, and scoped cut. Condition/negation cut opacity and preservation of earlier calls are regression-tested. Variable goals and `call/1-8` now share runtime dispatch, including control expressions and opaque meta-call cuts. Full normative-clause and error-precedence audits remain. |
| Errors and exceptions | Incomplete | `catch/3` and `throw/1` now support recovery, rollback, copied exception graphs, and handler restoration on backtracking. Invalid meta-calls and unbound throws produce `error(Formal, Context)` terms. Arithmetic faults and other legacy VM errors still abort as hard errors; complete ISO error conversion and exact precedence remain. |
| Unification | Partial | Ordinary unification and rollback; occurs-check unification, non-unifiability, and `subsumes_term/2` remain. |
| Type tests | Partial | `var/1`, `nonvar/1`, `integer/1`, `float/1`, `number/1`, `atom/1`, `atomic/1`, `compound/1`, `callable/1`. `ground/1`, `acyclic_term/1`, and cyclic-term validation remain. |
| Term comparison and manipulation | Missing | Standard term order, identity/nonidentity predicates, `compare/3`, sorting, `functor/3`, `arg/3`, univ, `copy_term/2`, `term_variables/2`. |
| Numeric types and division | Partial | Checked bounded integers, finite binary64 floats, mixed arithmetic/comparison, `/`, `//`, `div`, `mod`, `rem`, type-sensitive `is/2`. Formal error terms and complete numeric conformance review remain. |
| Other arithmetic (clause 9) | Partial | Unary signs, abs/sign, float conversion, rounding/parts, min/max. `pi` is available; powers, bitwise operators and transcendental functions remain. |
| Dynamic database and procedure properties | Missing at language level | VM clause-registration instructions exist; Prolog assert/retract/abolish, dynamic declarations, logical-update semantics and inspection predicates remain. |
| All-solutions predicates | Missing | `findall/3`, `bagof/3`, `setof/3`. |
| Streams and I/O | Incomplete | Basic write/nl. Standard streams, stream properties/options, character/byte input/output, read/write term options and end-of-file behavior remain. |
| Atom/number conversion | Missing | Atom concatenation/splitting, atom/number codes/chars, character conversion. |
| Processor flags and directives | Missing | `current_prolog_flag/2`, `set_prolog_flag/2`, initialization and other standard directives. |
| Modules and DCGs | Future separate targets | No Part 2 or TS Part 3 claim. |

## Numeric choices in the first milestone

- Integers are bounded to `[-2^60, 2^60-1]`; every integer intermediate is
  checked. This bound must eventually be exposed through the standard flags.
- Floats are finite IEEE-754 binary64, using platform floating-point
  operations. NaN/infinity and overflow are errors. Nonzero multiplication
  or division that rounds to zero is an underflow error. Subnormal finite
  values are representable. Full floating-point error/rounding audit remains.
- `/` produces a float, including exact division (`4 / 2` produces `2.0`).
- `//` truncates toward zero; `div` floors; `rem` has the dividend's sign;
  `mod` has the divisor's sign.
- `1 =:= 1.0` succeeds, but `1 = 1.0` and `1 is 1.0` fail. Mixed numeric
  comparisons retain large-integer precision instead of first rounding the
  integer to binary64. Mixed min/max retain the chosen operand's type and
  select the left operand on an equal value.
- Negative and positive floating-point zero are canonicalized to positive
  zero for term equality and hashing. Float output preserves a decimal point.
- `floor`, `ceiling`, `truncate`, `round`, `float_integer_part`, and
  `float_fractional_part` currently require float operands. `round` rounds
  halfway values away from zero. These policies need published-text audit.

This changes `.pl` and term-arithmetic `.lam` division semantics. Programs
that intentionally need integer division must use `//`. Integer register
`ArithmeticIs` programs retain their previous semantics.

## Verification and milestones

1. **Numeric/parser foundation:** typed floats, explicit
   division operations, type tests, builtin arity lookup, isolated batch
   queries, and explicit loader fallback. `tests/test_iso_foundation.rs`
   checks direct and compiled-file execution, numerical boundaries, and
   representation distinctions. Existing integer fuzz tests now use `//`.
2. **Language semantics (in progress):** static control constructs now lower
   into reusable relative branch and scoped choice-pruning instructions.
   `tests/test_iso_control.rs` checks ordered answers, binding rollback,
   cut scopes, hard errors, and instruction serialization through direct and
   compiled-file execution. Generated finite control trees are compared with
   an independent answer-sequence model; this is testing, not a formal proof.
   These control instructions currently use the reference engine. Predicate
   cut boundaries were also corrected in both engines. Full token/operator
   syntax and standard directives remain. Variable goals and `call/1-8` now
   lower through `MetaCall`; reusable control templates avoid code growth for
   repeated calls with the same control shape and different values. `catch/3`
   and `throw/1` preserve exception graphs while restoring entry bindings.
   Handler frames are included in choice-point snapshots, so a handler is
   inactive after a successful return and restored when its goal is retried.
   Exception matching restores entry bindings before trying the catcher.
   Complete ISO error conversion and error-precedence validation remain.
3. **Core library:** term operations/order, all-solutions, dynamic database,
   flags, atom/number conversion, and stream I/O.
4. **Conformance audit:** expand this inventory to every normative clause;
   record implementation-defined behavior, run independent ISO test material,
   preserve every discovered counterexample, and review all corrigenda.
5. **Separate extensions:** modules, DCGs, and language-specific facilities.

`tests/test_iso_meta.rs` covers all standard call arities, variable aliasing,
cut scope, serialization, dynamic register growth, and template reuse.
`tests/test_iso_exceptions.rs` covers nested handlers, recovery failure and
nondeterminism, binding rollback, fresh/shared/cyclic exception variables,
cut opacity, and deep rethrows. Generated control trees run both statically
and through a variable meta-call against the independent model. Meta-call
conversion resolves current bindings: a prebound cut is part of the control
tree, while a still-unbound subgoal becomes an opaque call. Cyclic control
graphs are currently rejected as non-callable; cyclic goal semantics remain
unaudited.

Selected cases were also compared with SWI-Prolog. The entry-binding
restoration case is tested independently because SWI documents a deliberate
[exception-matching deviation](https://www.swi-prolog.org/pldoc/man?predicate=throw/1).
This comparison is supplemental evidence, not the normative conformance oracle.

Run `cargo test` for regressions. Run the release suites explicitly with:

```sh
LAM_FUZZ_SEED=42 LAM_FUZZ_CASES=100000 cargo test --release \
  --test test_iso_control --test test_iso_meta --test test_iso_exceptions \
  --test test_iso_foundation --test test_numeric_properties --test test_numeric_semantics
```

Only claim a completed milestone after its checks pass. Do not label this
frontend “ISO compliant” until the full core audit and missing implementation
work are complete. `?-` batch queries and automatic `main/0` entry are host
conventions; they are not substitutes for standard Prolog directives.
