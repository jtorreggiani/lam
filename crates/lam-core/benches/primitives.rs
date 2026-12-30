//! Pure LAM workloads. Construct and lower each image outside the timed region.
use lam_core::machine::{
    instruction::Instruction::*, term::Term, unification::BindingStore, Program,
};
use std::{hint::black_box, time::Instant};

fn main() {
    let mut store = BindingStore::new();
    let now = Instant::now();
    for i in 0..1_000_000 {
        store.bind(0, black_box(&Term::Const(i))).unwrap();
        black_box(store.resolve_ref(&Term::Var(0)));
        store.undo_trail(0);
    }
    assert!(store.is_unbound_everywhere());
    println!("1M binds, dereferences and rollbacks {:?}", now.elapsed());
    for keys in [1, 256, 4096] {
        const N: usize = 4096;
        let mut code = Vec::new();
        for i in 0..N {
            code.push(AssertClause {
                predicate: "r/2".into(),
                address: N + 3 + 2 * i,
            });
        }
        code.push(CallArgs {
            predicate: "r/2".into(),
            args: vec![Term::Const(0), Term::Var(0)].into(),
        });
        code.push(PutVar {
            register: 0,
            var_id: 0,
            name: String::new(),
        });
        code.push(Halt);
        for i in 0..N {
            code.push(ClauseHead {
                nvars: 0,
                patterns: vec![Term::Const((i % keys) as i64), Term::Const(i as i64)].into(),
            });
            code.push(Proceed);
        }
        let mut elapsed = std::time::Duration::ZERO;
        for _ in 0..20 {
            let p = Program::<()>::load(code.clone());
            assert!(p.is_lowered());
            let mut cursor = p.answers(1);
            let now = Instant::now();
            for i in (0..N).step_by(keys) {
                assert_eq!(
                    black_box(cursor.next().unwrap().unwrap()),
                    [Term::Const(i as i64)]
                );
            }
            assert!(cursor.next().is_none());
            elapsed += now.elapsed();
        }
        println!("20 probes over {N} rows with {keys} distinct keys including projection and retry {elapsed:?}");
    }
}
