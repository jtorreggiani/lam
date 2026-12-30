use lam_compiler::assemble;
use lam_ir::{Call, Clause, Goal, Instruction as I, Module, Term};

fn call(relation: &str) -> Call {
    Call {
        relation: relation.into(),
        args: vec![Term::Var(0)].into(),
    }
}

fn alternative(relation: &str) -> Clause {
    Clause {
        head: call(relation),
        locals: 1,
        goals: vec![],
        needs_frame: false,
        source: None,
    }
}

#[test]
fn every_alternative_must_allow_final_transfer() {
    for needs_frame in [true, false] {
        let mut caller = alternative("start/1");
        caller
            .goals
            .push(Goal::Block(vec![I::ChoiceRelative { offset: 1 }, I::Fail]));
        caller.goals.push(Goal::Invoke(call("end/1")));
        let mut last = alternative("end/1");
        last.needs_frame = needs_frame;
        last.source = Some((Term::compound("end", vec![Term::Var(0)]), Term::str("true")));
        let (code, addresses) = assemble(Module {
            clauses: vec![caller, alternative("end/1"), last],
            entry: vec![Goal::Invoke(call("start/1"))],
        });
        let start = addresses["start/1"][0];
        assert_eq!(start, 6);
        assert_eq!(code[start + 1], I::ChoiceRelative { offset: 1 });
        assert_eq!(code[start + 2], I::Fail);
        if needs_frame {
            assert!(matches!(&code[start + 3], I::CallArgs { .. }));
            assert_eq!(code[start + 4], I::Proceed);
        } else {
            assert!(matches!(&code[start + 3], I::TailCallArgs { .. }));
        }
        for &address in &addresses["end/1"] {
            assert!(matches!(code[address], I::ClauseHead { .. }));
        }
        assert!(matches!(code[3],I::ClauseInfo{address,..} if address==addresses["end/1"][1]));
    }
}

#[test]
fn streamed_and_serialized_images_enumerate_the_same_rows() {
    use lam_core::machine::Program;
    fn relation() -> Module {
        let mut module = Module::default();
        for (i, key) in ["ink", "paper", "ink"].iter().enumerate() {
            let mut clause = alternative("stock/1");
            clause.locals = 0;
            clause.head.args = vec![Term::str(*key)].into();
            if i != 1 {
                clause.source = Some((
                    Term::compound("stock", clause.head.args.clone()),
                    Term::str("true"),
                ));
            }
            module.clauses.push(clause);
        }
        module.entry = vec![
            Goal::Block(vec![]),
            Goal::Invoke(call("stock/1")),
            Goal::Block(vec![I::PutVar {
                register: 0,
                var_id: 0,
                name: "X".into(),
            }]),
        ];
        module
    }
    let (code, catalog) = assemble(relation());
    assert_eq!(catalog["stock/1"], [8, 10, 12]);
    for p in [
        lam_compiler::load::<()>(relation()),
        Program::<()>::load(code),
    ] {
        assert!(p.is_lowered());
        assert_eq!(
            p.answers(1).collect::<Result<Vec<_>, _>>().unwrap(),
            ["ink", "paper", "ink"].map(|v| vec![Term::str(v)])
        );
    }
}
