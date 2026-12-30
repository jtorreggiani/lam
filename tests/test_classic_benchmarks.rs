#![cfg(feature = "prolog")]
//! Check the same portable entry points used by bin/benchmark.
use lam::prolog::compiler::compile_prolog;

macro_rules! classic {
    ($name:ident) => {
        #[test]
        fn $name() {
            let source = include_str!(concat!("../benches/prolog/", stringify!($name), ".pl"));
            let (body, query) = source.split_once("\n?-").unwrap();
            assert_eq!(query.trim(), "bench_check.");
            let (code, _) = compile_prolog(&format!("{body}\nmain :- bench_check.")).unwrap();
            lam::machine::core::Machine::new(10, code.clone())
                .run()
                .unwrap();
            lowering::lowered(&code)
                .run()
                .unwrap();
        }
    };
}

classic!(quicksort);
classic!(boyer);
classic!(derive);
classic!(unify);
classic!(tak);
classic!(zebra);
classic!(sendmore);
classic!(flatten);
classic!(sieve);
classic!(poly_10);
classic!(prover);
classic!(chat_parser);

#[path = "support/lowering.rs"]
mod lowering;
