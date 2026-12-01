//! Reproducible, bounded differential fuzzing. No external fuzz runtime needed.
//! This is testing, not a proof over every possible program.
use lam::machine::arithmetic::{MAX_INTEGER, MIN_INTEGER};
use lam::machine::core::Machine;
use lam::machine::error_handling::MachineError;
use lam::machine::heap::HeapMachine;
use lam::machine::instruction::{CmpOp, Instruction};
use lam::machine::instruction_parser::parse_instructions;
use lam::machine::term::Term;
use lam::prolog::compiler::compile_prolog;

#[derive(Clone, Debug)]
enum Expr {
    Value(i64),
    Arg(usize),
    Op(usize, Box<Expr>, Box<Expr>),
}
const OPS: [&str; 5] = ["+", "-", "*", "//", "mod"];
const EDGES: [i64; 15] = [
    MIN_INTEGER,
    MIN_INTEGER + 1,
    -4294967296,
    -2147483648,
    -7,
    -2,
    -1,
    0,
    1,
    2,
    7,
    2147483647,
    4294967296,
    MAX_INTEGER - 1,
    MAX_INTEGER,
];
#[derive(Debug, PartialEq)]
enum Error {
    Overflow,
    Zero,
}

// Independent mathematical model: no production arithmetic helpers. i128
// can exactly hold a product of any two signed 61-bit operands. Range checks
// happen at every node, matching the documented intermediate-value contract.
fn oracle(expr: &Expr, args: [i64; 2]) -> Result<i64, Error> {
    let value = match expr {
        Expr::Value(n) => *n as i128,
        Expr::Arg(i) => args[*i] as i128,
        Expr::Op(op, left, right) => {
            let a = oracle(left, args)? as i128;
            let b = oracle(right, args)? as i128;
            match op {
                0 => a.checked_add(b).unwrap(),
                1 => a.checked_sub(b).unwrap(),
                2 => a.checked_mul(b).unwrap(),
                3 | 4 if b == 0 => return Err(Error::Zero),
                3 => a.checked_div(b).unwrap(),
                // Define modulo via floor division, rather than copying the
                // production implementation's signed remainder adjustment.
                4 => {
                    let q = if b > 0 {
                        a.div_euclid(b)
                    } else {
                        (-a).div_euclid(-b)
                    };
                    a - b * q
                }
                _ => unreachable!(),
            }
        }
    };
    if (-(1i128 << 60)..(1i128 << 60)).contains(&value) {
        Ok(value as i64)
    } else {
        Err(Error::Overflow)
    }
}
impl Expr {
    fn term(&self) -> Term {
        match self {
            Self::Value(n) => Term::Const(*n),
            Self::Arg(i) => Term::Var(i + 1),
            Self::Op(op, a, b) => Term::compound(OPS[*op], vec![a.term(), b.term()]),
        }
    }
    fn source(&self) -> String {
        match self {
            Self::Value(n) => format!("({n})"),
            Self::Arg(i) => ["A", "B"][*i].into(),
            Self::Op(op, a, b) => format!("({} {} {})", a.source(), OPS[*op], b.source()),
        }
    }
}
fn assert_outcome(result: Result<(), MachineError>, expected: &Result<i64, Error>) {
    match (result, expected) {
        (Ok(()), Ok(_)) => {}
        (Err(MachineError::ArithmeticError(message)), Err(kind)) => {
            let expected = match kind {
                Error::Overflow => "Integer overflow",
                Error::Zero => "Division by zero",
            };
            assert!(
                message.starts_with(expected),
                "{message}; expected {expected}"
            );
        }
        (Err(MachineError::Exception(Term::Compound(f,args))), Err(kind)) => {
            assert_eq!(f.as_ref(),"error");
            assert_eq!(args[0],Term::compound("evaluation_error",vec![Term::str(match kind {Error::Overflow=>"int_overflow",Error::Zero=>"zero_divisor"})]));
        },
        (actual, expected) => panic!("actual={actual:?}, expected={expected:?}"),
    }
}
fn check(expr: &Expr, args: [i64; 2], compiled: bool) {
    let expected = oracle(expr, args);
    for builtin in [false, true] {
        let mut code = vec![];
        for (i, value) in args.into_iter().enumerate() {
            code.push(Instruction::CallArgs {
                predicate: "=".into(),
                args: vec![Term::Var(i + 1), Term::Const(value)].into(),
            });
        }
        code.push(if builtin {
            Instruction::CallArgs {
                predicate: "is".into(),
                args: vec![Term::Var(0), expr.term()].into(),
            }
        } else {
            Instruction::IsTerm {
                target: Term::Var(0),
                expr: expr.term(),
            }
        });
        if let Ok(value) = expected {
            code.push(Instruction::Compare {
                op: CmpOp::Eq,
                lhs: Term::Var(0),
                rhs: Term::Const(value),
            });
        }
        code.push(Instruction::Halt);
        let text = code.iter().map(|i| format!("{i}\n")).collect::<String>();
        let parsed = parse_instructions(&text).unwrap();
        assert_eq!(code, parsed);
        assert_outcome(Machine::new(3, parsed).run(), &expected);
        assert_outcome(
            HeapMachine::try_new(&code)
                .expect("must run heap, not fallback")
                .run(),
            &expected,
        );
    }
    if compiled {
        // Bind the result in the head so a wrong arithmetic answer causes
        // unification failure. An alternative must never hide a hard error.
        let alternative = if expected.is_err() { "p(_, _, _)." } else { "" };
        let source = format!(
            "p(A, B, R) :- R is {}. {alternative} main :- p({}, {}, {}).",
            expr.source(),
            args[0],
            args[1],
            expected.as_ref().copied().unwrap_or(0)
        );
        let (code, _) = compile_prolog(&source).unwrap();
        let text = code.iter().map(|i| format!("{i}\n")).collect::<String>();
        assert_outcome(
            Machine::new(3, parse_instructions(&text).unwrap()).run(),
            &expected,
        );
        assert_outcome(
            HeapMachine::try_new(&code)
                .expect("compiled heap path")
                .run(),
            &expected,
        );
    }
}

