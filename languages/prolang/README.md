# Prolang

Prolang is a controlled-English language for describing a domain, stating facts,
and asking what follows from them. Run the examples from the repository root.

```sh
cargo run -- languages/prolang/examples/team.pln --execute
```

Use `--check` to validate a program. Omit both flags to compile a standalone
`.lam` file, then run it with `cargo run -- languages/prolang/examples/team.lam`.

## Grammar and generated programs

The [English grammar](grammar/english.pest) generates the Rust parser at
build time. The same productions supply a [GBNF grammar](generated/english.gbnf)
for constrained generation in llama.cpp. Use its `root` rule for a complete
program. Run `cargo run -- path/to/program.pln --check` to catch undeclared
words, ambiguous variables, and invalid formula calls before execution.

See the [language specification](SPECIFICATION.md) for the semantics and
instructions for regenerating the grammar. The [Prolog comparison](PARITY.md)
tracks supported operations and remaining gaps.

A [VSCode extension](../../editors/vscode/README.md) provides syntax
highlighting for `.pln` files; `tests/test_prolang_tm_grammar.rs` keeps its
keyword lists in sync with the Pest grammar.

## Which assignments need a budget review?

The [project example](examples/projects.pln) joins allocations, hourly rates,
budgets, and reporting lines. Run it from the repository root.

```sh
cargo run -- languages/prolang/examples/projects.pln --execute
```

Use a property for a value associated with an entity. Use a named relation
when several values belong to the same fact.

```text
An employee is a kind of thing.
A project is a kind of thing.
An employee has an hourly rate of type number.
An employee has a title of type text.
Define allocation(Employee as employee, Project as project, Hours as number).

Lin is an employee.
Apollo is a project.
Lin has an hourly rate of 125.
Lin has a title of "Team Lead".
allocation(Lin, Apollo, 40).

What is the title of Lin?
Find Employee and Cost where
    allocation(Employee, Apollo, Hours)
    and Employee has an hourly rate of Rate
    and compute Cost as Hours * Rate?
```

The first question prints `"Team Lead"`. The second prints
`Employee = Lin, Cost = 5000.` The repeated `Employee` matches the same
individual in both conditions. The result includes just the requested fields.

The full program gives the calculation a name so other queries can reuse it.

```text
Define estimate(Employee as employee, Project as project, Cost as number).
Let labor_cost(hours, rate) = hours * rate.

If allocation(Employee, Project, Hours)
and Employee has an hourly rate of Rate
and compute Cost as labor_cost(Hours, Rate),
then estimate(Employee, Project, Cost).
```

The final query selects assignments that individually consume more than 40%
of their project's budget. It returns the responsible manager as well.

```text
Find Manager, Employee, Project and Cost where
    estimate(Employee, Project, Cost)
    and Manager manages Employee
    and Project has a budget of Budget
    and Cost > Budget * 0.4?
```

```text
Manager = Maya, Employee = Lin, Project = Apollo, Cost = 5000.
```

For another use of the same data model, the [payroll example](examples/payroll.pln)
derives a weekly pay property from hours and an overtime formula. It then
finds each manager whose report earned more than 1,200 that week.

### Choosing a query

| Question | Result |
| --- | --- |
| `Does allocation(Lin, Apollo, 40)?` | Check a specific assignment |
| `What is the hourly rate of Lin?` | List the matching property values |
| `Find Worker where allocation(Worker, Apollo, Hours)?` | One row per matching assignment |
| `Find Worker and Hours where allocation(Worker, Apollo, Hours) and Hours > 35?` | Filter and project two columns |

Declared names such as `Lin` are constants. Other capitalized arguments in
a `Find` query bind variables. Use a different variable label if the spelling
is already a name. Every projected variable must be bound by the conditions.
Use `compute Total as ...` to bind a fresh number and `=` to compare two
known numbers. Conditions run from left to right.

### Structured values

```text
Define reading(Device as symbol, Location as compound, Value as number).
reading(sensor1, point(2, 3), 18.5).
Find Device and Y where reading(Device, point(2, Y), Value) and Value > 18?
```

This prints `Device = sensor1, Y = 3.` The pattern fixes the first coordinate
and binds the second. A compound in a relation is data, even when its name
also identifies a mathematical function.

## Who reviews Kai's lab booking?

In the [team example](examples/team.pln), a reviewer needs two qualifications.
They must be above the applicant in the chain of command and control the
requested resource.

```text
Maya (director, controls the lab)
├── Lin (manager)
│   └── Kai (applicant)
└── Sam (manager, controls the lab)
```

| Question | Answer | Reason |
| --- | --- | --- |
| Who manages Kai? | Lin | Kai reports directly to Lin. |
| Who oversees Kai? | Lin and Maya | Lin reports to Maya. |
| Who controls the Lab? | Maya and Sam | Both are listed as resource owners. |
| Who reviews the Booking? | Maya | Only Maya appears in both lists. |

Try adding `Lin controls the Lab.` after the other resource facts. Run the
program again and both Lin and Maya will appear as reviewers. The rule
lists every eligible reviewer. It does not record anyone's approval.

## Build a calculator

The [budget calculator](examples/budget.pln) asks how long the team can
book eight lab stations at 12.50 credits per station per hour.

