# Prolang English language specification

This document describes the implemented `.pln` frontend. The [Pest grammar](grammar/english.pest)
defines syntax. The [semantic pass](src/en/semantic.rs) resolves names,
checks types and builds the [AST](src/ast.rs). The [compiler](src/compiler.rs)
lowers the AST through the Prolog frontend and the shared LAM execution
path. See the [user guide](README.md) for complete programs and the
[Prolog comparison](PARITY.md) for the boundaries of the language.

## Program and evaluation order

1. Parse the entire UTF-8 file. Whitespace, comments and an empty file are
   permitted. Any unconsumed input is a syntax error.
2. Resolve statements in source order. Declare vocabulary, entities,
   formal signatures, properties and formulas before referring to them.
   Facts and rules for a declared predicate may follow its first use.
3. Compile the complete knowledge base. Each question receives a fresh
   scope. Questions execute in source order and can use facts and rules
   written later in the file.

For example, the question below sees both facts. Moving the declaration
after the question would instead cause a compilation error.

```pln
Define status(Value as symbol).
status(pending).
Find State where status(State)?
status(done).
```

```text
State = pending.
State = done.
```

## Lexical conventions

- A period ends a statement. A question mark ends a query. Statements may
  span lines. Outside double-quoted text, `#` starts a comment through the
  next line feed or end of file.
- The grammar's `gap` requires separation. `ws` is optional. Both accept
  Unicode whitespace and comments. Punctuation inside text is literal.
- Function words match without regard to ASCII case. A `word` starts with
  an ASCII lowercase letter. A `name` starts with an ASCII uppercase letter.
  The rest may contain ASCII letters, digits and underscores. Use `a` or
  `an` wherever the grammar requires an indefinite article.
- Kinds, verbs, property components, formula identifiers and formal
  predicate names use `word`. Entity names, field labels and logical
  variables use `name`. Entity lookup uses a lowercase key and retains the
  declared spelling for answers. Variable labels are case-sensitive.
- The English lexicon reserves `thing` as the root kind, the `prolang_`
  prefix for compiler use, and the words `a`, `an`, `the`, `is`, `can`, `kind`,
  `of`, `if`, `then`, `does`, and `what`. Other keywords can be contextual.
  In particular, `Who is a person.` can declare an entity named `Who`,
  while `Who is a person?` lists members of a kind.

## Declarations and facts

| Form | Meaning |
| --- | --- |
| `An employee is a kind of person.` | Add one kind with one previously declared parent. |
| `A person can manage an employee.` | Declare the subject and object kinds of a binary relation. |
| `The Intern is an employee.` | Declare an entity and its single initial kind. Preserve the article in English answers. |
| `Maya manages the Intern.` | Assert a binary fact about two declared entities. |
| `Define payment(Worker as employee, Amount as number).` | Declare a formal relation with positional fields. |
| `payment(Lin, 100).` | Assert one ground tuple matching the signature. |
| `An employee has an hourly rate of type number.` | Declare an owner kind and value type for a property. |
| `Lin has an hourly rate of 125.` | Assert one property value. |

### English vocabulary

Kinds form a tree under `thing`. Membership in a child implies membership
in each ancestor. Where a signature expects a kind, a declared descendant
is also valid. The lexicon rejects duplicate declarations and collisions
between kind names, entity keys and either verb form. An entity acquires
additional memberships through rules. Repeating its declaration is an error.

The statement verb is the declared infinitive followed by `s`. A question
using `does` takes the infinitive. Articles on references to declared names
are optional. The article on the declaration determines how the name prints.

### Formal relations and properties

A formal predicate has one signature per name. Field labels are unique
within that signature and describe positions. Calls supply arguments in
that order. Labels do not bind variables outside the declaration. A
zero-field predicate uses parentheses in declarations and calls, as in
`Define ready().`, `ready().` and `Does ready()?`.

A property is a binary relation with a declared owner kind and value type.
Its name is one or more words separated by gaps, with `of` as the delimiter.
`hourly rate` and `hourly_rate` are distinct. The property name has one
signature across the program. Facts and rules can yield several values
for one owner, including repeated values. There is no update or uniqueness
operation implicit in `has`.

Formal relations, properties, English verbs and formulas have separate
lookup rules. For example, `Does rate(5)?` tests a formal fact, whereas
`What is rate(5)?` calls a numeric formula. The compiler isolates domain
predicates from Prolog built-ins. A declared kind called `atom` denotes
membership in that kind.

## Values and matching

