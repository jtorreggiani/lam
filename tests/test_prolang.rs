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
