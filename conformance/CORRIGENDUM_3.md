# Corrigendum 3 implementation review

Reviewed 2026-12-01 against the published text visible in the
[ANSI/DS preview](https://webstore.ansi.org/preview-pages/DS/preview_M318054CURES.pdf),
PDF pages 4–10, and the independent
[WG17 variable-names cases](https://www.complang.tuwien.ac.at/ulrich/iso-prolog/variable_names).
The latter is supplemental test evidence, not a normative replacement.

Inventory 0.3.0 adds 17 focused requirements and retains the broad
`audit.cor-2017` placeholder. These entries are `tested`, not `verified`:
this review does not discharge the base standard, other corrigenda, every
combination of options/errors, or the required Linux evidence.

## Reviewed implementation areas

| Clauses | Evidence in `test_iso_cor3` | Result |
| --- | --- | --- |
| 5.5.12, 8.1.3, 8.14.2.3 | Option errors, full validation, cyclic associations | Fixed |
| 6.2.1 | Empty and layout-only source | Existing behavior confirmed |
| 7.1.6.3 | Unbound and existential collecting goals | Existing behavior confirmed |
| 7.10.4–5 | Names, aliases, duplicates, raw atoms, ignored bound targets | Implemented |
| 7.10.5 | Braces, minus operands, operator atoms, bar round trips | Fixed reader/writer mismatches |
| 8.5.1.4, 8.17.1.4 | Limits and unknown flags | Existing behavior confirmed |
| 8.9.2.1 | Clause inspection of variable and nested control bodies | Fixed metadata conversion |
| 9.3.10.3 | Negative integer powers, float alternatives, extreme exponents | Fixed |

The new tests exercise both source and serialized CLI paths, except the
explicit parser-only and numeric matrix tests. Catch tests require a marker
set by the handler, so silent success cannot masquerade as a correct exception.
The numeric matrix checks 198 base/exponent pairs, including minimum integers
and odd exponents beyond binary64's exact integer range.

## Remaining review work

- 7.8.3.4: audit term-to-body conversion and stack behavior for every control
  construct; these clause-inspection regressions are not a complete review.
- 7.10.3: re-audit existing reader-option tests, especially duplicate options
  and output unification. Preserve the existing ordered-variable regressions.
- 7.10.5: expand the writer matrix across all fixities, precedence boundaries,
  lexical separation, and named variables; inspect default generated names.
- 7.12.2 and 8.1.2.1: review the complete error/type vocabulary and templates.
- 8.10.3.4: reproduce the corrected setof example against the base text.
- 8.11.4.1, 8.11.5.3, 8.11.6.3, 8.14.1.1/3: complete the stream-selection,
  open/close/read option and parser-clause cross-checks.
- 9.3.1.3 and the full 9.3.10 domain: audit evaluated operands, overflow,
  underflow and floating-point boundary behavior beyond this integer fix.
- Expand independent coverage beyond the selected WG17 groups. Record each
  additional source case's expected output/errors and prerequisites.

These remaining items are concrete follow-ups under the retained audit
placeholder, not exclusions or evidence of compliance.

## Power and writer follow-up

Inventory 0.4.0 adds power boundary tests and a 196-case writer matrix across
seven fixities, seven operand shapes and four contexts. Every case runs through
both CLI paths. Floating powers now detect rounded-zero underflow and retain
the sign for odd integer exponents beyond binary64's exact integer range.
Subnormal results, true zero results, undefined domains, overflow and evaluated
operand errors have separate regressions. These close demonstrated defects;
they do not constitute a full floating-point accuracy audit.

## Reader metadata follow-up

Inventory 0.9.0 expands the existing 7.10.3 requirements with nested source
traversal, anonymous-variable identity, and metadata after output unification
binds or aliases source variables. All six orders of the three read options
produce matching metadata. Adapted WG17 cases 32/29 independently check first
occurrence order. A strengthened failure test verifies rollback of both the
term and option output while the stream advances. These cases confirm existing
runtime behavior. Duplicate-option semantics and the broader reader audit remain
open; this does not promote the requirements to normative verification.
