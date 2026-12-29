use lam::machine::heap::HeapMachine;
use lam::prolog::compiler::compile_prolog;

fn run(source: &str) {
    let (code, _) = compile_prolog(source).unwrap();
    HeapMachine::try_new(&code)
        .expect("must stay on heap engine")
        .run()
        .unwrap();
}

#[test]
fn zero_arity_retry_ignores_dead_registers() {
    run("p :- q(X), fail. p. q(a). main :- p,p.");
}

#[test]
fn type_guards_and_retry() {
    run("p(X) :- var(X), X=3, float(X). p(X) :- var(X), X=f(a).
         main :- p(X), compound(X), callable(X), nonvar(X), atom(a), atomic(3),
                 number(3), integer(3), callable([]), compound([a]), atomic([]).");
}

#[test]
fn secondary_index_preserves_wildcards_duplicates_and_order() {
    let src = "p(a,0,zero). p(a,1,one). p(a,X,before). p(a,2,two).
               p(a,2,second). p(a,Z,after). p(a,3,three). p(a,4,four).
               p(a,5,five). p(a,6,six).";
    for value in ["before", "two", "second", "after"] {
        run(&format!("{src} main :- p(a,2,{value})."));
    }
    run(&format!(
        "{src} first(R) :- p(a,2,R), !. main :- first(X), X=before, p(a,Y,six), Y=6."
    ));
}

#[test]
fn dense_and_sparse_dispatch_preserve_numeric_and_structure_keys() {
    let facts = (-10..10)
        .map(|i| format!("d({i}). s(k{i_abs}, {i}). s(f({i}), {i}). ", i_abs = i + 10))
        .collect::<String>();
    run(&format!(
        "{facts} main :- d(-8), d(9), s(k12,2), s(f(7),7)."
    ));
}

#[test]
fn protected_frames_survive_return_cut_and_collection() {
    run("p(a). p(b). inner(X) :- p(X), !.
         outer(X) :- p(X). walk(0). walk(N) :- N>0, M is N-1, consume(M), walk(M).
         consume(X) :- integer(X).
         main :- outer(X), inner(Y), walk(40000), X=b, Y=a.");
}

#[test]
fn list_copy_preserves_aliases_and_relational_modes() {
    run("join([],X,X). join([H|T],Z,[H|R]) :- join(T,Z,R).
         main :- join([A,B], [A], X), X=[1,2,1], A=1, B=2,
                 join(Q, [b], [a,b]), Q=[a],
                 join([a|U],[],Y), Y=[a,b], U=[b],
                 join([C], [], [c]), C=c.");
}

#[test]
fn recursive_guards_preserve_retry() {
    run("p(5). p(N) :- N<10, integer(N), M is N+2, p(M).
         q(0). q(N) :- N>0, M is N-2, q(M).
         choose(a) :- q(3). choose(b).
         main :- p(1), q(8), choose(b).");
}

#[test]
fn missing_and_duplicate_facts_are_not_folded_away() {
    let facts = (1..=12)
        .map(|i| format!("member_key({i}). "))
        .collect::<String>();
    run(&format!(
        "{facts}
        walk(0). walk(N) :- N>0, member_key(N), M is N-1, walk(M).
        test(bad) :- walk(13). test(good).
        main :- walk(12), test(X), !, X=good."
    ));
    let answers = enumerate(&format!(
        "{facts} member_key(7).
        walk(0). walk(N) :- N>0, member_key(7), M is N-1, walk(M).
        main :- walk(3), write(hit), nl, fail. main."
    ));
    assert_eq!(answers, "hit\n".repeat(8));
}

#[test]
fn recursive_guards_handle_open_tails() {
    run(
        "scan([],X,X). scan([H|T],X,Z) :- H>X, Y is X+1, scan(T,Y,Z).
         pick(bad) :- scan([3,1],0,2). pick(good).
         main :- pick(V), !, V=good, scan([2,4,6],0,3),
                 scan([2|S],0,1), S=[], scan([1+3],0,1).",
    );
}

#[test]
fn arithmetic_errors_are_not_logical_failures() {
    for body in ["p([X],1,2)", "p([1152921504606846975],1,2)"] {
        let (code, _) = compile_prolog(&format!(
            "p([],A,B). p([H|T],A,B) :- B>H+A, C is A+1, p(T,C,B).
             main :- {body}. main."
        ))
        .unwrap();
        let error = HeapMachine::try_new(&code).unwrap().run().unwrap_err();
        assert!(!error.is_failure(), "{error:?}");
    }
}

#[test]
fn fused_list_pair_reads_and_builds_nested_patterns() {
    run("parts(f([H|T]),H,T).
         main :- parts(X,a,[b]), X=f([a,b]), parts(X,A,B), A=a, B=[b].");
}

fn enumerate(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("enumerate.pl");
    std::fs::write(&path, source).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_lamc"))
        .arg(path)
        .arg("--execute")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn indexed_retries_merge_duplicates_and_wildcards_in_source_order() {
    let mut src = String::new();
    let mut expected = String::new();
    for i in 0..60 {
        let key = if i % 7 == 0 {
            "_".to_string()
        } else {
            (i % 9).to_string()
        };
        // Keep the third argument unindexable by computing the result in
        // the body. This forces selection on the second argument.
        src.push_str(&format!("p(a,{key},X) :- X={i}.\n"));
        if key == "_" || key == "2" {
            expected.push_str(&format!("{i}\n"));
        }
    }
    src.push_str("main :- p(a,2,Y), write(Y), nl, fail. main.");
    assert_eq!(enumerate(&src), expected);
}

#[test]
fn retained_choice_points_support_deep_nondeterminism() {
    run("descend(0,X) :- X=leaf.
         descend(N,X) :- N>0, M is N-1, descend(M,X), atom(X).
         descend(N,branch) :- N>0.
         main :- descend(2500,X), X=branch.");
}

#[test]
fn repeated_arithmetic_unifies_and_cross_call_values_survive_retries() {
    run("choose(1). choose(2).
         attempt(bad) :- X is 3*2, X is 7.
         attempt(good) :- choose(Y), U is Y+2, U is 4, V is U*U, V=16.
         main :- attempt(R), !, R=good.");
}

#[test]
fn repeated_head_variables_and_nested_identity_survive_argument_swaps() {
    run("pack(A,B,C) :- same(C,f(B,g(A),B)).
         same(T,T).
         split(f(B,g(A),B),A,B).
         main :- pack(X,Y,T),split(T,one,two),X=one,Y=two.");
}

#[test]
fn reverse_mode_indexes_preserve_order_across_bound_positions() {
    let mut src = String::new();
    for n in 0..40 {
        src.push_str(&format!("edge({n},v{}).\n", n % 10));
    }
    src.push_str("main :- edge(X,v3), edge(X,Y), write(X),write(Y),nl,fail. main.");
    assert_eq!(enumerate(&src), "3v3\n13v3\n23v3\n33v3\n");
}

#[test]
fn argument_permutations_preserve_values_and_aliases() {
    // All three inputs may feed any position, including repeated uses,
    // a cycle, or a permutation with a fixed point.
    let mut program = String::from("check(X,Y,Z,t(X,Y,Z)).\n");
    let mut calls = Vec::new();
    for i in 0..27 {
        let vars = [i % 3, i / 3 % 3, i / 9];
        let [x, y, z] = vars.map(|v| ["A", "B", "C"][v]);
        let [a, b, c] = vars.map(|v| ["a", "b", "c"][v]);
        program.push_str(&format!("p{i}(A,B,C,T) :- check({x},{y},{z},T).\n"));
        calls.push(format!("p{i}(a,b,c,t({a},{b},{c}))"));
    }
    run(&format!("{program}main :- {}.", calls.join(",")));
}

#[test]
fn list_fields_share_bindings_in_read_and_write_modes() {
    run("twice([X|X],X). pair(X,Y,[X|Y]). split([X|Y],Y,X).
         main :- twice(P,a), P=[a|a], twice([B|b],B), B=b,
                 pair(A,C,Q), split(Q,c,d), A=d, C=c,
                 pair(f(E),g(E),[f(e)|g(e)]), E=e.");
}

#[test]
fn coalesced_calls_retry_with_original_arguments() {
    let src = "source(k,[a|b]). source(k,[c|d]).
               reverse_pair([A|B],T) :- emit(B,A,T).
               emit(A,B,pair(A,B)).
               main :- source(k,X), reverse_pair(X,Y), write(Y), nl, fail. main.";
    assert_eq!(enumerate(src).replace(' ', ""), "pair(b,a)\npair(d,c)\n");
}

#[test]
fn type_guards_preserve_argument_lifetimes_and_backtracking() {
    run(
        "accept(X,Y) :- var(X), integer(Y), M is Y+2, number(M), X=f(Y,M).
         accept(X,Y) :- atom(Y), nonvar(Y), X=g(Y).
         main :- accept(A,5), A=f(5,7), accept(B,key), B=g(key).",
    );
}

#[test]
fn direct_transfers_preserve_cut_boundaries_and_nested_aliases() {
    run("outer(one). outer(two).
         forward(pair(A,B)) :- middle(B,A).
         middle(X,Y) :- compatible(X,Y).
         compatible(A,A).
         inner(T) :- forward(T), !.
         main :- outer(K), inner(pair(X,y)), X=y, K=two.");
}

#[test]
fn tail_dispatch_checks_exact_keys_and_preserves_alternatives() {
    let src = "route(X,Y) :- select_key(X,Y).
               select_key(red,a). select_key(7,b). select_key(f(X),X).
               select_key([_|_],c). select_key([_|_],c).
               main :- route(blue,_),write(wrong),fail.
               main :- route(9,_),write(wrong),fail.
               main :- route(g(z),_),write(wrong),fail.
               main :- route([z],X),write(X),fail.
               main :- route(K,Y), K=f(z),write(Y),fail. main.";
    assert_eq!(enumerate(src), "ccz");
}

#[test]
fn list_tail_builds_preserve_open_terms_and_callee_cut_scope() {
    run("choice(a). choice(b).
         pack(X,T,Y) :- accept([X|T],wrap([T|X]),Y).
         accept([K|R],wrap([R|K]),result(R,K)) :- !.
         accept(done,_,_).
         main :- choice(C), pack(A,B,P), P=result([C],key), A=key, B=[b].");
}

#[test]
fn list_field_mismatch_retries_with_original_bindings() {
    run("bridge([X|Y],[X|Z],P) :- finish(Y,Z,P).
         finish(Y,Z,p(Y,Z)).
         pick([bad|t]). pick([ok|u]).
         main :- pick(L), bridge(L,[ok|v],p(u,v)),
                 bridge(A,B,p(m,n)), A=[k|m], B=[k|n].");
}

#[test]
fn dense_atom_keys_exclude_integer_payloads_and_merge_wildcards() {
    let mut src = String::from("lookup(_,first). ");
    for i in 0..16 {
        src.push_str(&format!("lookup(k{i},key). "));
    }
    src.push_str("lookup(_,last). main :- lookup(k3,R),write(R),fail. ");
    for i in 0..32 {
        src.push_str(&format!("main :- lookup({i},key),write(wrong),fail. "));
    }
    src.push_str("main.");
    assert_eq!(enumerate(&src), "firstkeylast");
}

#[test]
fn immediate_facts_trail_partial_bindings_and_retry_duplicates() {
    let src = "row(a,1,b). row(c,2,c). row(c,2,c). row(d,3,d).
               main :- row(X,N,X),write(X),write(N),fail. main.";
    assert_eq!(enumerate(src), "c2c2d3");
}
