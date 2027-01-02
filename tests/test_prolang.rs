//! End-to-end tests for the prolang frontend: controlled-English source
//! in, English answers out, through the lamc binary.

#![cfg(feature = "prolang")]
use assert_cmd::Command;
use predicates::prelude::*;
use std::io::Write;
use tempfile::Builder;

const SOLAR: &str = "\
A body is a kind of thing.
A planet is a kind of body.
A star is a kind of body.
A satellite is a kind of body.
A body can orbit a body.

The Earth is a planet.
The Moon is a body.
The Sun is a star.

The Earth orbits the Sun.
The Moon orbits the Earth.
If a body orbits a planet, then the body is a satellite.

Does the Earth orbit the Sun?
What orbits the Earth?
Is the Moon a satellite?
Is the Sun a satellite?
";

const SOLAR_ANSWERS: &str = "\
Yes. The Earth orbits the Sun.
The Moon orbits the Earth.
Yes. The Moon is a satellite.
I do not have that information.
";

fn pln_file(source: &str) -> tempfile::NamedTempFile {
    let mut file = Builder::new()
        .suffix(".pln")
        .tempfile()
        .expect("could not create temp file");
    file.write_all(source.as_bytes())
        .expect("could not write temp file");
    file
}

fn lamc() -> Command {
    Command::cargo_bin("lamc").expect("could not find lamc binary")
}

#[test]
fn solar_answers_in_english() {
    let file = pln_file(SOLAR);
    lamc()
        .arg(file.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout(SOLAR_ANSWERS);
}

#[test]
fn solar_round_trips_through_lam_image() {
    let dir = tempfile::tempdir().expect("could not create temp dir");
    let source = dir.path().join("solar.pln");
    std::fs::write(&source, SOLAR).expect("could not write source");

    lamc()
        .arg(&source)
        .assert()
        .success()
        .stdout(predicate::str::contains("Compiled code written"));

    lamc()
        .arg(dir.path().join("solar.lam"))
        .assert()
        .success()
        .stdout(predicate::str::contains(SOLAR_ANSWERS));
}

#[test]
fn check_accepts_well_typed_source() {
    let file = pln_file(SOLAR);
    lamc()
        .arg(file.path())
        .arg("--check")
        .assert()
        .success()
        .stdout("");
}

#[test]
fn type_errors_are_rejected_with_the_offending_line() {
    let file = pln_file(
        "A body is a kind of thing.
An idea is a kind of thing.
A body can orbit a body.
The Earth is a body.
Truth is an idea.
The Earth orbits Truth.
",
    );
    lamc()
        .arg(file.path())
        .arg("--check")
        .assert()
        .failure()
        .stderr(predicate::str::contains("type error").and(predicate::str::contains("line 6")));
}

#[test]
fn reserved_word_names_are_rejected() {
    let file = pln_file(
        "A body is a kind of thing.
The If is a body.
",
    );
    lamc()
        .arg(file.path())
        .arg("--check")
        .assert()
        .failure()
        .stderr(predicate::str::contains("reserved word").and(predicate::str::contains("line 2")));
}

#[test]
fn reserved_word_kinds_are_rejected() {
    let file = pln_file("A does is a kind of thing.\n");
    lamc()
        .arg(file.path())
        .arg("--check")
        .assert()
        .failure()
        .stderr(predicate::str::contains("reserved word").and(predicate::str::contains("line 1")));
}

#[test]
fn name_colliding_with_a_kind_is_rejected() {
    let file = pln_file(
        "A body is a kind of thing.
A planet is a kind of body.
The Planet is a body.
",
    );
    lamc()
        .arg(file.path())
        .arg("--check")
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("already defined as a kind")
                .and(predicate::str::contains("line 3")),
        );
}

