# Prolang English

Prolang is a logic programming language for writing executable knowledge
bases in controlled English. A `.pln` file can describe a reporting structure,
state a policy, calculate a cost from stored facts, and ask for the people or
values that satisfy the policy. The compiler runs those queries on LAM.

Start with the [team example](examples/team.pln). For the full language
rules, see the [specification](SPECIFICATION.md). The [Prolog comparison](PARITY.md)
tracks which operations the two frontends share.

## Who can review Kai’s lab booking?

Run this from the repository root with Rust and Cargo installed.

```sh
cargo run -- languages/prolang/examples/team.pln --execute
```

Kai reports to Lin, who reports to Maya. Sam also reports to Maya.
The policy requires a reviewer to be in the applicant’s chain of command
**and** control the requested resource. The program asks four questions.

| Question | Answers | Why |
| --- | --- | --- |
| Who manages Kai? | Lin | Lin is the direct manager. |
| Who oversees Kai? | Lin, Maya | The oversight rule follows the chain of command. |
| Who controls the Lab? | Maya, Sam | The program states both facts. |
| Who reviews the Booking? | Maya | Only Maya satisfies both conditions. |

The example models eligibility. It does not record an approval or change the
booking. Try adding `Lin controls the Lab.` to a copy of the file. Both Lin
and Maya then qualify.

## Write a complete program

Save this as `work.pln`. Each Prolang code block in this guide is a separate
program.

```pln
A person is a kind of thing.
A person can manage a person.
A person can oversee a person.

Maya is a person.
Lin is a person.
Kai is a person.
Maya manages Lin.
Lin manages Kai.

If a person called Lead manages a person called Staff,
then Lead oversees Staff.

If a person called Lead manages a person called Manager
and Manager oversees a person called Staff,
then Lead oversees Staff.

Who oversees Kai?
Does Maya manage Kai?
```

```text
Lin oversees Kai.
Maya oversees Kai.
I do not have that information.
```

The first rule covers direct reports. The second reuses the first result
to follow another management level. The last question asks about **direct**
management. Prolang has no proof of that claim, so it reports that the
information is missing.

- Declare kinds, names and verbs before using them. Kinds form a tree under
  `thing`. A name has one declared kind. Rules can derive other memberships.
- Declare a verb with its infinitive, as in `can manage`. Statements use
  the infinitive plus `s`. Prolang has no irregular-verb dictionary.
- In an English rule, `a person` introduces a variable. Give it a label
  with `called` when several people are involved. Reuse the label to require
  the same individual. Use `the person` only when there is exactly one
  such introduction.
- Use `and` to join conditions. The conclusion follows `, then`. End
  statements with a period and questions with a question mark.

### Check, run, or compile

```sh
cargo run -- work.pln --check
cargo run -- work.pln --execute
cargo run -- work.pln
cargo run -- work.lam
```

`--check` compiles without executing or writing an image. `--execute`
(or `-x`) runs the source directly. Omitting the flag writes or replaces
the sibling `work.lam`. Running the image prints a file banner followed by
the same answers. The default Cargo build includes the `prolang` feature.

## Calculate over facts

A property associates an entity with a value. A formal relation gives a
name to a fact involving several values. In this example the hourly rate
belongs to the employee, while hours belong to an employee **and** a project.

```pln
An employee is a kind of thing.
A project is a kind of thing.
An employee has an hourly rate of type number.
An employee has a title of type text.
Define allocation(Worker as employee, Project as project, Hours as number).
Define estimate(Worker as employee, Project as project, Cost as number).

Lin is an employee.
Kai is an employee.
Apollo is a project.
Lin has an hourly rate of 125.
Kai has an hourly rate of 100.
Lin has a title of "Team Lead".
allocation(Lin, Apollo, 40).
allocation(Kai, Apollo, 30).

Let labor_cost(hours, rate) = hours * rate.

If allocation(Worker, Project, Hours)
and Worker has an hourly rate of Rate
and compute Cost as labor_cost(Hours, Rate),
then estimate(Worker, Project, Cost).

What is the title of Lin?
Does allocation(Kai, Apollo, 30)?
Find Worker and Cost where estimate(Worker, Apollo, Cost)?
Find Worker where estimate(Worker, Apollo, Cost) and Cost > 4000?
```

```text
"Team Lead"
Yes.
Worker = Lin, Cost = 5000.
Worker = Kai, Cost = 3000.
Worker = Lin.
```

The rule first binds `Worker`, `Project` and `Hours` from an allocation.
The same `Worker` selects the hourly rate. Only then can `compute` bind a
fresh value for `Cost`. The final question uses the cost as a filter and
prints just the requested worker.

[Projects](examples/projects.pln) adds reporting lines and compares **each
assignment** with 40% of its project’s budget. [Payroll](examples/payroll.pln)
derives a weekly pay property using an overtime formula. Neither example
sums separate records. Each matching record contributes a proof.

