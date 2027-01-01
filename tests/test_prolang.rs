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