| Field type | Accepted values |
| --- | --- |
| A declared kind | Entities of that kind or its descendants |
| `number` | Signed integers and finite floats |
| `text` | Double-quoted single-line text with `\\` and `\"` escapes |
| `symbol` | A lowercase-starting word such as `pending` |
| `compound` | A lowercase-starting functor with one or more arguments, such as `point(2, 3)` |
| `any` | Any of the above, also the default for an untyped formal field |

The built-in field types take precedence over equally spelled kinds in
type annotations. A property always needs an explicit value type.

Facts and ground questions contain no free variables. A nested compound
is data and needs no predicate declaration. Matching checks the functor,
arity, and each argument recursively. A repeated variable must match the
same term at every occurrence. Different variables may match the same term.
An entity `Lin`, a symbol `lin`, and the text `"Lin"` are distinct.

Numeric matching preserves the integer/float distinction. Arithmetic
comparison compares numeric values across those types.

```pln
Define value(X).
value(1).
Does value(1.0)?
Is 1 = 1.0?
```

```text
I do not have that information.
Yes.
```

## Rules, goals and scope

A rule has the form `If condition and condition, then conclusion.` One
condition suffices. A condition can be a membership test, English relation,
property, formal call, computation or numeric comparison. A conclusion
derives one membership, relation, property or formal tuple. It can construct
compound values using bound variables. It cannot introduce variables,
perform an assignment, or assert a comparison.

The compiler resolves each rule or query in a fresh scope. Conditions
execute from left to right. Each successful match supplies its bindings
to the next condition. Failure retries earlier alternatives with their
bindings restored.

### How names bind

| Context | Resolution |
| --- | --- |
| `a person called Lead` in a condition | Introduces a fresh variable of kind `person`. The label is optional and must be unique if supplied. |
| `the person` in a rule or `Find` | Refers to the unique indefinite introduction of exactly that kind. Neither labels inferred from fields nor subtype matches count as introductions. |
| `the Lin` in an entity position | Requires a declared entity. A misspelling is an error. |
| Bare `Lead` in a formal call or property condition | Reuses a bound label or declared entity. An otherwise unknown name introduces a variable with the position’s type. |
| Bare `Lead` in an ordinary English verb or membership condition | A `Find` query can introduce a variable. In a rule use an earlier binding, a declared name, or an indefinite introduction. |
| Conclusion, fact or ground question | Requires an existing binding or declared value. Facts and ground questions have no variable bindings. |
| Numeric expression | A capitalized name must be an earlier numeric binding. Lowercase identifiers refer to formula parameters, constants and functions. |

An explicit `called` label cannot shadow a declared entity or an article.
A declared entity takes precedence over creating a variable. Conversely,
an undeclared bare name in a binding position can broaden a query. Use
a definite article when the argument must be a specific named individual.

### Type checks and calculations

- A narrower indefinite introduction in a broader relation position
  triggers a runtime membership check on its first binding.
- A successful membership condition can refine a variable’s type for
  subsequent goals. A typed call can establish a type for a previously
  untyped variable. The compiler checks the conclusion with those types.
- `compute Cost as Hours * Rate` and `Cost is computed as Hours * Rate`
  evaluate the expression and bind a fresh numeric variable. Rebinding
  an existing label or declared entity is an error.
- A comparison filters proofs and creates no bindings. Its operands must
  already be available. A statically nonnumeric input is an error. An
  `any` binding used in arithmetic first passes a runtime number test.
  Nonnumeric candidates fail that test. In particular, a stored term
  `sqrt(9)` does not execute when matched to an untyped variable.

## Numeric expressions

`Let budget = 600.` defines a numeric constant. `Let cost(h, r) = h * r.`
defines a numeric function. A definition becomes visible after its body
resolves. Names are unique and parameters are local and distinct. A bare
parameter takes precedence over a constant of the same name. Definitions
can use earlier formulas. Forward references and recursive formulas are
rejected. The words `the`, `pi`, `e` and built-in function names cannot be
declared as formula names or parameters.

Expressions use the following precedence from strongest to weakest.
Parentheses override grouping.

| Operators | Meaning |
| --- | --- |
| `^`, `**` | Right-associative powers. `2 ^ 3 ^ 2` gives 512. `**` uses floating point. |
| Unary `+`, `-` | Apply signs after powers. `-2 ^ 2` gives −4. |
| `*`, `/`, `//`, `%` | Left-associative multiplication, float division, integer division toward zero, and integer modulo with the divisor’s sign. |
| Binary `+`, `-` | Left-associative addition and subtraction. |
| `=`, `!=`, `<`, `<=`, `>`, `>=` | One comparison between numeric expressions in a question or condition. |

