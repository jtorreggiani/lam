#![cfg(feature = "prolog")]
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(source: &str, options: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("case.pl"), source).unwrap();
    fs::write(dir.path().join("input.txt"), "aλé\n".repeat(1024)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_lamc"))
        .current_dir(dir.path())
        .arg("case.pl")
        .args(options)
        .output()
        .unwrap();
    assert!(!dir.path().join("case.lam").exists());
    output
}

fn checked(source: &str) {
    let out = run(source, &["-x"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"ok\n");
}

fn include(name: &str, goal: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    format!(
        ":- include('{}').\nmain :- {goal},write(ok),nl.",
        file.display().to_string().replace('\'', "''")
    )
}

#[test]
fn reference_workloads() {
    for case in ["closure", "domains", "meta", "database", "text", "pressure"] {
        let source = include(&format!("benches/reference/{case}.pl"), "bench_check");
        checked(&source);
    }
}

#[test]
fn single_entry_point_and_compile_only() {
    let source = "main :- findall(X,(X=a;X=b),[a,b]),write(ok),nl.";
    checked(source);
    checked("main :- write(ok),nl.");
    for opts in [
        vec!["--engine", "reference"],
        vec!["--check", "-x"],
        vec!["-x", "--engine", "bad"],
        vec!["-x", "--engine"],
    ] {
        assert!(!run(source, &opts).status.success());
    }
    let out = run("main :- fail.", &["--check"]);
    assert!(out.status.success() && out.stdout.is_empty());
    assert!(!run("main :- (.", &["--check"]).status.success());
}

#[test]
fn domains_prune_in_both_directions_and_enumerate_without_duplicates() {
    let source = include(
        "lib/prolog/domains.pl",
        r"
        Ds=[dom(x,[1,2,3]),dom(y,[1,2,3]),dom(z,[3])],
        Cs=[arc(x,less,y),arc(y,less,z)],
        fd_reduce(Ds,Cs,[dom(x,[1]),dom(y,[2]),dom(z,[3])]),
        \+ fd_label(Ds,[arc(x,less,y),arc(y,less,x)],_),
        findall(A-B,fd_label([dom(a,[1,2]),dom(b,[1,2])],[arc(a,diff,b)],
                 [dom(a,[A]),dom(b,[B])]),[1-2,2-1])",
    );
    checked(&(source + "\nless(X,Y) :- X < Y.\ndiff(X,Y) :- X =\\= Y."));
}

#[test]
fn closure_handles_cycles_duplicates_and_independent_queries() {
    let source = include(
        "lib/prolog/closure.pl",
        r"
        closure(edge,[a,a],[a,b,c]),
        closure(edge,[c],[c]),
        closure(edge,[],[]),
        \+ closure(edge,[_],_),
        \+ closure(open_edge,[a],_)",
    );
    checked(&(source + "\nedge(a,b). edge(a,b). edge(b,a). edge(b,c). open_edge(a,_)."));
}

#[test]
fn knowledge_probes_require_matching_values_and_a_missing_key() {
    let mut program = include("benches/reference/knowledge.pl", "bench_check");
    program.push_str("\nsize(101).\n");
    for i in 0..101 {
        program.push_str(&format!("record({i},{}).\n", i * 37 % 997));
    }
    checked(&program);
    let invalid = format!("{program}record(101,0).");
    let out = run(&invalid, &["-x"]);
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"false.\n");
}

#[test]
fn labeling_skips_singletons_and_preserves_nested_choice_order() {
    checked(&include(
        "lib/prolog/domains.pl",
        r"
        Ds = [dom(a,[0]),dom(b,[3,1]),dom(c,[9]),dom(d,[4,2])],
        findall(B-D, fd_label(Ds,[],[dom(a,[0]),dom(b,[B]),dom(c,[9]),dom(d,[D])]),
                [3-4,3-2,1-4,1-2]),
        findall(B, fd_split(Ds,[dom(a,[0]),dom(b,[B])|_]), [3,1]),
        findall(S, fd_label([],[],S), [[]]),
        \+ fd_label([dom(a,[])],[],_)",
    ));
}
