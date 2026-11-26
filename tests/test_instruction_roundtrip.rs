//! Verifies that every instruction's Display form parses back to the same
//! instruction, so compiled `.lam` files are faithful.

use lam::machine::arithmetic::Expression;
use lam::machine::instruction::Instruction;
use lam::machine::instruction_parser::parse_instructions;
use lam::machine::term::Term;

#[test]
fn test_display_parse_roundtrip() {
    let instructions = vec![
        Instruction::PutConst { register: 0, value: -7 },
        Instruction::PutVar { register: 1, var_id: 3, name: "X".to_string() },
        Instruction::GetConst { register: 2, value: 42 },
        Instruction::GetVar { register: 0, var_id: 9, name: "Who".to_string() },
        Instruction::Call { predicate: "parent/2".to_string() },
        Instruction::Proceed,
        Instruction::Choice { alternative: 12 },
        Instruction::Allocate { n: 4 },
        Instruction::Deallocate,
        Instruction::ArithmeticIs {
            target: 3,
            expression: Expression::Add(
                Box::new(Expression::Mul(
                    Box::new(Expression::Const(2)),
                    Box::new(Expression::Var(1)),
                )),
                Box::new(Expression::Const(1)),
            ),
        },
        Instruction::SetLocal { index: 0, value: Term::Const(99) },
        Instruction::SetLocal { index: 1, value: Term::Str("hello world".to_string().into()) },
        Instruction::GetLocal { index: 2, register: 5 },
        Instruction::Fail,
        Instruction::GetStructure { register: 1, functor: "f".to_string(), arity: 2 },
        Instruction::IndexedCall { predicate: "p".to_string(), index_register: 0 },
        Instruction::MultiIndexedCall { predicate: "q".to_string(), index_registers: vec![0, 1] },
        Instruction::TailCall { predicate: "loop/1".to_string() },
        Instruction::AssertClause { predicate: "fact/1".to_string(), address: 10 },
        Instruction::RetractClause { predicate: "fact/1".to_string(), address: 10 },
        Instruction::Cut,
        Instruction::BuildCompound { target: 2, functor: "cons".to_string(), arg_registers: vec![0, 1] },
        Instruction::PutStr { register: 0, value: "Hello, world".to_string() },
        Instruction::GetStr { register: 1, value: "mary".to_string() },
        Instruction::Move { src: 1, dst: 0 },
        Instruction::EnterClause { nvars: 3 },
        Instruction::PutTerm {
            register: 0,
            term: Term::compound(".".to_string(), vec![
                Term::Const(1),
                Term::compound(".".to_string(), vec![
                    Term::Var(2),
                    Term::Str("[]".to_string().into()),
                ]),
            ]),
        },
        Instruction::GetTerm {
            register: 1,
            term: Term::compound("point".to_string(), vec![Term::Var(0), Term::Const(-4)]),
        },
        Instruction::Halt,
    ];

    let text: String = instructions
        .iter()
        .map(|i| format!("{}\n", i))
        .collect();
    let reparsed = parse_instructions(&text)
        .unwrap_or_else(|e| panic!("Round-trip parse failed: {}\nProgram was:\n{}", e, text));
    assert_eq!(reparsed, instructions, "Round-trip mismatch.\nProgram was:\n{}", text);
}
