//! End-to-end tests for the prolang frontend: controlled-English source
//! in, English answers out, through the lamc binary.

#![cfg(feature = "prolang")]
use assert_cmd::Command;
use predicates::prelude::*;
use std::io::Write;
use tempfile::Builder;

const SOLAR: &str = "\
Define body as a kind of thing.
Define planet as a kind of body.
Define star as a kind of body.
Define satellite as a kind of body.
Define orbits as a relation from body to body.

Define the Earth as a name of planet.
Define the Moon as a name of body.
Define the Sun as a name of star.

Fact: the Earth orbits the Sun.
Fact: the Moon orbits the Earth.
Rule: if a body orbits a planet, then the body is a satellite.

Question: does the Earth orbit the Sun?
Question: what orbits the Earth?
Question: is the Moon a satellite?
Question: is the Sun a satellite?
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
    file.write_all(source.as_bytes()).expect("could not write temp file");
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
        "Define body as a kind of thing.
Define idea as a kind of thing.
Define orbits as a relation from body to body.
Define the Earth as a name of body.
Define Truth as a name of idea.
Fact: the Earth orbits Truth.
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
        "Define body as a kind of thing.
Define the If as a name of body.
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
    let file = pln_file("Define does as a kind of thing.\n");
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
        "Define body as a kind of thing.
Define planet as a kind of body.
Define the Planet as a name of body.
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
        "Define body as a kind of thing.
Define orbits as a relation from body to body.
Define the Earth as a name of body.
Define the Sun as a name of body.
Question: does the Sun orbit the Earth?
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
        "Define body as a kind of thing.
Define orbits as a relation from body to body.
Define the Earth as a name of body.
Question: what orbits the Earth?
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
        "Define body as a kind of thing.
Define orbits as a relation from body to body.
Define the Earth as a name of body.
Define the Moon as a name of body.
Define Phobos as a name of body.
Fact: the Moon orbits the Earth.
Fact: Phobos orbits the Earth.
Question: what orbits the Earth?
",
    );
    lamc()
        .arg(file.path())
        .arg("--execute")
        .assert()
        .success()
        .stdout("The Moon orbits the Earth.\nPhobos orbits the Earth.\n");
}
