use lam_datalog::Database;

#[test]
fn recursive_delta_and_incremental_insertion() {
    let mut db =
        Database::parse("p(a,b). p(a,b). p(b,c). p(X,Z) :- p(X,Y),p(Y,Z). ?- p(a,Y).").unwrap();
    assert_eq!(db.evaluate().unwrap()[0], ["Y = b.", "Y = c."]);
    assert!(db.insert("p(d,a). bad(X).").is_err());
    db.insert("p(c,a).").unwrap();
    assert_eq!(db.evaluate().unwrap()[0], ["Y = a.", "Y = b.", "Y = c."]);
    db.saturate().unwrap();
    assert_eq!(db.rows("p/2").len(), 9);
}

#[test]
fn equality_anonymous_and_mutual_recursion() {
    let mut db = Database::parse(
        "e(-1,-1). e(a,b). t. f :- t. t :- f.
    ?- e(X,X). ?- e(_,_),f. ?- missing(X). ?- e(_,Y).",
    )
    .unwrap();
    assert_eq!(
        db.evaluate().unwrap(),
        vec![
            vec!["X = -1."],
            vec!["true."],
            vec!["false."],
            vec!["Y = -1.", "Y = b."]
        ]
    );
}

#[test]
fn reject_unsafe_or_non_flat_inputs() {
    for source in [
        "p(X).",
        "p(X):-q(Y).",
        "p(_):-q(_).",
        "p(f(a)).",
        "p(999999999999999999999).",
        "p(a)",
        "?- !.",
    ] {
        assert!(Database::parse(source).is_err(), "{source}");
    }
}

#[test]
fn exhaustive_three_vertex_closure() {
    use lam_core::machine::term::Term;
    for mask in 0..512 {
        let mut source = "r(X,Y):-edge(X,Y). r(X,Z):-r(X,Y),edge(Y,Z).".to_string();
        let mut reach = [false; 9];
        for (i, bit) in reach.iter_mut().enumerate() {
            *bit = mask & (1 << i) != 0;
            if *bit {
                source.push_str(&format!("edge({},{}).", i / 3, i % 3));
            }
        }
        for k in 0..3 {
            for i in 0..3 {
                for j in 0..3 {
                    reach[i * 3 + j] |= reach[i * 3 + k] && reach[k * 3 + j];
                }
            }
        }
        let mut db = Database::parse(&source).unwrap();
        db.saturate().unwrap();
        let rows = db.rows("r/2");
        for (i, bit) in reach.iter().enumerate() {
            assert_eq!(
                rows.contains(&vec![Term::Const(i as i64 / 3), Term::Const(i as i64 % 3)]),
                *bit,
                "graph {mask}"
            );
        }
    }
}

#[test]
fn repeated_outputs_survive_changed_keys_and_multiple_delta_positions() {
    let mut db = Database::parse(
        "a(1,b). a(2,c). d(b). d(c). r(X,k,X,Y):-a(X,Y),d(Y),a(X,Y). ?- r(X,k,X,Y).",
    )
    .unwrap();
    assert_eq!(
        db.evaluate().unwrap()[0],
        ["X = 1, Y = b.", "X = 2, Y = c."]
    );
    db.insert("a(1,c). a(2,d). d(d).").unwrap();
    assert_eq!(
        db.evaluate().unwrap()[0],
        [
            "X = 1, Y = b.",
            "X = 1, Y = c.",
            "X = 2, Y = c.",
            "X = 2, Y = d."
        ]
    );
}

#[test]
fn missing_join_input_can_be_populated_after_saturation() {
    let mut db = Database::parse(
        "isa(owl,bird). isa(wren,bird). isa(wren,bird).
         isa(X,Z) :- isa(X,Y), parent(Y,Z).
         ?- isa(X,Y), parent(Y,animal). ?- isa(X,animal).",
    )
    .unwrap();
    assert_eq!(db.evaluate().unwrap(), [vec!["false."], vec!["false."]]);
    db.insert("parent(bird,animal). parent(bird,animal).")
        .unwrap();
    assert_eq!(
        db.evaluate().unwrap(),
        [
            vec!["X = owl, Y = bird.", "X = wren, Y = bird."],
            vec!["X = owl.", "X = wren."],
        ]
    );
}

#[test]
fn ontology_deduplicates_proofs_and_propagates_new_class_edges() {
    let mut db = Database::parse(include_str!("../../../examples/ontology.dl")).unwrap();
    assert_eq!(
        db.evaluate().unwrap(),
        [vec!["X = pip."], vec!["X = cliff."], vec!["false."]]
    );
    db.insert("instance(ash, petrel). subclass(petrel, seabird). subclass(bird, seabird).")
        .unwrap();
    let answers = db.evaluate().unwrap();
    assert_eq!(answers[0], ["X = ash.", "X = pip."]);
    assert_eq!(db.evaluate().unwrap(), answers);
}

#[test]
fn shared_facts_and_vector_views_follow_incremental_updates() {
    use lam_core::term::Term;
    use std::rc::Rc;

    let mut db = Database::parse(
        "item(red). item(red,1). item(red,2). label(X,Y) :- item(X,Y). ?- label(X,Y).",
    )
    .unwrap();
    let first = Rc::clone(&db.shared_rows("item/2")[0]);
    let [Term::Str(a), _] = &*first else { panic!() };
    let [Term::Str(b), _] = &*db.shared_rows("item/2")[1] else {
        panic!()
    };
    assert!(Rc::ptr_eq(a, b));
    assert_eq!(db.rows("item/1").len(), 1);
    assert_eq!(db.rows("item/2").len(), 2);
    assert!(db.rows("label/2").is_empty());
    db.saturate().unwrap();
    assert_eq!(db.rows("label/2").len(), 2);
    db.insert("item(red,1). item(blue,3). fresh.").unwrap();
    assert_eq!(db.rows("fresh/0"), [Vec::<Term>::new()]);
    assert_eq!(db.rows("item/2").len(), 3);
    assert_eq!(db.rows("label/2").len(), 2);
    assert_eq!(
        db.evaluate().unwrap()[0],
        ["X = blue, Y = 3.", "X = red, Y = 1.", "X = red, Y = 2."]
    );
    assert_eq!(db.rows("label/2").len(), 3);
    assert!(Rc::ptr_eq(&first, &db.shared_rows("item/2")[0]));
}
