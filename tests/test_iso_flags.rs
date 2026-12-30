#![cfg(feature = "prolog")]
mod support;
use std::process::Command;
use support::check;
#[test]
fn debug_flag_controls_diagnostic_trace_and_survives_collection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("debug.pl");
    let source="main :- current_prolog_flag(debug,off),findall(X,(set_prolog_flag(debug,on),X=ok),[ok]),current_prolog_flag(debug,on),set_prolog_flag(debug,off),write(ok),nl.";
    std::fs::write(&path, source).unwrap();
    let binary = env!("CARGO_BIN_EXE_lamc");
    for compiled in [false, true] {
        let out = if compiled {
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
        assert!(out.status.success(), "{out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            if compiled {
                stdout.split_once('\n').unwrap().1
            } else {
                &stdout
            },
            "ok\n"
        );
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.lines().all(|l| l.starts_with("[lam debug pc=")),
            "{stderr}"
        );
        assert!(stderr.contains("set_prolog_flag"), "{stderr}");
        assert!(
            !stderr.contains("CALL_ARGS \"write\""),
            "trace must stop when disabled: {stderr}"
        );
    }
}
#[test]
fn invalid_flag_values_leave_state_unchanged() {
    check("main :- catch(set_prolog_flag(debug,maybe),error(domain_error(flag_value,_),_),true),current_prolog_flag(debug,off),catch(set_prolog_flag(unknown,maybe),error(domain_error(flag_value,_),_),true),current_prolog_flag(unknown,error),write(ok),nl.","ok\n",true);
}
#[test]
fn operator_list_validation_is_atomic() {
    check("main :- catch(op(500,xfx,[newop,42]),error(type_error(atom,42),_),true),\\+current_op(_,_,newop),catch(op(500,xfx,','),error(permission_error(modify,operator,','),_),true),op(500,xfx,custom),current_op(500,xfx,custom),op(0,xfx,custom),\\+current_op(_,_,custom),write(ok),nl.","ok\n",true);
}
