#![cfg(feature = "prolog")]
mod support;
use support::check;
#[test]
fn declared_operators_obey_fixity_priority_and_associativity() {
    check(":- op(600,xfy,joins). main :- T=a joins b joins c,T=joins(a,joins(b,c)),current_op(600,xfy,joins),write(ok),nl.","ok\n",true);
    check(":- op(600,yfx,joins). :- op(300,fy,pre). :- op(200,yf,post). main :- T=pre a post joins b joins c,T=joins(joins(pre(post(a)),b),c),write(ok),nl.","ok\n",true);
    check(
        "main :- X is -2^2,Y is 2**3,Z is (3 << 4) \\/ 1,write(X),nl,write(Y),nl,write(Z),nl.",
        "-4\n8.0\n49\n",
        true,
    );
}
#[test]
fn numeric_notations_quotes_and_character_codes() {
    check(
        r#"main :- X is 0xff+0o10+0b11+0'a,write(X),nl,atom_codes('a\n\x62\',[97,10,98]),atom_codes('it''s',[105,116,39,115]),write("ab"),nl."#,
        "363\n[97, 98]\n",
        true,
    );
    check(
        r#":- set_prolog_flag(double_quotes,chars). main :- "ab"=[a,b],write(ok),nl."#,
        "ok\n",
        true,
    );
    check(
        r#":- set_prolog_flag(double_quotes,atom). main :- "a.%b"='a.%b',write(ok),nl."#,
        "ok\n",
        true,
    );
    check(
        r#"'hello world'('a"b'). main :- 'hello world'(X),write(X),nl."#,
        "a\"b\n",
        true,
    );
}
#[test]
fn processor_flags_and_initialization() {
    check("main :- current_prolog_flag(bounded,true),current_prolog_flag(max_arity,65535),set_prolog_flag(unknown,fail),\\+missing,write(ok),nl.","ok\n",true);
    check("main :- catch(set_prolog_flag(bounded,false),error(permission_error(modify,flag,bounded),_),true),catch(op(1300,xfx,bad),error(domain_error(operator_priority,1300),_),true),write(ok),nl.","ok\n",true);
    check(":- initialization(assertz(p(a))). :- dynamic p/1. :- initialization(X=1). :- initialization(X=2). main :- p(a),write(ok),nl.","ok\n",true);
}

#[test]
fn curly_bracket_terms_and_atom() {
    check("main :- {}='{}',{a}='{}'(a),{a,b}='{}'((a,b)),{{a}}='{}'('{}'(a)),write_canonical({a}),nl.","'{}'(a)\n",true);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("braces.pl");
    std::fs::write(&path, "{}. {a,b}. {{x}}.").unwrap();
    check(&format!("main :- open('{}',read,S),read(S,'{{}}'),read(S,'{{}}'((a,b))),read(S,'{{}}'('{{}}'(x))),close(S),write(ok),nl.",path.display()),"ok\n",true);
}
