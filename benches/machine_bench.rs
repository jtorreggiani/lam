//! Fresh-state, output-free benchmarks. Compile/load/setup/drop are outside
//! execution timings; construction and compilation have separate measurements.
use criterion::{black_box, criterion_group, criterion_main, BatchSize, Criterion};
use lam::machine::{error_handling::MachineError, heap::HeapMachine};
use lam::prolog::compiler::compile_prolog;
use lam::{core::Machine, instruction::Instruction, term::Term};
use std::time::Duration;

// Match the production CLI allocator rather than benchmarking a different heap.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn checked(result: Result<(), MachineError>, failure: bool) {
    if failure {
        assert!(
            matches!(&result,Err(e) if e.is_failure() || matches!(e,MachineError::NoChoicePoint)),
            "{result:?}"
        );
    } else {
        result.expect("benchmark program must succeed");
    }
}
fn execution(c: &mut Criterion, name: &str, source: &str, failure: bool) {
    let (code, _) = compile_prolog(source).unwrap();
    let heap = HeapMachine::try_new(&code).is_some();
    eprintln!(
        "workload={name} auto_engine={}",
        if heap { "heap" } else { "reference" }
    );
    checked(Machine::new(16, code.clone()).run(), failure);
    if heap {
        checked(HeapMachine::try_new(&code).unwrap().run(), failure);
    }
    let mut group = c.benchmark_group(format!("execute/{name}"));
    group.bench_function("reference", |b| {
        b.iter_batched_ref(
            || Machine::new(16, code.clone()),
            |m| checked(black_box(m).run(), failure),
            BatchSize::PerIteration,
        )
    });
    if heap {
        group.bench_function("heap", |b| {
            b.iter_batched_ref(
                || HeapMachine::try_new(&code).unwrap(),
                |m| checked(black_box(m).run(), failure),
                BatchSize::PerIteration,
            )
        });
    }
    // Stable ID: compares real automatic engine selection before/after a change.
    group.bench_function("auto", |b| {
        if heap {
            b.iter_batched_ref(
                || HeapMachine::try_new(&code).unwrap(),
                |m| checked(black_box(m).run(), failure),
                BatchSize::PerIteration,
            )
        } else {
            b.iter_batched_ref(
                || Machine::new(16, code.clone()),
                |m| checked(black_box(m).run(), failure),
                BatchSize::PerIteration,
            )
        }
    });
    group.finish();
}
fn benchmarks(c: &mut Criterion) {
    let left = Term::compound("f", vec![Term::Const(1), Term::Var(1)]);
    let right = Term::compound("f", vec![Term::Const(1), Term::Const(2)]);
    c.bench_function("unify/fresh_variable", |b| {
        b.iter_batched_ref(
            || Machine::new(2, vec![]),
            |m| {
                m.unify(black_box(&left), black_box(&right)).unwrap();
                assert_eq!(m.uf.resolve(&Term::Var(1)), Term::Const(2));
            },
            BatchSize::PerIteration,
        )
    });
    c.bench_function("startup/reference_construct_drop", |b| {
        b.iter(|| black_box(Machine::new(2, vec![Instruction::Halt])))
    });
    let counter = "count(0). count(N) :- N>0,M is N-1,count(M). main :- count(3000).";
    c.bench_function("startup/compile_counter", |b| {
        b.iter(|| black_box(compile_prolog(black_box(counter)).unwrap()))
    });
    execution(c, "counter", counter, false);
    execution(
        c,
        "typed_counter",
        "count(0). count(N) :- N>0,integer(N),M is N-1,count(M). main :- count(3000).",
        false,
    );
    let fib = include_str!("prolog/fib.pl").split("\n?-").next().unwrap();
    execution(c, "fib18", &format!("{fib}\nmain :- fib(18,2584)."), false);
    let nrev = include_str!("prolog/nrev.pl").split("\n?-").next().unwrap();
    execution(
        c,
        "nrev30x50",
        &format!("{nrev}\nmain :- mklist(30,L),iter(50,L),nrev([3,2,1],[1,2,3])."),
        false,
    );
    let queens = include_str!("prolog/queens.pl")
        .split("\n?-")
        .next()
        .unwrap();
    execution(
        c,
        "queens8_all",
        &format!("{queens}\nmain :- queens(8,_),fail."),
        true,
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.txt");
    std::fs::write(&path, vec![b'a'; 4096]).unwrap();
    execution(c,"read4096",&format!("scan(_,0). scan(S,N) :- N>0,get_code(S,97),M is N-1,scan(S,M). main :- open('{}',read,S),scan(S,4096),get_code(S,-1),close(S).",path.display()),false);
}
criterion_group! { name = benches; config = Criterion::default().sample_size(30).warm_up_time(Duration::from_millis(500)).measurement_time(Duration::from_secs(2)); targets = benchmarks }
criterion_main!(benches);