```text
Let budget = 600.
Let hourly_rate = 12.50.
Let cost(hours, stations) = hourly_rate * hours * stations.
Let remaining(hours, stations) = budget - cost(hours, stations).

What is cost(5, 8)?
What is remaining(5, 8)?
Is cost(6, 8) <= budget?
Is cost(7, 8) <= budget?
What is floor(budget / cost(1, 8))?
```

Run it with `cargo run -- languages/prolang/examples/budget.pln --execute`.

```text
500.0
100.0
Yes.
No.
6
```

Five hours costs 500 credits and leaves 100. Six hours fits the budget
exactly. Seven exceeds it. The last expression computes the maximum number
of whole hours directly.

Use `Let` for a constant or a formula with named inputs. Define each name
once, before using it. Names start with a lowercase letter and can include
digits and underscores. Parameters are local to the formula. A formula can
call earlier formulas, as in the [geometry calculator](examples/geometry.pln).
Formulas accept numeric values and return a single number. They are evaluated
when called. Recursive formulas and solving equations for unknowns are
outside this syntax.

| Expression | Meaning |
| --- | --- |
| `What is 2 + 3 * 4?` | Multiplication precedes addition. Use parentheses to group operations. |
| `What is -2 ^ 2?` | Powers bind before unary signs and associate to the right. The result is −4. |
| `What is 2 ** -3?` | Floating-point power. Use `^` for exact nonnegative integer powers. |
| `What is 7 / 2?` | Floating-point division gives 3.5. |
| `What is 7 // 2?` | Integer division truncates toward zero. |
| `What is 7 % 2?` | Integer modulo gives 1. The result takes the divisor's sign. |
| `Is 3 * 4 = 12?` | Compare numbers with `=`, `!=`, `<`, `<=`, `>`, or `>=`. |

Built-in constants are `pi` and `e`. Functions include `abs`, `sign`, `sqrt`,
`min`, `max`, `exp`, `log` (natural logarithm), `sin`, `cos`, `tan`, `asin`,
`acos`, `atan`, and `atan2`. Angles use radians. Use `float` to convert a number
to floating point and `floor`, `ceiling`, `round`, or `truncate` on floats.

Integers range from −2⁶⁰ to 2⁶⁰−1. Decimal and scientific literals such as
`0.25` and `2.5e-1` use finite binary64 arithmetic, so rounding can affect
equality. Use integer units for exact quantities. The parser limits the size
of individual expressions to guard against excessive nesting.

`--check` validates names, argument counts, syntax, and literal ranges.
Division by zero, invalid function domains, and overflow stop execution.
A false numeric comparison prints `No.` An unproved knowledge claim still
prints `I do not have that information.`

## Describe a domain

```text
A person is a kind of thing.
A person can manage a person.
A person can oversee a person.

Maya is a person.
Lin is a person.
Kai is a person.

Maya manages Lin.
Lin manages Kai.
```

Declare words before using them. Kinds form a tree rooted at `thing`. An
engineer can appear anywhere a person is expected. Each capitalized name has
one declared kind. Use rules to derive additional memberships. Declare a name
with `The` to keep the article in answers. A relation's statement form is
its infinitive plus `s`. Use `#` for comments through the end of a line.

## Join facts with rules

```text
If a person called Lead manages a person called Staff,
then Lead oversees Staff.

If a person called Lead manages a person called Manager
and Manager oversees a person called Staff,
then Lead oversees Staff.

Who oversees Kai?
```

The first rule gives `Lin oversees Kai.` The second rule combines
`Maya manages Lin.` with that result to derive `Maya oversees Kai.`
The same rule works for additional management levels.

- Each `a person` introduces a fresh variable in a relation. Add `called Lead`
  to refer to it again within the rule. Labels are capitalized, case-sensitive,
  and cannot shadow a declared name or article. Different variables may
  match the same entity.
- Use `the person` when exactly one variable was introduced as a person.
  Use a declared name such as `Maya` to match a specific individual.
- Join conditions with `and`. Each condition can test a relation or kind
  membership. A membership test such as `Lead is a director` filters matches.
  Successful membership tests can narrow a variable’s kind for later conditions.
- The conclusion can assert one relation or kind membership. Every variable
  in it must already appear in a condition. Several rules can contribute
  answers to the same question.

## Ask questions

For people, you can use `Who` in place of `What`. Both use the same query logic.

| Question | Result |
| --- | --- |
| `Does Maya manage Lin?` | Check a relation |
| `Is Lin a person?` | Check membership, including inherited kinds |
| `Who manages Lin?` | List subjects |
| `Who does Maya manage?` | List objects |
| `What is a resource?` | List members, including derived memberships |

Questions run in source order against the whole program. A yes/no question
stops at the first proof. A listing prints one sentence per proof, so the
same answer can appear more than once. With no proof, either form answers
`I do not have that information.`

Rules use left-to-right, depth-first search. Recursive rules can run forever
on cyclic data. The [mentors example](examples/mentors.pln) shows a second
rule using the recommendations derived by the first.

The [routes example](examples/routes.pln) uses a direct rule and a recursive
rule to follow a chain of stations. It asks for destinations from North and
then for origins that serve West.
