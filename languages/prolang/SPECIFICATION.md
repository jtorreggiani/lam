# Prolang English

[The Pest grammar](grammar/english.pest) defines English syntax. The
compiler recognizes the whole file before resolving declarations in source
order. A valid program must pass both stages. This document describes the
meaning of the grammar's productions. See the [guide](README.md) for examples.

## Lexical rules

A file contains zero or more statements. A period ends a declaration, fact,
formula, or rule. A question mark ends a query. Statements can span lines.
Outside quoted text a hash begins a comment through the next line feed or end of input.
`gap` requires separation between words. `ws` permits zero or more spaces,
line breaks, other Unicode whitespace characters, or comments.

Function words use ASCII case-insensitive matching. A vocabulary word starts
with a lowercase ASCII letter, a name or rule label with an uppercase one.
Subsequent characters can be ASCII letters, digits, or underscores.
Names retain their declared spelling and article for answers and resolve
by lowercase key. The terminator distinguishes a statement about a name
such as `Who` from a question.

## Declarations and knowledge

- `kind_decl` adds a kind under a previously known parent. The root is
  `thing`. An instance of a kind is an instance of its ancestors.
- `relation_decl` assigns subject and object kinds to a binary relation.
  Its statement form appends `s` to the declared infinitive. Questions with
  `does` use the infinitive.
- `name_decl` introduces one individual of one declared kind. The lexicon
  checks duplicates, vocabulary collisions, reserved words, and the
  compiler's reserved `prolang_` prefix. User predicates that would invoke
  a Prolog built-in receive a distinct internal key.
- `fact` asserts a relation between two declared individuals. Each argument
  must have its declared position's kind or a descendant kind.
- `conditional` joins one or more conditions left to right. An indefinite
  argument creates a fresh variable in the conditions. A label introduced
  with `called` refers to that variable within the rule. A definite kind
  reference must select exactly one variable introduced with that kind.
  Variables may unify with the same individual. The conclusion can reuse
  variables and constants and cannot introduce a new variable.
- A membership condition filters proofs. Static relation checks use the
  declared kinds and earlier membership conditions. Narrow variable kinds may require a membership check at
  runtime. A conclusion can derive a relation or an additional membership.

## Formal relations and properties

`Define allocation(Worker as employee, Hours as number).` declares a relation
with positional fields. Field names must be unique within the declaration.
A name has one signature, which can have zero fields. Each call must match
its arity. `Does allocation(Lin, 40)?` tests a ground call. Formal relations,
English verbs, properties, and mathematical functions have separate names
internally. A formal call always targets a declared Prolang relation.

| Field type | Accepted values |
| --- | --- |
| A declared kind | Named entities of that kind and its descendants |
| `number` | Signed integers and finite floats |
| `text` | Double-quoted, single-line text with `\\` and `\"` escapes |
| `symbol` | A lowercase-starting word such as `pending` |
| `compound` | A lowercase functor and one or more fields, such as `point(2, 3)` |
| `any` or omitted type | Any of the above |

`Lin`, `lin`, and `"Lin"` denote three different values. Compound arguments
can nest. Calls unify arguments structurally, including repeated variables.
Numeric unification distinguishes integer and float types. Numeric comparison
allows mixed types.

`An employee has an hourly rate of type number.` declares a property with
one owner kind and one value type. The name can contain several words,
with `of` reserved as the separator. Properties are binary relations. Each
asserted or derived value supplies a proof. There is no implicit replacement
or uniqueness constraint. `What is the hourly rate of Lin?` prints one value
per proof. Entity-valued properties also support `Who is the manager of Lin?`.

## Binding and projection

`Find X, Y and Z where ...?` projects distinct variable labels in written
order. Each successful proof emits one row, including repeated rows. A
query with no proof uses the unknown-information response. Only projected
variables appear in the output.

- Arguments of formal facts and ground questions must be constants. In
  conditions, a bare capitalized argument of a formal call or property
  resolves to a bound variable or declared name first. Otherwise it introduces
  a variable with the field's type. An explicit article on a name requires
  an existing entity. In a `Find` query, ordinary English relations can also
  introduce bare variables. In English rule conditions use `a person called X`
  to introduce a variable for an ordinary verb.
- Each rule and query has a fresh scope. Membership checks refine variable
  kinds for subsequent goals. A typed call can establish the type of an
  untyped argument. A conclusion may construct compound values from bound
  variables. It cannot introduce a variable or assume an unproved type.
- `compute Cost as Hours * Rate` and `Cost is computed as Hours * Rate`
  bind a fresh numeric variable. Formula calls and comparisons can use
  earlier numeric bindings. A known nonnumeric input is a static error.
  An untyped field used as a number first undergoes a runtime number test.
  Nonnumeric rows fail that test without interpreting data as code.
- A comparison filters proofs. Its operands must already have values.
  Use `compute` for calculation. A named relation in a term position
  denotes a data constructor, not a subquery.

## Numeric expressions

`formula` defines a constant or a function with distinct local parameters.
The definition becomes available after its body resolves. A call must
match the arity of an earlier formula or a supported numeric operation.
The [numeric resolver](src/en/semantic/math.rs) defines built-in names and
arities. Parameters take precedence over constants within the formula.

The grammar encodes left-associative addition and subtraction, then products,
division and modulo, then unary signs, then right-associative powers. Thus
`-2^2` evaluates to −4. A decimal point belongs to a number when surrounded
by digits. Scientific notation requires exponent digits. Arithmetic follows
[LAM's numeric domains](../../SPECIFICATION.md#numeric-domains-and-operation-selection).
`%` denotes `mod`. Runtime arithmetic exceptions abort execution.

The compiler bounds recursive parsing and expression construction. It allows
up to 256 arithmetic operators and opening parentheses combined between
statement or comparison boundaries. Comments, quoted text and exponent signs do not count.

## Questions and execution

Questions run in source order against the complete knowledge base. A ground
knowledge question stops at its first proof. A listing emits one sentence per
proof, preserving duplicates. Both use the unknown-information response on
exhaustion without a proof. Numeric calculations print one value. Numeric
comparisons print `Yes.` or `No.` Search uses ordered depth-first execution.
Cyclic rules can diverge.

The [semantic pass](src/en/semantic.rs) constructs the language-neutral AST.
The [compiler](src/compiler.rs) lowers it to Prolog AST for the shared LAM
compiler, loader, and driver. Serialized images contain the answer logic.

## Grammar maintenance

Edit `grammar/english.pest`, then regenerate the [GBNF file](generated/english.gbnf)
and run the checks from the repository root.

```sh
cargo run -p lam-prolang --example export_gbnf
cargo test -p lam-prolang
cargo test --test test_prolang
```

The [exporter](examples/export_gbnf.rs) reads the Pest grammar AST before
optimization. It translates explicit sequences, choices, repetition,
optional groups, literals, and the character classes used here. The exporter also handles negated character sets in comments and text,
and the exclusion of the property separator. Unsupported predicates
and implicit spacing fail export. The compiler adds whole-file anchors and
a flat resource check outside the exported grammar.

GBNF alternatives have no PEG priority. Keep overlapping sentence alternatives
distinguishable by their complete forms, including punctuation. Put longer
operators before their prefixes in Pest. Check both accepted and rejected
examples when introducing new alternatives. The export constrains syntax.
It cannot enforce the lexicon, variable scope, arities, type checks, numeric
bounds, or termination. Validate generated programs with `lamc --check`.
