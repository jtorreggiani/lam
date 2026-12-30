use lam_core::machine::{instruction::Instruction::*, term::Term, Program};
fn atom(s: &str) -> lam_core::machine::instruction::Instruction {
    PutStr {
        register: 0,
        value: s.into(),
    }
}

#[test]
fn retry_restores_overwritten_register() {
    let p = Program::<()>::load(vec![
        atom("before"),
        ChoiceRelative { offset: 2 },
        atom("after"),
        Fail,
        Halt,
    ]);
    assert!(p.is_lowered());
    assert_eq!(
        p.answers(1).collect::<Result<Vec<_>, _>>().unwrap(),
        [vec![Term::str("before")]]
    );
}

#[test]
fn suspended_alternatives_keep_order_and_duplicates() {
    for general in [false, true] {
        let mut code = vec![
            ChoiceRelative { offset: 2 },
            atom("one"),
            Halt,
            ChoiceRelative { offset: 2 },
            atom("one"),
            Halt,
            atom("two"),
            Halt,
        ];
        if general {
            code.insert(
                0,
                PutConst {
                    register: 0,
                    value: 1,
                },
            );
        }
        let p = Program::<()>::load(code);
        assert_eq!(p.is_lowered(), !general);
        let mut cursor = p.answers(1);
        for value in ["one", "one", "two"] {
            assert_eq!(cursor.next().unwrap().unwrap(), [Term::str(value)]);
        }
        assert!(cursor.next().is_none());
        assert!(cursor.next().is_none());
    }
}

#[test]
fn errors_are_terminal_and_failure_is_empty() {
    let mut cursor = Program::<()>::load(vec![Halt]).answers(1);
    assert!(cursor.next().unwrap().is_err());
    assert!(cursor.next().is_none());
    assert_eq!(Program::<()>::load(vec![Fail]).answers(0).count(), 0);
}

#[test]
fn arithmetic_errors_are_host_neutral() {
    use lam_core::machine::error_handling::MachineError;
    let mut program = Program::<()>::load(vec![
        IsTerm {
            target: Term::Var(0),
            expr: Term::Var(1),
        },
        Halt,
    ]);
    assert!(matches!(program.run(), Err(MachineError::UnboundOperand)));
}

#[test]
fn cursor_continues_after_a_completed_run() {
    let mut p = Program::<()>::load(vec![
        ChoiceRelative { offset: 2 },
        atom("first"),
        Halt,
        atom("next"),
        Halt,
    ]);
    p.run().unwrap();
    assert_eq!(
        p.answers(1).collect::<Result<Vec<_>, _>>().unwrap(),
        [vec![Term::str("next")]]
    );
    let mut failed = Program::<()>::load(vec![Fail, Halt]);
    assert!(failed.run().is_err());
    assert_eq!(failed.answers(0).count(), 0);
}

#[test]
fn a_discarded_register_cannot_escape_as_an_answer() {
    // A failed zero-arity alternative leaves a reference to a younger
    // variable in R0. The second alternative produces no value there.
    let p = Program::<()>::load(vec![
        AssertClause {
            predicate: "attempt/0".into(),
            address: 4,
        },
        AssertClause {
            predicate: "attempt/0".into(),
            address: 7,
        },
        Call {
            predicate: "attempt/0".into(),
        },
        Halt,
        ClauseHead {
            nvars: 1,
            patterns: vec![].into(),
        },
        PutVar {
            register: 0,
            var_id: 0,
            name: String::new(),
        },
        Fail,
        ClauseHead {
            nvars: 0,
            patterns: vec![].into(),
        },
        Proceed,
    ]);
    assert!(p.is_lowered());
    assert!(matches!(
        p.answers(1).next(),
        Some(Err(
            lam_core::machine::error_handling::MachineError::UninitializedRegister(0)
        ))
    ));
}

#[test]
fn rebased_choices_preserve_source_addresses_and_answer_order() {
    let code = vec![
        AssertClause {
            predicate: "probe/0".into(),
            address: 4,
        },
        ClauseInfo {
            address: 4,
            head: Term::str("probe"),
            body: Term::str("true"),
        },
        Call {
            predicate: "probe/0".into(),
        },
        Halt,
        ClauseHead {
            nvars: 0,
            patterns: vec![].into(),
        },
        Choice { alternative: 8 },
        atom("first"),
        Proceed,
        ChoiceRelative { offset: 2 },
        atom("second"),
        Proceed,
        atom("last"),
        Proceed,
    ];
    {
        let program = Program::<()>::load(code);
        assert!(program.is_lowered());
        let got = program.answers(1).collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(got, ["first", "second", "last"].map(|v| vec![Term::str(v)]));
    }
}

#[test]
fn loader_preserves_nonstatic_registration_and_unsupported_instructions() {
    let code = vec![
        AssertClause {
            predicate: "v/1".into(),
            address: 5,
        },
        PutConst {
            register: 0,
            value: 4,
        },
        Call {
            predicate: "v/1".into(),
        },
        Halt,
        Fail,
        ClauseHead {
            nvars: 0,
            patterns: vec![Term::Const(4)].into(),
        },
        Proceed,
    ];
    let p = Program::<()>::load(code);
    assert!(!p.is_lowered());
    assert_eq!(p.answers(1).next().unwrap().unwrap(), [Term::Const(4)]);
    for code in [
        vec![
            Halt,
            AssertClause {
                predicate: "late/0".into(),
                address: 0,
            },
        ],
        vec![
            AssertClause {
                predicate: "invalid/0".into(),
                address: 0,
            },
            Halt,
        ],
        vec![
            ClauseInfo {
                address: 2,
                head: Term::str("x"),
                body: Term::str("true"),
            },
            Choice { alternative: 0 },
            Halt,
        ],
    ] {
        assert!(!Program::<()>::load(code).is_lowered());
    }
}

