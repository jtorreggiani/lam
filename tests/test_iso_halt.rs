#![cfg(feature = "prolog")]
mod support;
use std::process::Command;
use support::check;
fn exits(goal: &str, status: i32) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("halt.pl");
    let source = format!("main :- write(before),{goal},write(after).");
    std::fs::write(&path, &source).unwrap();
    let binary = env!("CARGO_BIN_EXE_lamc");
    for compiled in [false, true] {
        let output = if compiled {
            assert!(Command::new(binary)
                .arg(&path)
                .output()
                .unwrap()
                .status
                .success());
            Command::new(binary)
                .arg(path.with_extension("lam"))
                .output()
                .unwrap()
        } else {
            Command::new(binary)
                .arg(&path)
                .arg("--execute")
                .output()
                .unwrap()
        };
        assert_eq!(output.status.code(), Some(status), "{source}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            if compiled {
                text.split_once('\n').unwrap().1
            } else {
                &text
            },
            "before"
        );
    }
}
#[test]
fn halt_returns_status_without_running_later_goals() {
    exits("halt", 0);
    exits("halt(7)", 7);
    exits("halt(-1)", 255);
    exits("halt(258)", 2);
}
#[test]
fn halt_escapes_catch_and_all_solutions() {
    exits("catch(halt(9),_,write(caught))", 9);
    exits("findall(X,halt(11),_)", 11);
    exits("findall(X,halt,_)", 0);
    exits("call(halt,13)", 13);
}
#[test]
fn invalid_halt_arguments_raise_catchable_errors() {
    check("main :- catch(halt(_),error(instantiation_error,_),true),catch(halt(no),error(type_error(integer,no),_),true),catch(halt(1.0),error(type_error(integer,1.0),_),true),write(ok),nl.","ok\n",true);
}
#[test]
fn halt_flushes_open_output_streams() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("output.txt");
    exits(
        &format!("open('{}',write,S),write(S,saved),halt(0)", file.display()),
        0,
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "saved");
}
