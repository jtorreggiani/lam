#![cfg(feature = "prolog")]
//! End-to-end tests for the Prolog compiler's logic-programming semantics:
//! head unification, backtracking across clauses in source order, rule
//! chaining, cut, fail/true, and arity-separated predicates.

use assert_cmd::Command;
use predicates::prelude::*;
use std::io::Write;
use tempfile::Builder;

/// Compiles and executes `program` with `lamc --execute`, returning the assert handle.
fn run_pl(program: &str) -> assert_cmd::assert::Assert {
    let mut file = Builder::new()
        .suffix(".pl")
        .tempfile()
        .expect("Could not create temp file");
    write!(file, "{}", program).expect("Could not write to temp file");
    let mut cmd = Command::cargo_bin("lamc").expect("Could not find lamc binary");
    cmd.arg(file.path()).arg("--execute").assert()
}

#[test]
fn test_head_unification_binds_caller_variable() {
    run_pl(
        "parent(john, mary).
main :-
  parent(john, X),
  write(X),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("mary"));
}

#[test]
fn test_clauses_tried_in_source_order() {
    run_pl(
        "color(red).
color(green).
color(blue).
main :-
  color(X),
  write(X),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("red"));
}

#[test]
fn test_backtracking_across_facts() {
    // num(1) and num(2) fail against two(X); num(3)'s binding survives.
    run_pl(
        "num(1).
num(2).
num(3).
two(3).
main :-
  num(X),
  two(X),
  write(X),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("3"));
}

#[test]
fn test_rule_chaining_grandparent() {
    run_pl(
        "parent(tom, bob).
parent(bob, ann).
grandparent(X, Z) :-
  parent(X, Y),
  parent(Y, Z).
main :-
  grandparent(tom, Who),
  write(Who),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("ann"));
}

#[test]
fn test_fail_forces_backtracking_and_cut_commits() {
    // pick(1) fails explicitly; pick(2) succeeds and cuts.
    run_pl(
        "pick(1) :- fail.
pick(2) :- !.
pick(3).
main :-
  pick(X),
  write(X),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("2"));
}

#[test]
fn test_same_name_different_arity() {
    run_pl(
        "p(ok).
p(a, b).
main :-
  p(X),
  write(X),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("ok"));
}

#[test]
fn test_variables_are_clause_scoped() {
    // The X in fact-like rule bodies must not collide across clauses.
    run_pl(
        "first(X) :- X = one.
second(X) :- X = two.
main :-
  first(A),
  second(B),
  write(A),
  write(B),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("onetwo"));
}

#[test]
fn test_true_is_noop_goal() {
    run_pl(
        "main :-
  true,
  write(done),
  nl,
  halt.",
    )
    .success()
    .stdout(predicate::str::contains("done"));
}

#[test]
fn test_failing_main_reports_failure() {
    run_pl(
        "wanted(a).
main :-
  wanted(b),
  write(never),
  halt.",
    )
    .failure()
    .stdout(predicate::str::contains("never").not());
}

#[test]
fn test_compiled_lam_file_is_self_contained() {
    // Compile to .lam, then execute the .lam file on a fresh machine.
    let dir = tempfile::tempdir().expect("Could not create temp dir");
    let pl_path = dir.path().join("prog.pl");
    std::fs::write(
        &pl_path,
        "parent(tom, bob).
parent(bob, ann).
grandparent(X, Z) :-
  parent(X, Y),
  parent(Y, Z).
main :-
  grandparent(tom, Who),
  write(Who),
  nl,
  halt.",
    )
    .expect("Could not write program");

    // Compile only.
    Command::cargo_bin("lamc")
        .expect("Could not find lamc binary")
        .arg(&pl_path)
        .assert()
        .success();

    // Run the emitted .lam file.
    let lam_path = dir.path().join("prog.lam");
    Command::cargo_bin("lamc")
        .expect("Could not find lamc binary")
        .arg(&lam_path)
        .assert()
        .success()
        .stdout(predicate::str::contains("ann"));
}

// ---------------------------------------------------------------------------
// Standard-Prolog basics: recursion, lists, arithmetic, queries
// ---------------------------------------------------------------------------

#[test]
fn test_recursive_predicate_renames_variables_per_activation() {
    // ancestor/2 re-enters its own clause; without per-activation renaming
    // the shared variable ids would collide and this would fail.
    run_pl(
        "parent(tom, bob).
parent(bob, ann).
parent(ann, joe).
ancestor(X, Y) :- parent(X, Y).
ancestor(X, Z) :- parent(X, Y), ancestor(Y, Z).
?- ancestor(tom, joe).",
    )
    .success()
    .stdout(predicate::str::contains("true"));
}

#[test]
fn test_member_succeeds_and_fails() {
    run_pl(
        "member(X, [X|_]).
member(X, [_|T]) :- member(X, T).
?- member(c, [a, b, c]).",
    )
    .success()
    .stdout(predicate::str::contains("true"));

    run_pl(
        "member(X, [X|_]).
member(X, [_|T]) :- member(X, T).
?- member(z, [a, b, c]).",
    )
    .failure()
    .stdout(predicate::str::contains("false."));
}

#[test]
fn test_append_builds_list_answer() {
    run_pl(
        "append([], L, L).
append([H|T], L, [H|R]) :- append(T, L, R).
?- append([1, 2], [3, 4], X).",
    )
    .success()
    .stdout(predicate::str::contains("X = [1, 2, 3, 4]"));
}

#[test]
fn test_factorial_arithmetic_and_comparison() {
    run_pl(
        "factorial(0, 1).
factorial(N, F) :-
  N > 0,
  N1 is N - 1,
  factorial(N1, F1),
  F is N * F1.
?- factorial(10, F).",
    )
    .success()
    .stdout(predicate::str::contains("F = 3628800"));
}

#[test]
fn test_nested_compound_destructuring() {
    run_pl(
        "location(point(3, 4), home).
?- location(point(X, Y), Where).",
    )
    .success()
    .stdout(
        predicate::str::contains("X = 3")
            .and(predicate::str::contains("Y = 4"))
            .and(predicate::str::contains("Where = home")),
    );
}

#[test]
fn test_backtracking_then_binding_in_query() {
    run_pl(
        "member(X, [X|_]).
member(X, [_|T]) :- member(X, T).
?- member(X, [a, b, c]), X = b.",
    )
    .success()
    .stdout(predicate::str::contains("X = b"));
}

#[test]
fn test_reverse_with_accumulator() {
    run_pl(
        "rev([], A, A).
rev([H|T], A, R) :- rev(T, [H|A], R).
reverse(L, R) :- rev(L, [], R).
?- reverse([1, 2, 3], R).",
    )
    .success()
    .stdout(predicate::str::contains("R = [3, 2, 1]"));
}

#[test]
fn test_comparisons_and_mod() {
    run_pl(
        "?- 7 mod 3 =:= 1, 4 =< 4, 5 >= 2, 3 =\\= 4, X is 2 + 3 * 4.",
    )
    .success()
    .stdout(predicate::str::contains("X = 14"));
}

#[test]
fn test_inline_comments_are_stripped() {
    run_pl(
        "% a full-line comment
main :- write(ok), nl, halt. % trailing comment",
    )
    .success()
    .stdout(predicate::str::contains("ok"));
}
