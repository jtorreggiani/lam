use lam_ir::{Call, Term::*};
use lam_optimizer::{plan_set_join, Mode::*};
#[test]
fn ground_checks_and_shared_positions() {
    let call = |name: &str, args: Vec<_>| Call {
        relation: name.into(),
        args: args.into(),
    };
    let calls = [
        call("a/2", vec![Var(0), Var(0)]),
        call("b/1", vec![Const(1)]),
        call("c/1", vec![Var(0)]),
    ];
    let plan = plan_set_join(&calls, &[("a/2".into(), 2), ("c/1".into(), 3)].into()).unwrap();
    assert_eq!(
        plan.iter().map(|p| p.position).collect::<Vec<_>>(),
        [1, 0, 2]
    );
    assert_eq!(plan[1].modes, [Fresh, Shared]);
    assert!(!plan[1].semidet);
    assert!(plan[2].semidet);
    assert_eq!(plan[2].modes, [Ground]);
}

#[test]
fn only_bound_unique_keys_are_semideterministic() {
    let calls: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .map(|name| Call {
            relation: name.into(),
            args: vec![Const(7), Var(0)].into(),
        })
        .collect();
    let sizes = [("a".into(), 2), ("b".into(), 50), ("c".into(), 100)].into();
    let plan = lam_optimizer::plan_with_keys(&calls, &sizes, |name, column| {
        matches!((name, column), ("a", 1) | ("b", 0))
    })
    .unwrap();
    assert_eq!(plan[0].position, 1);
    assert!(plan[0].semidet);
    assert_eq!(plan[1].modes, [Ground, Ground]);
    let plain = plan_set_join(&calls, &sizes).unwrap();
    assert!(!plain[0].semidet);
}
