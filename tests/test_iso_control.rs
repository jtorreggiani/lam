//! Control scope regressions for the next ISO-core milestone.
use lam::machine::{
    core::Machine, error_handling::MachineError, heap::HeapMachine, instruction::Instruction,
    instruction_parser::parse_instructions,
};
use lam::prolog::compiler::compile_prolog;
use std::process::Command;

fn check(source: &str, expected: &str, success: bool) {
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
#[test]
fn disjunction_enumerates_in_order_and_restores_bindings() {
    check(
        "main :- (X=1; X=2; X=3), write(X), nl, fail.",
        "1\n2\n3\nfalse.\n",
        false,
    );
    check("main :- (X=1, fail; X=2), write(X), nl.", "2\n", true);
}
#[test]
fn conjunction_binds_more_tightly_than_disjunction() {
    check(
        "main :- (X=1, Y=2; X=3, Y=4), write(X), write(Y), nl, fail.",
        "12\n34\nfalse.\n",
        false,
    );
}
#[test]
fn if_then_else_commits_only_the_condition() {
    check(
        "p(1). p(2). main :- (p(X) -> write(X); write(no)), nl, fail.",
        "1\nfalse.\n",
        false,
    );
    check(
        "main :- (X=1, fail -> write(bad); X=2, write(X)), nl.",
        "2\n",
        true,
    );
    check("main :- (true -> fail; write(bad)).", "false.\n", false);
    check("main :- (fail -> write(bad)).", "false.\n", false);
}
#[test]
fn if_then_preserves_enclosing_clause_alternatives() {
    check(
        "p :- (true -> fail). p :- write(ok). main :- p, nl.",
        "ok\n",
        true,
    );
}
#[test]
fn then_branch_remains_nondeterministic() {
    check(
        "main :- (true -> (X=1; X=2); X=3), write(X), nl, fail.",
        "1\n2\nfalse.\n",
        false,
    );
}
#[test]
fn nested_conditions_associate_to_the_right() {
    check(
        "main :- (fail -> write(a); true -> write(b); write(c)), nl.",
        "b\n",
        true,
    );
}
#[test]
fn negation_restores_bindings_and_does_not_bind_its_variables() {
    check(
        "main :- \\+ (X=1, fail), var(X), X=2, write(X), nl.",
        "2\n",
        true,
    );
    check("main :- \\+ (X=1).", "false.\n", false);
    check("main :- \\+ \\+ true, write(ok), nl.", "ok\n", true);
}
#[test]
fn cut_is_transparent_in_disjunction_and_then_branch() {
    check(
        "p :- (true, !, fail; write(bad)). p :- write(also_bad). main :- p.",
        "false.\n",
        false,
    );
    check(
        "p :- (true -> !, fail; write(bad)). p :- write(also_bad). main :- p.",
        "false.\n",
        false,
    );
}
#[test]
fn cut_is_opaque_in_condition_and_negation() {
    check(
        "p :- (true, !, fail -> write(bad); fail). p :- write(ok). main :- p, nl.",
        "ok\n",
        true,
    );
    check(
        "p :- \\+ (!, fail), fail. p :- write(ok). main :- p, nl.",
        "ok\n",
        true,
    );
    check(
        "main :- (true, !, fail -> write(bad); write(ok)), nl.",
        "ok\n",
        true,
    );
}
#[test]
fn cut_does_not_prune_earlier_calls_at_the_same_depth() {
    let source = "a(1). a(2). p :- !. main :- a(X), p, write(X), nl, fail.";
    let (code, _) = compile_prolog(source).unwrap();
    assert!(
        HeapMachine::try_new(&code).is_some(),
        "exercise heap as well as reference"
    );
    check(source, "1\n2\nfalse.\n", false);
    check(
        "a(1). a(2). p :- (true -> !; fail). main :- a(X), p, write(X), nl, fail.",
        "1\n2\nfalse.\n",
        false,
    );
}
#[test]
fn nested_cut_targets_cannot_be_unsafely_tail_called() {
    check(
        "q :- (true, !, fail; true). p :- q. p :- write(ok). main :- p, nl.",
        "ok\n",
        true,
    );
}
#[test]
fn repeat_can_be_committed_and_retries_with_bounded_choice_stack() {
    check("main :- repeat, !, write(ok), nl.", "ok\n", true);
    let mut machine = Machine::new(
        1,
        vec![
            Instruction::ChoiceRelative { offset: -1 },
            Instruction::Fail,
        ],
    );
    for _ in 0..1000 {
        machine.step().unwrap();
        assert_eq!(machine.choice_stack.len(), 1);
        machine.step().unwrap();
        assert_eq!(machine.choice_stack.len(), 0);
        assert_eq!(machine.pc, 0);
    }
}
#[test]
fn hard_errors_are_not_converted_to_negation_success_or_else() {
    for goal in ["\\+ (X is 1 // 0)", "(X is 1 // 0 -> true; true)"] {
        let (code, _) = compile_prolog(&format!("main :- {goal}.")).unwrap();
        assert!(matches!(
            Machine::new(3, code).run(),
            Err(MachineError::ArithmeticError(_))
        ));
    }
}
#[test]
fn relative_control_instructions_roundtrip_and_reject_invalid_state() {
    let code = vec![
        Instruction::JumpRelative { offset: -2 },
        Instruction::ChoiceRelative { offset: 12 },
        Instruction::SaveChoice { var_id: 9 },
        Instruction::CutTo { var_id: 9 },
    ];
    let text = code.iter().map(|i| format!("{i}\n")).collect::<String>();
    assert_eq!(parse_instructions(&text).unwrap(), code);
    for bad in [
        Instruction::JumpRelative { offset: isize::MIN },
        Instruction::ChoiceRelative { offset: 100 },
        Instruction::CutTo { var_id: 0 },
    ] {
        assert!(matches!(
            Machine::new(1, vec![bad]).run(),
            Err(MachineError::InvalidControlState(_))
        ));
    }
    for bad in ["JUMP_REL", "CHOICE_REL x", "SAVE_CHOICE -1", "CUT_TO 1, 2"] {
        assert!(parse_instructions(bad).is_err());
    }
}

#[derive(Clone, Debug)]
enum Goal {
    True,
    Fail,
    Bind(i64),
    And(Box<Goal>, Box<Goal>),
    Or(Box<Goal>, Box<Goal>),
    If(Box<Goal>, Box<Goal>, Box<Goal>),
    Not(Box<Goal>),
}
impl Goal {
    // Small independent relational model: successful states, in search order.
    // Negation and failed conditions restore their input binding.
    fn answers(&self, state: Option<i64>) -> Vec<Option<i64>> {
        match self {
            Self::True => vec![state],
            Self::Fail => vec![],
            Self::Bind(n) => {
                if state.is_none() || state == Some(*n) {
                    vec![Some(*n)]
                } else {
                    vec![]
                }
            }
            Self::And(a, b) => a
                .answers(state)
                .into_iter()
                .flat_map(|s| b.answers(s))
                .collect(),
            Self::Or(a, b) => {
                let mut out = a.answers(state);
                out.extend(b.answers(state));
                out
            }
            Self::If(c, a, b) => match c.answers(state).first() {
                Some(s) => a.answers(*s),
                None => b.answers(state),
            },
            Self::Not(g) => {
                if g.answers(state).is_empty() {
                    vec![state]
                } else {
                    vec![]
                }
            }
        }
    }
    fn source(&self) -> String {
        match self {
            Self::True => "true".into(),
            Self::Fail => "fail".into(),
            Self::Bind(n) => format!("X={n}"),
            Self::And(a, b) => format!("({}, {})", a.source(), b.source()),
            Self::Or(a, b) => format!("({}; {})", a.source(), b.source()),
            Self::If(c, a, b) => format!("({} -> {}; {})", c.source(), a.source(), b.source()),
            Self::Not(g) => format!("\\+ ({})", g.source()),
        }
    }
}
struct Generator(u64);
impl Generator {
    fn choose(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) % n
    }
    fn goal(&mut self, depth: usize) -> Goal {
        let choice = self.choose(if depth == 0 { 4 } else { 8 });
        match choice {
            0 => Goal::True,
            1 => Goal::Fail,
            2 => Goal::Bind(0),
            3 => Goal::Bind(1),
            4 => Goal::And(
                Box::new(self.goal(depth - 1)),
                Box::new(self.goal(depth - 1)),
            ),
            5 => Goal::Or(
                Box::new(self.goal(depth - 1)),
                Box::new(self.goal(depth - 1)),
            ),
            6 => Goal::If(
                Box::new(self.goal(depth - 1)),
                Box::new(self.goal(depth - 1)),
                Box::new(self.goal(depth - 1)),
            ),
            _ => Goal::Not(Box::new(self.goal(depth - 1))),
        }
    }
}
#[test]
fn generated_control_trees_match_relational_model() {
    use lam::machine::term::Term;
    let seed = std::env::var("LAM_FUZZ_SEED")
        .map(|v| v.parse().unwrap())
        .unwrap_or(20261201);
    let cases = std::env::var("LAM_FUZZ_CASES")
        .map(|v| v.parse().unwrap())
        .unwrap_or(2000);
    let mut generator = Generator(seed);
    for case in 0..cases {
        let goal = generator.goal(3);
        let expected = goal.answers(None);
        let source = format!("p(X) :- {}. main :- p(X), echo(X). echo(_).", goal.source());
        let (code, _) = compile_prolog(&source).unwrap();
        let text = code.iter().map(|i| format!("{i}\n")).collect::<String>();
        let mut machine = Machine::new(3, parse_instructions(&text).unwrap());
        let mut answers = Vec::new();
        loop {
            match machine.run() {
                Ok(()) => {
                    let result = machine.uf.resolve(machine.registers[0].as_ref().unwrap());
                    answers.push(match result {
                        Term::Const(n) => Some(n),
                        Term::Var(_) => None,
                        other => panic!("Unexpected answer {other:?}"),
                    });
                    assert!(
                        answers.len() <= expected.len(),
                        "extra answer seed={seed} case={case}: {source}"
                    );
                }
                Err(e) if e.is_failure() || matches!(e, MachineError::NoChoicePoint) => break,
                Err(e) => panic!("seed={seed} case={case}: {source}: {e}"),
            }
            match machine.execute_fail() {
                Ok(()) => {}
                Err(MachineError::NoChoicePoint) => break,
                Err(e) => panic!("unexpected retry error: {e}"),
            }
        }
        assert_eq!(answers, expected, "seed={seed} case={case}: {source}");
    }
}
