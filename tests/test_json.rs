#![cfg(feature = "json")]
mod support;
use support::check;

#[test]
fn json_values_round_trip_with_distinct_strings_and_constants() {
    check(r#"main :- T=json([b=[1,-2,1.5,@(true),@(false),@(null)],a=json([name='λ🙂']),c=[true,null,string('[]'),[],json([])]]),json_encode(T,S),writeln(S),json_decode(S,T),atom_json_term(S,T),atom_json_term(A,T),A==S."#,
        "{\"b\":[1,-2,1.5,true,false,null],\"a\":{\"name\":\"λ🙂\"},\"c\":[\"true\",\"null\",\"[]\",[],{}]}\n",true);
}
#[test]
fn json_errors_are_catchable() {
    check("main :- catch(json_decode('{oops}',_),error(json_error(_),_),write(a)),catch(json_encode(json([a=1,a=2]),_),error(json_error(_),_),write(b)),catch(json_encode([_],_),error(instantiation_error,_),write(c)),X=f(X),catch(json_encode(X,_),error(json_error(_),_),writeln(d)).","abcd\n",true);
}
#[test]
fn json_backtracks_and_preserves_data() {
    check(
        r#"main :- findall(T,(json_decode('[1]',T);json_decode('[2]',T)),A),writeln(A),atom_json_term('{"value":"throw(oops)."}',json([value=V])),writeln(V)."#,
        "[[1], [2]]\nthrow(oops).\n",
        true,
    );
}
