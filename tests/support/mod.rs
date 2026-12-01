use lam::{machine::instruction_parser::parse_instructions, prolog::compiler::compile_prolog};
use std::process::Command;

pub fn check(source: &str, expected: &str, success: bool) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("control.pl");
    std::fs::write(&path, source).unwrap();
    let binary = env!("CARGO_BIN_EXE_lamc");
    let (instructions, _) = compile_prolog(source).unwrap();
    let text = instructions
        .iter()
        .map(|i| format!("{i}\n"))
        .collect::<String>();
    assert_eq!(parse_instructions(&text).unwrap(), instructions);
    for compiled in [false, true] {
        let output = if compiled {
            let build = Command::new(binary).arg(&path).output().unwrap();
            assert!(build.status.success(), "{:?}", build);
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
        assert_eq!(output.status.success(), success, "{source}\n{output:?}");
        let mut out = String::from_utf8(output.stdout.clone()).unwrap();
        if compiled {
            out = out.split_once('\n').unwrap().1.to_string();
            // Raw .lam files report logical failure to stderr, unlike the
            // Prolog CLI's `false.`. Normalize that existing host convention.
            if !success {
                let error = String::from_utf8_lossy(&output.stderr);
                assert!(
                    ["NoChoicePoint", "UnificationFailed", "ComparisonFailed"]
                        .iter()
                        .any(|kind| error.starts_with(&format!("Machine execution error: {kind}"))),
                    "expected logical failure: {output:?}"
                );
                if !out.ends_with("false.\n") {
                    out.push_str("false.\n");
                }
            } else {
                assert!(output.stderr.is_empty(), "{output:?}");
            }
        } else {
            assert!(output.stderr.is_empty(), "{output:?}");
        }
        assert_eq!(out, expected, "compiled={compiled}: {source}");
    }
}