// Specified PRNG makes a seed reproducible across machines and crate updates.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn number(&mut self) -> i64 {
        match self.pick(3) {
            0 => EDGES[self.pick(EDGES.len())],
            1 => self.pick(201) as i64 - 100,
            _ => (self.next() >> 3) as i64 + MIN_INTEGER,
        }
    }
    fn expr(&mut self, depth: usize) -> Expr {
        if depth == 0 || self.pick(4) == 0 {
            if self.pick(3) == 0 {
                Expr::Arg(self.pick(2))
            } else {
                Expr::Value(self.number())
            }
        } else {
            Expr::Op(
                self.pick(5),
                Box::new(self.expr(depth - 1)),
                Box::new(self.expr(depth - 1)),
            )
        }
    }
}
fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .map(|v| {
            v.parse()
                .expect("fuzz settings must be unsigned decimal integers")
        })
        .unwrap_or(default)
}

#[test]
fn exhaustive_small_domain_and_boundary_pairs() {
    let values = (-12..=12).chain(EDGES).collect::<Vec<_>>();
    for a in &values {
        for b in &values {
            for op in 0..5 {
                let expr = Expr::Op(op, Box::new(Expr::Arg(0)), Box::new(Expr::Arg(1)));
                // Context is retained if the underlying assertion panics.
                let result = std::panic::catch_unwind(|| check(&expr, [*a, *b], false));
                assert!(result.is_ok(), "counterexample: {a} {} {b}", OPS[op]);
            }
        }
    }
}

#[test]
fn generated_expression_trees_match_independent_model() {
    let seed = setting("LAM_FUZZ_SEED", 20261201);
    let cases = setting("LAM_FUZZ_CASES", 2000);
    let mut rng = Rng(seed);
    for case in 0..cases {
        let expr = rng.expr(3);
        let args = [rng.number(), rng.number()];
        let result = std::panic::catch_unwind(|| check(&expr, args, true));
        assert!(
            result.is_ok(),
            "counterexample seed={seed} case={case} args={args:?} expression={}",
            expr.source()
        );
    }
}

#[test]
fn bounded_parser_mutations_never_panic() {
    use lam::machine::arithmetic::parse_expression;
    use lam::machine::instruction_parser::parse_term_syntax;
    use lam::prolog::parser::{parse_program, parse_term};
    let seed = setting("LAM_FUZZ_SEED", 20261201);
    let mut rng = Rng(seed);
    let corpus = [
        "?- X is -1152921504606846976 / -1.",
        "p([H|T], 'text').",
        "PUT_CONST R0, 42",
        "IS_TERM V0, +(1, 2)",
        "(R0 + 3) / 0",
        "f(V0, \"text\")",
        "?- X = 'éλ🙂'.",
    ];
    let alphabet: Vec<char> = "0123456789+-*/().,[]|_RVAe '\"%#\n\tλé🙂".chars().collect();
    for case in 0..setting("LAM_FUZZ_CASES", 2000) {
        let mut chars: Vec<char> = corpus[rng.pick(corpus.len())].chars().collect();
        for _ in 0..(1 + rng.pick(8)) {
            let pos = rng.pick(chars.len() + 1);
            if rng.pick(3) == 0 && pos < chars.len() {
                chars.remove(pos);
            } else {
                chars.insert(pos, alphabet[rng.pick(alphabet.len())]);
            }
        }
        let input: String = chars.into_iter().collect();
        let result = std::panic::catch_unwind(|| {
            let _ = parse_expression(&input);
            let _ = parse_program(&input);
            let _ = parse_term(&input);
            let _ = parse_term_syntax(&input);
            let _ = parse_instructions(&input);
        });
        assert!(
            result.is_ok(),
            "parser counterexample seed={seed} case={case} input={input:?}"
        );
    }
}

#[test]
fn generated_comparisons_match_integer_ordering() {
    let seed = setting("LAM_FUZZ_SEED", 20261201);
    let mut rng = Rng(seed);
    for case in 0..setting("LAM_FUZZ_CASES", 2000) {
        let (a, b) = (rng.number(), rng.number());
        // Independent comparison expectations, not CmpOp::holds.
        let comparisons = [
            (CmpOp::Lt, a < b),
            (CmpOp::Gt, a > b),
            (CmpOp::Le, a <= b),
            (CmpOp::Ge, a >= b),
            (CmpOp::Eq, a == b),
            (CmpOp::Ne, a != b),
        ];
        for (op, expected) in comparisons {
            for builtin in [false, true] {
                let instruction = if builtin {
                    Instruction::CallArgs {
                        predicate: op.symbol().into(),
                        args: vec![Term::Const(a), Term::Const(b)].into(),
                    }
                } else {
                    Instruction::Compare {
                        op,
                        lhs: Term::Const(a),
                        rhs: Term::Const(b),
                    }
                };
                let code = vec![instruction, Instruction::Halt];
                for result in [
                    Machine::new(2, code.clone()).run(),
                    HeapMachine::try_new(&code).unwrap().run(),
                ] {
                    match (result, expected) {
                        (Ok(()), true) | (Err(MachineError::ComparisonFailed(_)), false) => {},
                        (result, _) => panic!("seed={seed} case={case}: {a} {} {b}, expected {expected}, got {result:?}", op.symbol()),
                    }
                }
            }
        }
    }
}