Integer `^` uses checked integer arithmetic for nonnegative integer
exponents. For negative integer exponents with integer bases, only 1 and
−1 give integer results. Zero raises a domain error and other bases raise
a type error. Use `2 ** -3` for a fractional result.

| Built-ins | Behavior |
| --- | --- |
| `pi`, `e` | Floating-point constants |
| `abs`, `sign`, `float` | Absolute value, sign, conversion to float |
| `sqrt`, `exp`, `log` | Square root, exponential, natural logarithm |
| `sin`, `cos`, `tan`, `asin`, `acos`, `atan` | Trigonometry and inverse functions in radians |
| `floor`, `ceiling`, `truncate`, `round` | Require a float and return an integer. Halfway cases for `round` go away from zero. |
| `min`, `max`, `atan2` | Two arguments. All other functions above take one. |

Integers range from −2⁶⁰ through 2⁶⁰−1. Decimal and scientific literals
such as `12.50` and `2.5e-1` use finite binary64 arithmetic. A decimal
point requires digits on both sides. An exponent requires digits after
its optional sign. Float rounding can affect equality. See
[LAM numeric semantics](../../SPECIFICATION.md#numeric-domains-and-operation-selection).

The parser allows at most 256 arithmetic operators and opening parentheses
combined between statement or comparison boundaries. Comments, quoted text
and exponent signs do not count.

## Queries and observable behavior

| Question | Example output or format |
| --- | --- |
| `Does Maya manage Lin?`, `Is Lin a person?` | `Yes.` followed by the corresponding English sentence |
| `Does payment(Lin, 100)?` | `Yes.` |
| `Who manages Lin?`, `Who does Maya manage?`, `What is a person?` | One English sentence per proof |
| `What is the rate of Lin?` | One value per proof, with text quoted |
| `Find X, Y and Z where ...?` | One row per proof, such as `X = Lin, Y = Apollo, Z = 40.` |
| `What is 7 / 2?` | A single number, `3.5` |
| `Is 3 > 4?` | `No.` for a false comparison and `Yes.` for a true one |

`Who` and `What` have identical semantics for subject, object, kind and
property enumeration. A `Find` projection lists one or more distinct labels
with commas and an optional final `and`. Every selected label must be bound.
Labels print in projection order. Omitting a label does not collapse proofs
that differ only in that binding.

Ground knowledge questions stop at the first proof. On exhaustion with no
proof, ground knowledge questions, listings, property lookups and `Find`
print `I do not have that information.` A declared but empty predicate
fails normally. An undeclared predicate is a compilation error.

Search is depth-first and preserves alternative order and multiplicity.
For a kind, direct name declarations are tried in declaration order, then
inheritance through child kinds in declaration order, then user rules.
Relation facts and rules are tried in source order. Listings currently
probe for a first proof before enumerating from the start. This can repeat
work. The probe does not print rows. Recursion has no automatic tabling or
cycle detection. A divergent branch can prevent later answers or questions.

## Validation and execution

`lamc file.pln --check` parses, resolves and compiles the program. It does
not evaluate expressions or prove termination. For example, `What is 1 / 0?`
passes checking and raises an arithmetic exception when run. Invalid
function domains, arithmetic type errors and overflow can also stop
execution. These errors do not produce a negative answer or cause retry.

`lamc file.pln --execute` and `lamc file.pln -x` run the source. With no
option, the compiler writes a sibling `.lam` image containing the answer
logic. `lamc file.lam` loads that image and prints a banner before the
answers. The source and image paths use the shared loader and driver.
See the [machine specification](../../SPECIFICATION.md).

## Grammar maintenance

Edit [english.pest](grammar/english.pest), regenerate the checked-in
[GBNF](generated/english.gbnf), and run these commands from the repository root.

```sh
cargo run -p lam-prolang --example export_gbnf
cargo test -p lam-prolang
cargo test --test test_prolang --test test_prolang_tm_grammar
```

The [exporter](examples/export_gbnf.rs) translates the supported Pest
productions and rejects unsupported constructs. GBNF alternatives do not
have PEG priority. Keep overlapping forms distinguishable by their complete
syntax, including terminators. Test both accepted and rejected inputs.
The GBNF `root` rule constrains source syntax. Name resolution, type checks,
numeric limits and resource checks remain compiler responsibilities.
The [VS Code extension](../../editors/vscode/README.md) uses a separate
TextMate grammar. Its tests check keyword coverage.