#[test]
fn refusal_when_knowledge_base_is_silent() {
    let file = pln_file(
        "A body is a kind of thing.
A body can orbit a body.
The Earth is a body.
The Sun is a body.
Does the Sun orbit the Earth?
",
    );
    lamc()
        .arg(file.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout("I do not have that information.\n");
}

#[test]
fn which_question_with_no_solutions_refuses() {
    let file = pln_file(
        "A body is a kind of thing.
A body can orbit a body.
The Earth is a body.
What orbits the Earth?
",
    );
    lamc()
        .arg(file.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout("I do not have that information.\n");
}

#[test]
fn which_question_enumerates_every_solution() {
    let file = pln_file(
        "A body is a kind of thing.
A body can orbit a body.
The Earth is a body.
The Moon is a body.
Phobos is a body.
The Moon orbits the Earth.
Phobos orbits the Earth.
What orbits the Earth?
",
    );
    lamc()
        .arg(file.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout("The Moon orbits the Earth.\nPhobos orbits the Earth.\n");
}

#[test]
fn joined_rules_and_enumerations_survive_serialization() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("mentors.pln");
    std::fs::write(
        &source,
        include_str!("../languages/prolang/examples/mentors.pln"),
    )
    .unwrap();
    let answers = "Ada recommends Jo.
Ada recommends the Intern.
Ada recommends Jo.
Ada is an advisor.
I do not have that information.
";
    lamc()
        .arg(&source)
        .arg("--execute")
        .assert()
        .success()
        .stdout(answers);
    lamc().arg(&source).assert().success();
    lamc()
        .arg(source.with_extension("lam"))
        .assert()
        .success()
        .stdout(predicate::str::contains(answers));
}

#[test]
fn later_conditions_guard_new_variables_and_preserve_duplicate_proofs() {
    let source = pln_file(
        "A person is a kind of thing.
A pilot is a kind of person.
A person can know a person.
A person can trust a person.
Amy is a person.
Ben is a person.
Cal is a pilot.
Amy knows Ben.
Ben knows Amy.
Ben knows Cal.
Ben knows Cal.
If Amy knows a person and the person knows a pilot, then Amy trusts the pilot.
What does Amy trust?
What does Cal trust?
What is a person?",
    );
    lamc()
        .arg(source.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout(
            "Amy trusts Cal.
Amy trusts Cal.
I do not have that information.
Amy is a person.
Ben is a person.
Cal is a person.
",
        );
}

#[test]
fn repeated_variable_requires_the_same_entity() {
    let source = pln_file(
        "A node is a kind of thing.
A loop is a kind of node.
A node can link a node.
Alpha is a node.
Beta is a node.
Alpha links Beta.
Beta links Beta.
If a node called X links X, then X is a loop.
What is a loop?",
    );
    lamc()
        .arg(source.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout("Beta is a loop.\n");
}

#[test]
fn recursive_rules_use_fresh_variables_on_each_call() {
    let source = pln_file(include_str!("../languages/prolang/examples/routes.pln"));
    lamc()
        .arg(source.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout(
            "North serves South.
North serves East.
North serves West.
East serves West.
North serves West.
South serves West.
",
        );
}

#[test]
fn booking_reviewers_must_oversee_the_applicant_and_control_the_resource() {
    let team = include_str!("../languages/prolang/examples/team.pln");
    let answers = "Lin manages Kai.
Lin oversees Kai.
Maya oversees Kai.
Maya controls the Lab.
Sam controls the Lab.
Maya reviews the Booking.
";
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("team.pln");
    std::fs::write(&source, team).unwrap();
    lamc()
        .arg(&source)
        .arg("--execute")
        .assert()
        .success()
        .stdout(answers);
    lamc().arg(&source).assert().success();
    lamc()
        .arg(source.with_extension("lam"))
        .assert()
        .success()
        .stdout(predicate::str::contains(answers));

    let changed = pln_file(&team.replace("Sam controls the Lab.", "Lin controls the Lab."));
    lamc()
        .arg(changed.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout(predicate::str::ends_with(
            "Lin reviews the Booking.\nMaya reviews the Booking.\n",
        ));
}

#[test]
fn who_questions_preserve_the_name_who_in_statements() {
    let source = pln_file(
        "A person is a kind of thing.
A person can manage a person.
Who is a person.
Lin is a person.
Who manages Lin.
Who does Who manage?
Who is a person?",
    );
    lamc()
        .arg(source.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout("Who manages Lin.\nWho is a person.\nLin is a person.\n");
}

#[test]
fn every_example_runs_directly_and_from_its_image() {
    let examples =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("languages/prolang/examples");
    let dir = tempfile::tempdir().unwrap();
    let mut count = 0;
    for entry in std::fs::read_dir(examples).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_none_or(|ext| ext != "pln") {
            continue;
        }
        count += 1;
        let source = dir.path().join(entry.file_name());
        std::fs::copy(entry.path(), &source).unwrap();
        let run = lamc().arg(&source).arg("--execute").assert().success();
        let output = std::str::from_utf8(&run.get_output().stdout).unwrap();
        assert!(!output.is_empty(), "{source:?}");
        if entry.file_name() == "payroll.pln" {
            assert_eq!(
                output,
                "Maya\n1000.0\nManager = Maya, Worker = Kai, Pay = 1425.0.\n"
            );
        }
        if entry.file_name() == "budget.pln" {
            assert_eq!(output, "500.0\n100.0\nYes.\nNo.\n6\n");
        }
        lamc().arg(&source).assert().success();
        let image = lamc().arg(source.with_extension("lam")).assert().success();
        let saved = std::str::from_utf8(&image.get_output().stdout).unwrap();
        assert_eq!(saved.split_once('\n').unwrap().1, output, "{source:?}");
    }
    assert!(count > 0);
}

#[test]
fn formulas_and_knowledge_questions_share_source_order() {
    let file = pln_file(
        "A person is a kind of thing.
Lin is a person.
Let a = 5.
Let square(x) = x ^ 2.
Let distance(a, b) = sqrt(square(a) + square(b)).
What is distance(3, 4)?
Is Lin a person?
Is distance(3,4) = a?
What is a person?
What is a?
What is -2^2 + 2^3^2?
What is (10 - 2) * 3 // 5?
What is -10 % 3?
What is sin(pi/2) + log(e)?
What is 2.5e-2 * 1e2?
What is 2 ** -2?
Is 9007199254740993 != 9007199254740992.0?
Is 2 < 1?
Is 1 >= 1?
Is 1 > 2?
What is -1152921504606846976?",
    );
    lamc().arg(file.path()).arg("--execute").assert().success().stdout(
        "5.0\nYes. Lin is a person.\nYes.\nLin is a person.\n5\n508\n4\n2\n2.0\n2.5\n0.25\nYes.\nNo.\nYes.\nNo.\n-1152921504606846976\n"
    );
}

#[test]
fn invalid_formulas_fail_check_with_a_line_number() {
    for (sentence, expected) in [
        ("Let f(x,x) = x.", "duplicate parameter"),
        ("Let f(x) = f(x).", "unknown formula"),
        ("Let rate = 2.", "already defined"),
        ("Let f(x) = y.", "unknown formula"),
        ("What is rate(1)?", "expects 0"),
        ("What is min(1)?", "expects 2"),
        ("What is 1152921504606846976?", "out of range"),
        ("What is 1e+?", "exponent"),
        ("What is (2 + 3?", "expected ')'"),
        ("Is 1 + 2?", "comparison operator"),
    ] {
        let file = pln_file(&format!("Let rate = 1.\n{sentence}"));
        lamc()
            .arg(file.path())
            .arg("--check")
            .assert()
            .failure()
            .stderr(predicate::str::contains("line 2").and(predicate::str::contains(expected)));
    }
}

#[test]
fn numeric_exceptions_abort_instead_of_answering_no() {
    for (expr, error) in [
        ("1 / 0", "zero_divisor"),
        ("sqrt(-1)", "undefined"),
        ("1152921504606846975 + 1", "int_overflow"),
    ] {
        let file = pln_file(&format!("Is {expr} = 0?"));
        lamc()
            .arg(file.path())
            .arg("--execute")
            .assert()
            .failure()
            .stdout("")
            .stderr(predicate::str::contains(error));
    }
}

#[test]
fn domain_words_do_not_call_prolog_builtins() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("vocabulary.pln");
    std::fs::write(
        &source,
        "An atom is a kind of thing.
A write is a kind of thing.
A planet is a kind of thing.
Earth is a planet.
Hydrogen is an atom.
Is Earth an atom?
Is Earth a write?
What is an atom?
Is Hydrogen a thing?",
    )
    .unwrap();
    let answers = "I do not have that information.\nI do not have that information.\nHydrogen is an atom.\nYes. Hydrogen is a thing.\n";
    lamc()
        .arg(&source)
        .arg("--execute")
        .assert()
        .success()
        .stdout(answers);
    lamc().arg(&source).assert().success();
    lamc()
        .arg(source.with_extension("lam"))
        .assert()
        .success()
        .stdout(predicate::str::ends_with(answers));
}

fn check_both_paths(program: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("query.pln");
    std::fs::write(&path, program).unwrap();
    lamc()
        .arg(&path)
        .arg("--execute")
        .assert()
        .success()
        .stdout(expected.to_string());
    lamc().arg(&path).assert().success();
    let image = lamc().arg(path.with_extension("lam")).assert().success();
    let text = std::str::from_utf8(&image.get_output().stdout).unwrap();
    assert_eq!(text.split_once('\n').unwrap().1, expected);
}

#[test]
fn project_costs_join_properties_formulas_and_reporting_lines() {
    check_both_paths(include_str!("../languages/prolang/examples/projects.pln"),
        "\"Team Lead\"\n10000\nEmployee = Lin, Cost = 5000.\nEmployee = Kai, Cost = 3000.\nManager = Maya, Employee = Lin, Project = Apollo, Cost = 5000.\n");
}

#[test]
fn nested_data_preserves_sharing_and_distinguishes_symbols_text_and_entities() {
    check_both_paths(
        r#"
A person is a kind of thing.
Lin is a person.
Define sample(Owner as person, Title as text, Status as symbol, Position as compound, Reading as number).
sample(Lin, "Lin #3, \"hi\".", lin, point(-2, 4.5), -4).
Find X, T, S, P and Q where sample(X,T,S,P,Q)?
Find Y where sample(Lin, T, lin, point(-2,Y), Q)?
Define pair(Left, Right).
pair(lin, Lin).
pair("Lin", Lin).
pair(Lin, Lin).
pair(mark(1), mark(1)).
Find Same where pair(Same, Same)?
"#,
        r#"X = Lin, T = "Lin #3, \"hi\".", S = lin, P = point(-2, 4.5), Q = -4.
Y = 4.5.
Same = Lin.
Same = mark(1).
"#,
    );
}

#[test]
fn ordered_goals_allow_refinement_and_derived_properties() {
    check_both_paths(
        "A person is a kind of thing.
A manager is a kind of person.
A person can manage a person.
A manager has a salary of type number.
A person has a supervisor of type person.
A person has a monthly salary of type number.
Lin is a manager.
Jo is a person.
Lin manages Jo.
Lin has a salary of 120000.
If a person called Lead manages a person called Staff
and Lead is a manager and Lead has a salary of Salary
and Monthly is computed as Salary / 12,
then Lead has a monthly salary of Monthly.
If a person called Lead manages a person called Staff,
then Staff has a supervisor of Lead.
What is the monthly salary of Lin?
Who is the supervisor of Jo?
Find Employee and Salary where Employee has a monthly salary of Salary and Salary >= 10000?
Find Employee where Employee has a monthly salary of Salary and Salary > 10000?",
        "10000.0\nLin\nEmployee = Lin, Salary = 10000.0.\nI do not have that information.\n",
    );
}

#[test]
fn nullary_and_untyped_calls_preserve_order_and_proof_count() {
    check_both_paths("Define confirmed().
Define pending().
confirmed().
Does confirmed()?
Does pending()?
Define entry(Key, Value).
entry(one, 7).
entry(two, 2).
entry(three, sqrt(100)).
entry(four, pending).
entry(one, 7).
Does entry(two, 2)?
Find Double and K where entry(K,V) and V > 3 and compute Double as V * 2?",
        "Yes.\nI do not have that information.\nYes.\nDouble = 14, K = one.\nDouble = 14, K = one.\n");
}

#[test]
fn semantic_errors_in_relations_and_projections_are_reported_before_execution() {
    for (sentence, reason) in [
        ("Lin has a salary of \"large\".", "type error"),
        ("Lin has a title of 123.", "type error"),
        ("Lin has an age of 27.", "unknown relation or property"),
        ("payment(Lin).", "expects 2 arguments"),
        ("payment(Unknown, 20).", "unknown name"),
        ("payment(Lin, pending).", "type error"),
        ("Define payment(X).", "already defined"),
        ("Define invoice(X, X).", "duplicate field"),
        ("Define invoice(X as missing).", "unknown kind"),
        ("Find X where payment(Lin, Y)?", "unbound projection"),
        (
            "Find X and X where payment(Lin, X)?",
            "duplicate projection",
        ),
        (
            "Find X where Y > 0 and payment(Y, X)?",
            "unbound numeric variable",
        ),
        (
            "Find T where Lin has a title of T and T > 0?",
            "must be numeric",
        ),
        (
            "Find X where payment(Lin, X) and compute X as 5?",
            "already bound",
        ),
        ("If payment(X, Y), then payment(X, Z).", "unknown name"),
        ("If payment(X, Y), then payment(Y, X).", "type error"),
    ] {
        let program = format!(
            "A person is a kind of thing.
Lin is a person.
A person has a salary of type number.
A person has a title of type text.
Define payment(Employee as person, Amount as number).
{sentence}"
        );
        let file = pln_file(&program);
        lamc()
            .arg(file.path())
            .arg("--check")
            .assert()
            .failure()
            .stderr(predicate::str::contains("line 6").and(predicate::str::contains(reason)));
    }
}

#[test]
fn projected_costs_match_the_equivalent_prolog_query() {
    let source = "An employee is a kind of thing.
A project is a kind of thing.
An employee has a rate of type number.
Define allocation(Worker as employee, Project as project, Hours as number).
Define estimate(Worker as employee, Project as project, Cost as number).
Lin is an employee.
Kai is an employee.
Apollo is a project.
allocation(Lin, Apollo, 40).
allocation(Kai, Apollo, 30).
allocation(Kai, Apollo, 10).
allocation(Lin, Apollo, 40).
Lin has a rate of 125.
Kai has a rate of 100.
If allocation(E,P,H) and E has a rate of R and compute C as H * R, then estimate(E,P,C).
Find Employee and Cost where estimate(Employee, Apollo, Cost) and Cost > 2500?";
    let dir = tempfile::tempdir().unwrap();
    let reference = dir.path().join("costs.pl");
    std::fs::write(
        &reference,
        "allocation('Lin','Apollo',40).
allocation('Kai','Apollo',30).
allocation('Kai','Apollo',10).
allocation('Lin','Apollo',40).
rate('Lin',125).
rate('Kai',100).
estimate(E,P,C) :- allocation(E,P,H), rate(E,R), C is H * R.
main :- estimate(E,'Apollo',C), C > 2500, write('Employee = '), write(E),
        write(', Cost = '), write(C), write('.'), nl, fail.
main.",
    )
    .unwrap();
    let run = lamc().arg(reference).arg("--execute").assert().success();
    let expected = std::str::from_utf8(&run.get_output().stdout).unwrap();
    assert_eq!(expected, "Employee = Lin, Cost = 5000.\nEmployee = Kai, Cost = 3000.\nEmployee = Lin, Cost = 5000.\n");
    check_both_paths(source, expected);
}