## Choose a question

| Form | What it returns |
| --- | --- |
| `Is Kai a person?` | Checks membership, including inherited and derived membership |
| `Does Lin manage Kai?` | Checks a specific English relation |
| `Who manages Kai?` | Lists matching subjects |
| `Who does Lin manage?` | Lists matching objects |
| `What is a person?` | Lists members of a kind |
| `What is the title of Lin?` | Prints each matching property value |
| `Does allocation(Lin, Apollo, 40)?` | Checks a formal relation with all arguments supplied |
| `Find Worker and Hours where allocation(Worker, Apollo, Hours)?` | Prints a row of selected bindings per proof |
| `What is 7 / 2?` | Prints the calculated value, `3.5` |
| `Is 7 / 2 = 3?` | Prints the numeric truth value, `No.` |

`Who` and `What` are interchangeable for listings and property questions.
Use `What is` for arithmetic. All questions run in their written order
against the complete knowledge base, including later facts and rules.

### Avoid accidental variables

In `Find`, a bare capitalized argument can be a variable. For example,
if `Apollo` is declared but `Appolo` is not, the typo in
`Find Worker where allocation(Worker, Appolo, Hours)?` can match **every
project**. Use `the Apollo` in that position to require a declared entity.
Then `the Appolo` fails validation. This distinction also applies to formal
calls and properties in rule conditions.

### Expect one answer per proof

Property facts accumulate. Adding a rate does not replace an old rate.
Reusing a variable enforces equality. Using two variables asks for every
matching combination.

```pln
A person is a kind of thing.
A person has a rate of type number.
Lin is a person.
Lin has a rate of 5.
Lin has a rate of 7.

Find X and Y where Lin has a rate of X and Lin has a rate of Y?
```

```text
X = 5, Y = 5.
X = 5, Y = 7.
X = 7, Y = 5.
X = 7, Y = 7.
```

If a rate changes over time, consider a relation with an explicit period
field and select a period in the query. Prolang has no automatic selection
of the latest value, deduplication, or grouping.

## Match structured data

```pln
Define reading(Device as symbol, Location as compound, Value as number).
reading(sensor1, point(2, 3), 18.5).
reading(sensor2, point(4, 1), 20).
Find Device and Y where reading(Device, point(2, Y), Value) and Value > 18?
```

```text
Device = sensor1, Y = 3.
```

The pattern fixes the first coordinate and binds the second. The lowercase
symbol `sensor1`, a declared entity `Sensor1`, and the text `"sensor1"` are
different values. A compound argument is data. A function with the same
spelling is evaluated only in an arithmetic expression.

## Build a calculator

```pln
Let budget = 600.
Let cost(hours, stations) = 12.50 * hours * stations.
What is cost(5, 8)?
Is cost(7, 8) <= budget?
What is floor(budget / cost(1, 8))?
```

```text
500.0
No.
6
```

Use `Let` for a numeric constant or formula. A formula can call earlier
formulas. Use `compute` inside rules and `Find` queries. The `=` operator
compares two known numbers. It cannot solve for an unknown. See the
[numeric reference](SPECIFICATION.md#numeric-expressions) for operators,
functions, rounding, and limits.

## Current boundaries

- The grammar accepts specific sentence forms. New formal relations use
  positional calls such as `allocation(Lin, Apollo, 40)`.
- Search is depth-first. A recursive cycle can keep a query running forever,
  even if a later rule could answer it. There is no automatic cycle detection.
- The language supports positive rules and structural matching. It lacks
  list syntax, explicit negation, general disjunction, aggregation, recursive
  `Let` definitions, and programmable I/O.
- `--check` validates a program without evaluating it. Division by zero and
  arithmetic overflow can still stop execution.

## Examples and tools

| Example | Focus |
| --- | --- |
| [Team](examples/team.pln) | Chain of command and resource review |
| [Projects](examples/projects.pln) | Costs, management, and budget filters |
| [Payroll](examples/payroll.pln) | Derived pay and overtime |
| [Solar system](examples/solar.pln) | Kind hierarchy and classification |
| [Mentors](examples/mentors.pln) | Shared variables across conditions |
| [Routes](examples/routes.pln) | Recursive reachability in both directions |
| [Budget](examples/budget.pln) | Capacity and numeric comparisons |
| [Geometry](examples/geometry.pln) | Composing formulas |

The [VS Code extension](../../editors/vscode/README.md) highlights `.pln`
files. The [Pest grammar](grammar/english.pest) generates the Rust parser
and feeds the [GBNF exporter](examples/export_gbnf.rs). Use the `root` rule
of [english.gbnf](generated/english.gbnf) for constrained generation in
llama.cpp. Always check generated source with `lamc file.pln --check`.
The grammar alone cannot resolve names or verify types.
