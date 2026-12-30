use lam_runtime::{propagate, Arc, RoundRobin, Table};

#[test]
fn delta_is_a_set_and_retains_insertion_order() {
    let mut t = Table::default();
    assert!(t.insert(3));
    t.advance();
    assert!(!t.insert(3));
    assert!(t.insert(2));
    assert_eq!(t.delta(), [2]);
    assert_eq!(t.rows(), [3, 2]);
    t.advance();
    assert!(t.delta().is_empty());
}

#[test]
fn rotate_until_all_queries_exhaust() {
    let answers: RoundRobin<_> = [0..3, 4..4, 5..7].into_iter().collect();
    assert_eq!(answers.collect::<Vec<_>>(), [0, 5, 1, 6, 2]);
}

#[test]
fn restrictions_reach_a_fixed_point_in_both_directions() {
    let lt = |left, right| Arc {
        left,
        right,
        accepts: |a: &i32, b| a < b,
    };
    let constraints = [lt(0, 2), lt(2, 1)];
    let mut domains = [vec![1, 2, 3], vec![3], vec![1, 2, 3]];
    assert_eq!(propagate(&mut domains, &constraints), Ok(true));
    assert_eq!(domains, [vec![1], vec![3], vec![2]]);
    domains[1] = vec![2];
    assert_eq!(propagate(&mut domains, &constraints), Ok(false));
    assert!(propagate(&mut domains, &[lt(1, 3)]).is_err());
}

#[test]
fn nested_choices_restore_bindings_and_order_even_after_contradiction() {
    use lam_core::machine::term::Term;
    use lam_runtime::FiniteDomains;
    let neq = |left, right| Arc {
        left,
        right,
        accepts: |a: &i64, b| a != b,
    };
    let mut s = FiniteDomains::new(
        vec![vec![3, 1, 2, 2], vec![1, 2], vec![1, 2], vec![2, 1]],
        vec![neq(0, 1), neq(1, 2), neq(0, 2)],
    )
    .unwrap()
    .unwrap();
    let original = s.domains().to_vec();
    assert!(s.assign(3, 1).unwrap());
    assert!(!s.assign(0, 1).unwrap());
    assert_eq!(s.domains()[0], [3, 1, 2]);
    assert_eq!(s.bindings().binding(3), Some(&Term::Const(1)));
    assert!(s.assign(1, 1).unwrap());
    assert_eq!(s.bindings().binding(0), Some(&Term::Const(3)));
    assert_eq!(s.bindings().binding(2), Some(&Term::Const(2)));
    assert!(s.undo());
    assert!(s.bindings().binding(0).is_none());
    assert!(s.undo());
    assert!(!s.undo());
    assert_eq!(s.domains(), original);
    assert!(s.bindings().is_unbound_everywhere());
}

#[test]
fn failed_round_retries_and_partitions_multiple_changes_once() {
    let mut t = lam_runtime::Tables::default();
    for i in 0..2 {
        t.watch("x".into(), "output".into(), i).unwrap();
    }
    t.insert("x".into(), 1);
    assert_eq!(
        t.saturate(|_, _, emit| {
            emit(0);
            Err("stop")
        }),
        Err("stop")
    );
    assert!(t.rows("output").is_empty());
    for (row, expected) in [(1, 1), (2, 3), (2, 0)] {
        t.insert("x".into(), row);
        let mut pairs = vec![];
        t.saturate(|t, &pos, _| {
            for x in t.input("x", 0, pos) {
                for y in t.input("x", 1, pos) {
                    pairs.push((*x, *y));
                }
            }
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(pairs.len(), expected);
        pairs.sort();
        pairs.dedup();
        assert_eq!(pairs.len(), expected);
    }
}

#[test]
fn reversible_search_matches_exhaustive_assignments() {
    use lam_runtime::FiniteDomains;
    // Both orientations and a cycle require propagation beyond immediate neighbors.
    let arcs = vec![
        Arc {
            left: 2,
            right: 0,
            accepts: |x: &i64, y| x != y,
        },
        Arc {
            left: 0,
            right: 1,
            accepts: |x, y| x <= y,
        },
        Arc {
            left: 1,
            right: 2,
            accepts: |x, y| (x + y) % 2 == 1,
        },
    ];
    let mut solver = FiniteDomains::new(vec![vec![0, 1, 2, 3]; 3], arcs)
        .unwrap()
        .unwrap();
    let mut answers = vec![];
    let mut expected = vec![];
    for a in 0..4 {
        for b in 0..4 {
            for c in 0..4 {
                if a != c && a <= b && (b + c) % 2 == 1 {
                    expected.push((a, b, c));
                }
            }
        }
    }
    for a in 0..4 {
        if !solver.assign(0, a).unwrap() {
            continue;
        }
        for b in 0..4 {
            if !solver.assign(1, b).unwrap() {
                continue;
            }
            for c in 0..4 {
                if solver.assign(2, c).unwrap() {
                    answers.push((a, b, c));
                    assert!(solver.undo());
                }
            }
            assert!(solver.undo());
        }
        assert!(solver.undo());
    }
    assert_eq!(answers, expected);
    assert_eq!(solver.domains(), vec![vec![0, 1, 2, 3]; 3]);
}

#[test]
fn non_clone_rows_survive_collisions_growth_and_delta_changes() {
    #[derive(Debug, PartialEq, Eq)]
    struct Row(usize);

    impl std::hash::Hash for Row {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            state.write_u8(0);
        }
    }

    let mut tables = lam_runtime::Tables::default();
    tables.watch("input".into(), "copy".into(), ()).unwrap();
    for start in [0, 128] {
        for i in 0..start + 128 {
            assert_eq!(tables.insert("input".into(), Row(i)), i >= start);
        }
        tables
            .saturate(|tables, _, emit| {
                let delta = tables.input("input", 0, 0);
                assert_eq!(delta, (start..start + 128).map(Row).collect::<Vec<_>>());
                for row in delta {
                    emit(Row(row.0));
                    emit(Row(row.0));
                }
                Ok::<_, ()>(())
            })
            .unwrap();
        let mut copied: Vec<_> = tables.rows("copy").iter().map(|row| row.0).collect();
        copied.sort_unstable();
        assert_eq!(copied, (0..start + 128).collect::<Vec<_>>());
    }
}

#[test]
fn growing_the_table_hashes_each_incoming_row_once() {
    use std::cell::Cell;
    use std::hash::{Hash, Hasher};

    struct Counted<'a>(usize, &'a Cell<usize>);
    impl PartialEq for Counted<'_> {
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    impl Eq for Counted<'_> {}
    impl Hash for Counted<'_> {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.1.set(self.1.get() + 1);
            self.0.hash(state);
        }
    }
    let calls = Cell::new(0);
    let mut table = Table::default();
    for i in 0..4096 {
        assert!(table.insert(Counted(i, &calls)));
    }
    assert!(!table.insert(Counted(7, &calls)));
    assert_eq!(calls.get(), 4097);
}
