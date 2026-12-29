# Prolog frontend: ISO conformance target and implementation inventory

**Status: not ISO compliant.** This repository is implementing the general
core in tested milestones. Passing the current suites is not certification
or a proof that all requirements have been met. This inventory is organized
by standards area; it is not yet an exhaustive normative-clause audit.

## Measurable progress and completion gate

The versioned [requirements ledger](../conformance/requirements.json) now
records individual behaviors, test mappings, unresolved audits and deviations.
The [measurement workflow](../conformance/README.md) explains how to collect
fresh debug/release evidence and run the fail-closed completion gate. CI
publishes the report and raw logs. The inventory remains incomplete, so a
global compliance percentage is deliberately unavailable. The separate 255-task
[remaining-work inventory](../conformance/README.md#remaining-work-inventory-0100)
now breaks down the audit by callable, syntax/semantic family, correction and
closure activity; it does not count tasks as normative requirements.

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
it sees unsupported values or numeric functions. Type tests on supported
cells run directly on the heap. Programs with floats still require the
reference engine. The loader may conservatively fall back when a term
that looks like arithmetic is only used as data. Workloads with floats therefore do not inherit the heap's speed or GC.

See [the performance protocol](PERFORMANCE.md) for engine comparisons. Timing results cannot discharge semantic requirements.

## Current inventory

“Partial” means specific functionality exists, not that the whole standards
area has passed a conformance audit.

| Area | Status | Implemented / remaining |
|---|---|---|
| Text, tokens, syntax (clause 6) | Partial | Operator declarations and lookup, fixity/priority parsing, escapes, alternate integer notation, character-code constants, double-quoted codes/chars/atoms, and comments. Complete lexical and operator edge-case audit remains. |
| Terms and variable scope (clause 7) | Partial | Variables renamed per activation; anonymous variables fresh; batch queries isolated. Cyclic-term behavior needs a complete audit. |
| Execution and control | Partial | Conjunction/disjunction, if-then-else, negation, repeat, clauses, recursion, backtracking, scoped cut, variable goals, once/1 and `call/1–8`. Generated control trees checked against an independent answer model. Full normative-clause and error-precedence audits remain. |
| Errors and exceptions | Partial | `catch/3`, `throw/1`, handler restoration on redo, copied exception graphs and rollback. Arithmetic, undefined procedures and library faults produce catchable formal errors. Complete error coverage and precedence remain unaudited. |
| Unification | Partial | Ordinary and occurs-check unification, non-unifiability and `subsumes_term/2`. Cyclic cases require further audit. |
| Type tests | Partial | Numeric, atomic, compound and callable tests, `ground/1`, `acyclic_term/1`. Complete boundary/error audit remains. |
| Term comparison and manipulation | Partial | Term order, identity, `compare/3`, sort/keysort, functor/arg/univ, copy_term and term_variables. Complete variable-order and cyclic-term audit remains. |
| Numeric types and division | Partial | Checked bounded integers, finite binary64 floats, mixed arithmetic/comparison, all division variants, type-sensitive `is/2`, formal errors and processor limits. Complete numeric audit remains. |
| Other arithmetic (clause 9) | Partial | Unary signs, abs/sign, float conversion, rounding/parts, min/max, powers, bitwise operators, shifts and transcendental functions. Function-specific domain, rounding and error audit remains. |
| Dynamic database and procedure properties | Partial | Dynamic declarations, asserta/assertz, retract, abolish, clause/current_predicate, static protection and logical update view. Complete directive, inspection and error audit remains. |
| All-solutions predicates | Partial | findall/bagof/setof, existential variables, grouping, fresh answers and persistent database/stream side effects. Exhaustive scoping and ordering audit remains. |
| Streams and character/byte I/O | Partial | Standard/current streams, open/close, aliases, properties, saved positions, flush, character/code/byte get/peek/put, EOF states and actions. Fixed and generated cursor-model regressions cover source and serialized execution. Full clause/error-precedence audit remains. |
| Term I/O | Partial | read/read_term, writeq/write_canonical/write_term, variables/variable_names/singletons and quoted/ignore_ops/numbervars/variable_names write options. Runtime reader flags/operators, stream effects and generated round trips are tested. write/1–2 now share the standard renderer in both engines. Full lexical and normative error audits remain. |
| Atom/number conversion | Partial | Atom concatenation/splitting, sub_atom, atom/number codes/chars, char_code and atom_length. Character conversion predicates and source/stream reader integration are implemented; complete lexical audit remains. |
| Processor flags and directives | Partial | Current/set flags, operators, initialization and declaration validation. char_conversion now controls source/stream term reading; debug enables instruction tracing; include/ensure_loaded, source-unit ownership and deferred initialization have regressions. Complete directive/loading audits remain. |
| Modules and DCGs | Future separate targets | No Part 2 or TS Part 3 claim. |

## Numeric choices in the first milestone

- Integers are bounded to `[-2^60, 2^60-1]`; every integer intermediate is
  checked. The standard bounded/min_integer/max_integer flags expose this range.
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
   cut boundaries were also corrected in both engines. Full syntax/directive
   audits remain. Variable goals and `call/1-8` now
   lower through `MetaCall`; reusable control templates avoid code growth for
   repeated calls with the same control shape and different values. `catch/3`
   and `throw/1` preserve exception graphs while restoring entry bindings.
   Handler frames are included in choice-point snapshots, so a handler is
   inactive after a successful return and restored when its goal is retried.
   Exception matching restores entry bindings before trying the catcher.
   Complete ISO error coverage and error-precedence validation remain.
3. **Core library (in progress):** term operations/order, all-solutions,
   dynamic database, flags, atom/number conversion and character/byte stream
   I/O now have implementations and focused regressions. Term reading/writing
   options and character conversion now have focused and generated tests. The
   requirement evidence below records the current stream milestone.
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
  --test test_iso_foundation --test test_iso_terms --test test_iso_errors \
  --test test_iso_library --test test_iso_database --test test_iso_syntax \
  --test test_iso_streams --test test_iso_term_io --test test_iso_char_conversion --test test_numeric_properties --test test_numeric_semantics
```

Only claim a completed milestone after its checks pass. Do not label this
frontend “ISO compliant” until the full core audit and missing implementation
work are complete. `?-` batch queries and automatic `main/0` entry are host
conventions; they are not substitutes for standard Prolog directives.

## Stream requirement evidence

`tests/test_iso_streams.rs` executes every program directly from `.pl` and
again from serialized `.lam`, checking instruction round trips as well.
This is an implementation checklist, not a claim that every normative
subclause or permitted error ordering has been verified.

| Requirement | Evidence |
|---|---|
| Current/default streams, aliases and selection | `standard_streams_and_properties_do_not_consume_input`, `open_alias_current_selection_and_close_reset` |
| File modes, flush and selected output | `write_append_flush_and_current_output_routing` |
| UTF-8 character/code I/O and nonconsuming peek | `utf8_peeking_positions_and_eof_states`, `malformed_utf8_is_a_catchable_representation_error` |
| Binary bytes and text/binary permissions | `binary_bytes_and_mode_permissions` |
| EOF at/past states, error/eof_code/reset actions | `utf8_peeking_positions_and_eof_states`, `eof_code_and_reset_options_allow_repeated_eof_reads`, `eof_reset_observes_data_appended_after_end` |
| Position capture, stable tokens and restoration | `snapshots_reject_other_streams_and_closed_handles`, `property_types_stable_positions_and_close_validation` |
| Effects persist across backtracking and answer collection | `input_consumption_survives_failed_unification_and_backtracking`, `all_solutions_share_stream_positions_and_selection`, `close_releases_alias_and_all_solutions_share_output_changes` |
| Validate arguments before destructive operations or consumption | `invalid_open_arguments_do_not_truncate_or_replace_aliases`, `invalid_units_do_not_consume_or_write_data`, `property_types_stable_positions_and_close_validation` |
| Stream existence, shape and direction errors | `permission_missing_stream_and_nonseekable_errors` |
| Interleaved operations agree with independent cursor model | `generated_stream_sequences_match_cursor_model` |

The generated test runs 16 sequences of 128 operations by default, each in
both execution paths. `LAM_FUZZ_SEED` selects a reproducible seed and
`LAM_STREAM_CASES` sets the sequence count. It exercises reading, peeking,
saving/restoring positions, EOF inspection and consumption despite failed
unification. These finite tests provide evidence, not a correctness proof.

Current implementation choices: text streams decode UTF-8 scalar values;
binary streams use bytes 0–255. Handles and saved positions are opaque
implementation terms. Standard streams cannot be closed; closing a selected
file resets selection to the corresponding standard stream. Open defaults
are text, reposition(false), eof_action(error). Stream state is shared by
answer collectors and is not rolled back. Saved-position entries are reused
at the same byte offset and released on close. Stream property enumeration
does not read from stdin or pipes. OS failures without a more specific mapping
raise a catchable system_error with OS context.

Supplemental implementation references: [GNU Prolog streams](https://www.gprolog.org/manual/html_node/gprolog034.html),
[character I/O](https://www.gprolog.org/manual/html_node/gprolog036.html) and
[byte I/O](https://www.gprolog.org/manual/html_node/gprolog037.html).
Their extensions are not adopted as normative requirements.

Next requirement group: a systematic audit of flags/directives, lexical
edge cases, errors, arithmetic boundaries and cyclic terms. Independent ISO
conformance material and a complete published-clause/corrigenda mapping are
still needed before a full compliance claim.

## Term I/O requirement evidence

`tests/test_iso_term_io.rs` runs source and serialized execution for:

| Requirement | Evidence |
|---|---|
| read/1–2 and read_term/2–3, selected and explicit streams | `current_stream_and_answer_collectors_share_term_reads`, `read_terms_layout_comments_quotes_numbers_and_eof` |
| variables, variable_names, singletons; order, sharing, anonymous freshness | `read_options_preserve_variable_identity_order_and_anonymous_freshness` |
| Current operator table and double_quotes setting | `runtime_operators_and_double_quote_flags_control_reading` |
| Full-stop boundaries, comments, quotes, escapes and character constants | `read_terms_layout_comments_quotes_numbers_and_eof`, `read_quoted_delimiters_numeric_escapes_and_character_constants` |
| EOF term/options, syntax errors and recovery | `eof_read_options_are_empty_and_eof_code_repeats`, `syntax_errors_are_catchable_and_reader_resumes_at_next_term` |
| Consumption on failure and binding rollback | `read_failure_consumes_term_but_invalid_options_do_not`, `failed_read_option_unification_rolls_back_bindings_but_not_input` |
| writeq/1–2, write_canonical/1–2, write_term/2–3 and boolean options | `writing_options_and_numbered_variables`, `explicit_default_write_options_and_current_stream` |
| Operator precedence, quoted atoms, lists, numeric types, shared variables | `writers_round_trip_operators_quoting_lists_numbers_and_sharing`, `runtime_operator_fixities_and_shared_variables_round_trip`, `quoted_empty_list_functor_is_distinct_from_list_syntax` |
| Invalid options and stream permissions before I/O | `write_options_are_validated_before_output`, `term_io_enforces_stream_direction_and_text_type` |
| Cyclic output terminates without partial output | `cyclic_output_fails_before_writing` |
| Generated ground-term round trips in quoted and canonical notation | `generated_ground_terms_round_trip_with_and_without_operator_notation` |

The generated test covers 128 terms by default. Set `LAM_TERM_CASES` and
`LAM_FUZZ_SEED` for larger reproducible runs. It compares original and
read-back term identity; shared-variable regressions check identity and
nonidentity separately. This tests agreement of this reader and writer,
not independent conformance of either to every syntax requirement.

The new writer renders a complete term before writing. Cycles raise
representation_error(cyclic_term); recursive rendering beyond 256 levels
raises resource_error(finite_memory). These are explicit implementation
policies pending the cyclic-term/resource audit. Term reading currently
uses the existing parser, with its remaining lexical limitations, and applies
character conversion before tokenization. write/1–2 share the write_term
renderer with numbervars(true), including in the heap engine. Full published
clause and error-precedence review is still outstanding.

Supplemental reference: [GNU Prolog term I/O](https://www.gprolog.org/manual/html_node/gprolog038.html).
Standard read options, the three boolean write options and the Cor.3
variable_names write option are implemented; GNU-specific options are not
treated as ISO requirements.

## Character conversion and writer alignment evidence

`tests/test_iso_char_conversion.rs` covers nonidentity mapping enumeration,
replacement/removal, query snapshots across mutations, persistence across
failure/exceptions/answer collection, argument errors, flag on/off behavior,
quoted-text and character-code preservation, unchanged raw get_char input,
Unicode lookahead, converted layout/comments/full stops, and source directives
that affect later source text. Generated conversion tables are checked against
an independent single-pass character model. Conversion is not recursive:
with a→b and b→c, an input a becomes b. Enumeration snapshots preserve the
mapping visible at entry even if mappings are changed before redo.

Source and stream reading share a scanner. The source loader retains its
existing extension accepting adjacent clauses without layout after a full
stop (e.g. `p(a).p(b).`); stream read/read_term require a lexical full stop.
Strict source syntax and the complete lexical/corrigenda audit remain open.

The term-I/O suite also checks write/1–2 defaults, runtime operators, cycle
errors before output, current/explicit streams and agreement between heap
and reference execution. Heap-supported programs retain heap execution;
output structures are converted to ordinary terms for the common renderer.
This adds allocation when writing compound heap terms; solver instructions
are unchanged. No performance equivalence is claimed without benchmarking.

Supplemental references: [WG17-hosted character-conversion discussion](https://www.complang.tuwien.ac.at/ulrich/iso-prolog/pllib-2012-06-07.htm)
and [GNU term I/O](https://www.gprolog.org/manual/html_node/gprolog038.html).
The complete normative clause audit remains necessary.

## Additional gaps closed by the ledger

Curly-bracket terms now parse as the empty-brace atom or the unary brace
functor, including nested and comma-containing terms (`test_iso_syntax`).
`halt/0` and `halt/1` now propagate an uncatchable processor termination
request through meta-calls and answer collectors. Invalid halt arguments
remain catchable errors; output streams are flushed before termination.
The CLI maps integer exit statuses to their low eight bits on the declared
Linux target; Rust embedding callers receive `MachineError::Halt(status)`
without terminating the host process. Raw LAM's older halt builtin retains
its VM-local stop behavior. These changes have regressions in
`test_iso_halt`; their normative audits remain pending.

## Mac implementation and validation checkpoint

File-aware compilation is available as `compile_prolog_file(path)` and is
used by the CLI. Includes are resolved relative to their containing file;
paths without an extension may resolve to `.pl`. Include text shares its
owner's unit and reader settings. ensure_loaded uses canonical paths to
load each unit once, including cyclic dependencies. Recursive textual
includes are rejected; source nesting is limited to 128 files. Serialized
LAM files embed loaded clauses and do not need the source files at execution.

Definitions declared multifile in their defining units accumulate. Later
completed units replace previous non-multifile definitions. Initializers
are deferred until their unit is loaded, with dependencies before parents
and source order within each unit. This is a batch compiler, not a runtime
consult/reconsult system. Arbitrary load-time execution and complete directive
error/initialization semantics still require normative review.

once/1 now retains the first answer with an opaque cut scope; exceptions and
invalid callable arguments use the existing meta-call machinery. The debug
flag enables a noninteractive instruction trace on stderr, including PC and
instruction text, and is persistent across backtracking and collectors.
Disabling it stops tracing. Breakpoints and an interactive debugger are not
provided by this implementation policy.

The external syntax subset now contains twelve adapted WG17 cases. It caught
and fixed acceptance of raw control characters in quoted text. Backslash-newline
continuation remains supported, including preservation of following spaces.
This subset is explicitly incomplete.

Run `python3 scripts/conformance.py --run --require-local-tests` on the Mac
for a fresh local closeout report. Both declared platforms, full normative
reviews, complete independent-suite coverage and the complete inventory are
still required by `--require-complete`. Passing the Mac gate is not full ISO
sign-off and does not assert that no further Mac-fixable bugs exist.

## Corrigendum 3 review checkpoint

Inventory 0.3.0 records 17 additional focused requirements. The
[review and remaining checklist](../conformance/CORRIGENDUM_3.md) links the
published corrigendum and independent test source. `test_iso_cor3` covers
writer variable names, option errors, brace/operator/minus notation, declared
bar parsing, integer negative powers, empty source, existential goal shape,
processor errors and converted clause bodies.

The changes fix demonstrated gaps; they do not establish full compliance.
In particular, `^` with integer operands no longer silently produces a float
for negative exponents: nonunit nonzero bases require a float, unit bases
produce integers, and zero to a negative power remains undefined. `**` and
explicit floating-point alternatives retain their existing behavior.

Clause inspection now exposes variable goals as call/1, including within
conjunction, disjunction and if-then. Ordinary predicate arguments are not
recursively converted. Writer/parser changes preserve unary-minus structures
and declared bar operators during round trips. Existing expected output was
updated for the required spaced prefix-minus notation.

## Numeric text conversion checkpoint

`number_chars/2` and `number_codes/2` now parse complete input lists even when
the numeric argument is bound; partial lists generate output using ordinary
unification. Character validation reports character errors for noncharacters.
The focused tests retain WG17 provenance and run both CLI paths.

Inventory 0.5.0 recorded a lexical-isolation gap; 0.6.0 closes it with a
dedicated numeric entry point that shares unsigned-token scanning with source
parsing. It accepts leading layout/comments and whitespace after minus, but
requires the numeric token to consume the remaining input. General expressions,
parentheses, trailing layout and comments after minus are rejected. Runtime
operator declarations and character-conversion settings do not affect numeric
conversion. Selected WG17 lexical cases run through both conversion predicates
and both CLI paths. Full numeric range/error and character-code lexical audits
remain necessary before claiming complete conversion compliance.

## Character-code lexical checkpoint

Inventory 0.7.0 adds regressions for doubled apostrophes, rejected raw controls,
empty-atom operators adjacent to zero, and continued quoted operators. The
shared numeric scanner and source/stream boundary scanner were corrected
together. An existing test fixture used the previously accepted single quote
form and now uses the standard doubled form. Four additional WG17 syntax
cases (116, 117, 177, 213) provide independent expectations. Numeric range/error
classification remains a separate audit item.

## Numeric representation checkpoint

Inventory 0.8.0 preserves `representation_error(number)` for numeric literals
outside the processor's signed 61-bit integer or finite binary64 range, including
nonzero floating literals rounded to zero. Syntax failures retain `syntax_error`;
arithmetic failures retain `evaluation_error`. Integer bounds are checked after
sign folding so the minimum integer remains readable. Both conversion predicates
and stream readers have boundary regressions, including reading the next term
after an error. The floating policy matches a permitted outcome in
[WG17 cases 80 and 82](https://www.complang.tuwien.ac.at/ulrich/iso-prolog/number_chars_cont).
This closes the demonstrated error-classification defect, not the full normative
audit or the remaining independent-suite coverage.
