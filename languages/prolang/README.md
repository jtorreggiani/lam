# Prolang

Prolang is a controlled-English language for describing a domain, stating facts,
and asking what follows from them. Run the examples from the repository root.

```sh
cargo run -- languages/prolang/examples/solar.pln --execute
cargo run -- languages/prolang/examples/mentors.pln --execute
```

Use `--check` to validate a program. Omit both flags to compile a standalone
`.lam` file, then run it with `cargo run -- languages/prolang/examples/mentors.lam`.

## Describe a domain

```text
A person is a kind of thing.
An engineer is a kind of person.
A person can mentor a person.
A person can recommend a person.

Ada is a person.
Lin is an engineer.
Jo is a person.
Ada mentors Lin.
Lin mentors Jo.
```

Declare words before using them. Kinds form a tree rooted at `thing`. An
engineer can appear anywhere a person is expected. Each capitalized name has
one declared kind. Use rules to derive additional memberships. Declare a name
with `The` to keep the article in answers. A relation's statement form is
its infinitive plus `s`. Use `#` for comments through the end of a line.

## Join facts with rules

```text
If a person called X mentors a person called Y
and Y is an engineer
and Y mentors a person called Z, then X recommends Z.

What does Ada recommend?
```

The answer is `Ada recommends Jo.` Both mentoring facts must involve the
same middle person, and that person must be an engineer.

- Each `a person` introduces a fresh variable in a relation. Add `called X`
  to refer to it again within the rule. Labels are capitalized, case-sensitive,
  and cannot shadow a declared name or article. Different variables may
  match the same entity.
- Use `the person` when exactly one variable was introduced as a person.
  Use a declared name such as `Ada` to match a specific individual.
- Join conditions with `and`. Each condition can test a relation or kind
  membership. A membership test such as `Y is an engineer` filters matches.
  Relation signatures are checked against the original declared types.
- The conclusion can assert one relation or kind membership. Every variable
  in it must already appear in a condition. Several rules can contribute
  answers to the same question.

## Ask questions

| Question | Result |
| --- | --- |
| `Does Ada mentor Lin?` | Check a relation |
| `Is Lin a person?` | Check membership, including inherited kinds |
| `What mentors Lin?` | List subjects |
| `What does Ada mentor?` | List objects |
| `What is an engineer?` | List members, including derived memberships |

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
