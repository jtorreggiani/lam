//! This target also runs with --no-default-features.
use lam::machine::{
    core::Vm, error_handling::MachineError, host::Host, instruction::Instruction as I, term::Term,
    Program,
};

#[test]
fn bare_lam_restores_registers_on_retry() {
    let mut machine = Vm::<()>::new(
        1,
        vec![
            I::PutConst {
                register: 0,
                value: 7,
            },
            I::Choice { alternative: 4 },
            I::PutConst {
                register: 0,
                value: 10,
            },
            I::GetConst {
                register: 0,
                value: 2,
            },
            I::GetConst {
                register: 0,
                value: 7,
            },
            I::Halt,
        ],
    );
    machine.run().unwrap();
    assert_eq!(machine.registers[0], Some(Term::Const(7)));
    assert!(machine.choice_stack.is_empty());
}

#[test]
fn bare_lam_does_not_assume_a_meta_call_language() {
    let mut machine = Vm::<()>::new(
        1,
        vec![I::MetaCall {
            args: vec![Term::str("true")].into(),
        }],
    );
    assert!(matches!(
        machine.run(),
        Err(MachineError::InvalidControlState(_))
    ));
}

#[derive(Default)]
struct Count(usize);
impl Host for Count {
    type Retry = ();
    fn meta_call(vm: &mut Vm<Self>, args: &[Term]) -> Result<(), MachineError> {
        vm.host.0 += args.len();
        Ok(())
    }
}

#[test]
fn user_services_belong_to_the_embedding() {
    let code = vec![I::MetaCall {
        args: vec![Term::str("x"), Term::Const(1)].into(),
    }];
    let mut first = Vm::<Count>::new(1, code.clone());
    let second = Vm::<Count>::new(1, code);
    first.run().unwrap();
    assert_eq!(first.host.0, 2);
    assert_eq!(second.host.0, 0);
}

#[test]
fn loaded_instructions_share_logical_failure_behavior() {
    for code in [
        vec![I::Fail],
        vec![
            I::PutConst {
                register: 0,
                value: 0,
            },
            I::Fail,
        ],
    ] {
        let err = Program::load(code).run().unwrap_err();
        assert!(err.is_failure() || matches!(err, MachineError::NoChoicePoint));
    }
}

#[test]
fn pending_unification_pairs_do_not_escape_a_failed_goal() {
    let mut vm = Vm::<()>::new(0, vec![]);
    let left = Term::compound("triple", vec![Term::Var(0), Term::Const(1), Term::Var(1)]);
    let right = Term::compound(
        "triple",
        vec![Term::Const(7), Term::Const(2), Term::Const(9)],
    );
    assert!(vm.unify(&left, &right).unwrap_err().is_failure());
    assert_eq!(vm.uf.resolve(&Term::Var(0)), Term::Const(7));
    vm.uf.undo_trail(0);
    vm.unify(&Term::Var(0), &Term::Const(3)).unwrap();
    assert_eq!(vm.uf.resolve(&Term::Var(1)), Term::Var(1));
}

#[test]
fn common_worklist_unifies_deep_terms_without_host_recursion() {
    let mut vm = Vm::<()>::new(0, vec![]);
    let mut left = vec![Term::Var(0)];
    let mut right = vec![Term::Const(7)];
    for i in 0..10000 {
        left.push(Term::compound("wrap", vec![left[i].clone()]));
        right.push(Term::compound("wrap", vec![right[i].clone()]));
    }
    vm.unify(left.last().unwrap(), right.last().unwrap())
        .unwrap();
    assert_eq!(vm.uf.resolve(&Term::Var(0)), Term::Const(7));
    // Drop roots from the outside in, so destruction is also iterative.
    while left.pop().is_some() {
        right.pop();
    }
}

#[test]
fn register_introspection_keeps_observable_slots() {
    for name in ["print", "print_subst"] {
        let program = Program::load(vec![
            I::PutStr {
                register: 2,
                value: "seen".into(),
            },
            I::Call {
                predicate: name.into(),
            },
            I::Halt,
        ]);
        assert!(!program.is_lowered());
    }
}

#[test]
fn cli_executes_serialized_register_inspection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inspect.lam");
    let code = [
        I::PutStr {
            register: 2,
            value: "visible".into(),
        },
        I::Call {
            predicate: "print".into(),
        },
        I::Halt,
    ];
    std::fs::write(
        &path,
        code.iter().map(|op| format!("{op}\n")).collect::<String>(),
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lamc"))
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout).unwrap().contains("visible"));
}