#[test]
fn compiler_source_materializes_only_when_general_instructions_are_needed() {
    use lam_core::machine::{instruction::Instruction, InstructionSource};
    use std::cell::Cell;
    struct Source<'a> {
        code: Vec<Instruction>,
        copies: &'a Cell<usize>,
    }
    impl InstructionSource for Source<'_> {
        fn instruction_count(&self) -> usize {
            self.code.len()
        }
        fn instructions(&self) -> impl Iterator<Item = impl std::borrow::Borrow<Instruction>> {
            self.code.iter().cloned()
        }
        fn into_instructions(self) -> Vec<Instruction> {
            self.copies.set(self.copies.get() + 1);
            self.code
        }
    }
    let count = Cell::new(0);
    let p = Program::<()>::load(Source {
        code: vec![atom("ok"), Halt],
        copies: &count,
    });
    assert_eq!(p.answers(1).next().unwrap().unwrap(), [Term::str("ok")]);
    assert_eq!(count.get(), 0);
    let p = Program::<()>::load(Source {
        code: vec![
            atom("first"),
            PutConst {
                register: 0,
                value: 7,
            },
            Halt,
        ],
        copies: &count,
    });
    assert_eq!(p.answers(1).next().unwrap().unwrap(), [Term::Const(7)]);
    assert_eq!(count.get(), 1);
}

#[test]
fn isolated_search_returns_the_program_even_on_error() {
    use lam_core::machine::core::Vm;
    let mut parent = Vm::<()>::new(2, vec![atom("outside"), Halt]);
    parent.run().unwrap();
    let original = parent.code.as_ptr();
    let pc = parent.pc;
    let result: Result<(), &str> = parent.with_isolated_search(|child, _, _| {
        assert_eq!(child.code.as_ptr(), original);
        assert!(child.registers[0].is_none());
        child.registers[0] = Some(Term::str("inside"));
        child.code.push(Fail);
        child.sync_code();
        child.with_isolated_search(|inner, _, _| {
            assert!(matches!(inner.code.last(), Some(Fail)));
            Err("stop")
        })
    });
    assert_eq!(result, Err("stop"));
    assert_eq!(parent.pc, pc);
    assert_eq!(parent.registers[0], Some(Term::str("outside")));
    assert!(matches!(parent.code.last(), Some(Fail)));
}

#[test]
fn pruning_preserves_outer_alternatives_and_rejects_missing_markers() {
    use lam_core::machine::error_handling::MachineError;
    for general in [false, true] {
        let load = |mut code: Vec<_>| {
            if general {
                code.insert(
                    0,
                    PutConst {
                        register: 0,
                        value: 77,
                    },
                );
            }
            let program = Program::<()>::load(code);
            assert_eq!(program.is_lowered(), !general);
            program
        };
        let program = load(vec![
            ChoiceRelative { offset: 7 },
            SaveChoice { var_id: 0 },
            ChoiceRelative { offset: 3 },
            CutTo { var_id: 0 },
            atom("inner"),
            Halt,
            atom("discarded"),
            Halt,
            atom("outer"),
            Halt,
        ]);
        let answers = program.answers(1).collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(
            answers,
            [vec![Term::str("inner")], vec![Term::str("outer")]]
        );
        let mut invalid = load(vec![CutTo { var_id: 0 }, Halt]).answers(0);
        assert!(matches!(
            invalid.next(),
            Some(Err(MachineError::InvalidControlState(_)))
        ));
        assert!(invalid.next().is_none());
    }
}

#[test]
fn arithmetic_before_and_after_retry_keeps_only_the_current_answer() {
    use lam_core::machine::instruction::CmpOp;
    use Term::{Const, Var};
    let clause = |name: &str, address| AssertClause {
        predicate: name.into(),
        address,
    };
    let invoke = |name: &str, args: Vec<Term>| CallArgs {
        predicate: name.into(),
        args: args.into(),
    };
    let head = |nvars, patterns: Vec<Term>| ClauseHead {
        nvars,
        patterns: patterns.into(),
    };
    let code = vec![
        clause("cost/2", 7),
        clause("tax/1", 14),
        clause("tax/1", 16),
        clause("check/1", 18),
        invoke("cost/2", vec![Const(3), Var(0)]),
        PutVar {
            register: 0,
            var_id: 0,
            name: String::new(),
        },
        Halt,
        head(5, vec![Var(0), Var(1)]),
        IsTerm {
            target: Var(2),
            expr: Term::compound("+", vec![Var(0), Const(2)]),
        },
        invoke("tax/1", vec![Var(3)]),
        IsTerm {
            target: Var(4),
            expr: Term::compound("+", vec![Var(2), Var(3)]),
        },
        invoke("check/1", vec![Var(4)]),
        IsTerm {
            target: Var(1),
            expr: Var(4),
        },
        Proceed,
        head(0, vec![Const(1)]),
        Proceed,
        head(0, vec![Const(3)]),
        Proceed,
        head(2, vec![Var(0)]),
        IsTerm {
            target: Var(1),
            expr: Const(4),
        },
        Compare {
            op: CmpOp::Gt,
            lhs: Var(0),
            rhs: Var(1),
        },
        Proceed,
    ];
    let program = Program::<()>::load(code);
    assert!(program.is_lowered());
    assert_eq!(
        program.answers(1).collect::<Result<Vec<_>, _>>().unwrap(),
        [vec![Const(6)], vec![Const(8)]]
    );
}
