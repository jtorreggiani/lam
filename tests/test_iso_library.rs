#![cfg(feature = "prolog")]
mod support;
use support::check;
#[test]
fn atom_character_and_number_relations() {
    check("main :- atom_length('hé',2),atom_codes('hé',[104,233]),atom_chars(A,[h,'é']),write(A),nl,char_code('é',233),number_codes(N,[45,49,50]),write(N),nl,number_chars(1.5,['1','.','5']).","hé\n-12\n",true);
    check(
        "main :- atom_concat(A,B,ab),write(A),write('-'),write(B),nl,fail.",
        "-ab\na-b\nab-\nfalse.\n",
        false,
    );
    check(
        "main :- sub_atom(aba,B,1,A,a),write(B),write(A),nl,fail.",
        "02\n20\nfalse.\n",
        false,
    );
}
#[test]
fn text_errors_are_structured() {
    check("main :- catch(atom_codes(_, [x]),error(type_error(integer,x),_),true),catch(char_code(_, -1),error(representation_error(character_code),_),true),catch(number_chars(_, [a]),error(syntax_error(number),_),true),write(ok),nl.","ok\n",true);
}
#[test]
fn findall_copies_answers_and_does_not_bind_outer_variables() {
    check(
        "p(1).p(2). main :- findall(X,p(X),L),var(X),write(L),nl,findall(Y,fail,[]),var(Y).",
        "[1, 2]\n",
        true,
    );
    check(
        "main :- findall(X,(true;true),[A,B]),A=ok,var(B),var(X),write(ok),nl.",
        "ok\n",
        true,
    );
    check(
        "main :- findall(pair(X,X),true,[pair(A,B)]),A=ok,B==ok,var(X),write(ok),nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch(findall(X,throw(ball(X)),_),ball(Y),(var(X),var(Y),write(ok))),nl.",
        "ok\n",
        true,
    );
}
#[test]
fn bagof_and_setof_group_free_variables_and_support_existentials() {
    check(
        "p(a,2).p(b,3).p(a,1).p(a,2). main :- bagof(Y,p(X,Y),L),write(X),write(L),nl,fail.",
        "a[2, 1, 2]\nb[3]\nfalse.\n",
        false,
    );
    check(
        "p(a,2).p(b,3).p(a,1).p(a,2). main :- setof(Y,X^p(X,Y),L),var(X),write(L),nl.",
        "[1, 2, 3]\n",
        true,
    );
    check("main :- bagof(X,fail,L).", "false.\n", false);
    check(
        "p(_,1).p(_,2). main :- bagof(Y,p(X,Y),L),var(X),write(L),nl,fail.",
        "[1, 2]\nfalse.\n",
        false,
    );
}

#[test]
fn collected_scalars_keep_aliases_and_fresh_variables_independent() {
    check("v(a). v(2). v(1.5). main :- findall(row(X,Y,Z,Z),(X=Y,v(Y)),[row(a,a,A,A),row(2,2,B,B),row(1.5,1.5,C,C)]),A=ok,var(B),var(C),var(X),var(Y),var(Z),write(ok),nl.", "ok\n", true);
    check("main :- catch(bagof(X,G,[]),error(instantiation_error,_),true),var(X),var(G),write(ok),nl.", "ok\n", true);
}

#[test]
fn cyclic_quantifier_chain_is_reported_without_looping() {
    check("main :- G=(_^G),catch(bagof(X,G,_),error(representation_error(cyclic_term),_),Caught=yes),Caught==yes,var(X),write(ok),nl.", "ok\n", true);
}
