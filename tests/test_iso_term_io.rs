#![cfg(feature = "prolog")]
//! Term reader/writer requirements, in direct and serialized execution.
mod support;
use support::check;
fn file(text: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("terms.pl");
    std::fs::write(&path, text).unwrap();
    (dir, path.to_str().unwrap().to_owned())
}
#[test]
fn read_terms_layout_comments_quotes_numbers_and_eof() {
    let (_dir, path) =
        file("% intro\nf('a.b',\"x.y\",0'.,0'\\x27\\,1.2e-3)./*between*/ [a,b|T]. % tail");
    check(&format!("main :- open('{path}',read,S),read(S,f('a.b',[120,46,121],46,39,0.0012)),read(S,[a,b|T]),var(T),read(S,end_of_file),catch(read(S,_),error(permission_error(input,past_end_of_stream,S),_),true),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn read_options_preserve_variable_identity_order_and_anonymous_freshness() {
    let (_dir, path) = file("f(X,Y,X,_,_,_Named). f(X).");
    check(&format!("main :- open('{path}',read,S),read_term(S,f(A,B,A,C,D,E),[variables([A,B,C,D,E]),variable_names(['X'=A,'Y'=B,'_Named'=E]),singletons(['Y'=B,'_Named'=E])]),C\\==D,read_term(S,f(F),[variable_names(['X'=F])]),A\\==F,close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn runtime_operators_and_double_quote_flags_control_reading() {
    let (_dir, path) = file("a loves b. \"abc\". \"ab\".");
    check(&format!("main :- open('{path}',read,S),op(600,xfx,loves),read(S,loves(a,b)),set_prolog_flag(double_quotes,atom),read(S,abc),set_prolog_flag(double_quotes,chars),read(S,[a,b]),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn current_stream_and_answer_collectors_share_term_reads() {
    let (_dir, path) = file("a. b. c.");
    check(&format!("main :- open('{path}',read,S),set_input(S),findall(X,((true;true),read(X)),[a,b]),read_term(c,[]),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn read_failure_consumes_term_but_invalid_options_do_not() {
    let (_dir, path) = file("a. b. c.");
    check(&format!("main :- open('{path}',read,S),catch(read_term(S,_,[bogus]),error(domain_error(read_option,bogus),_),true),catch(read_term(S,_,[_]),error(instantiation_error,_),true),(read(S,z);true),(read_term(S,_,[variables([x])]);true),read(S,c),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn syntax_errors_are_catchable_and_reader_resumes_at_next_term() {
    let (_dir, path) = file("f(,). good.");
    check(&format!("main :- open('{path}',read,S),catch(read(S,_),error(syntax_error(_),_),true),read(S,good),close(S),write(ok),nl."),"ok\n",true);
    for text in [
        "unfinished",
        "'unterminated",
        "/* unterminated",
        "f(a)",
        ".",
    ] {
        let (_dir, path) = file(text);
        check(&format!("main :- open('{path}',read,S),catch(read(S,_),error(syntax_error(_),_),write(ok)),nl,close(S)."),"ok\n",true);
    }
}
#[test]
fn eof_read_options_are_empty_and_eof_code_repeats() {
    let (_dir, path) = file(" /* comment */ % done");
    check(&format!("main :- open('{path}',read,S,[eof_action(eof_code)]),read_term(S,end_of_file,[variables([]),variable_names([]),singletons([])]),read(S,end_of_file),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn writing_options_and_numbered_variables() {
    check("main :- writeq('hello world'),nl,write_canonical([a,b]),nl,write_term('$VAR'(27),[numbervars(true)]),nl,write_term('$VAR'(27),[quoted(true)]),nl,writeq('$VAR'(0)),nl,write_canonical('$VAR'(0)),nl.","'hello world'\n'.'(a, '.'(b, []))\nB1\n'$VAR'(27)\nA\n'$VAR'(0)\n",true);
}
#[test]
fn writers_round_trip_operators_quoting_lists_numbers_and_sharing() {
    let (_dir, path) = file("");
    for writer in ["writeq", "write_canonical"] {
        check(&format!("main :- T=f('hello world',[a,X|X],-3,1.25,'-'(1),(a+b)*c,'quote\\'slash\\\\',X),open('{path}',write,W),{writer}(W,T),put_char(W,'.'),close(W),open('{path}',read,R),read(R,U),close(R),T=U,term_variables(U,[X]),write(ok),nl."),"ok\n",true);
    }
}
#[test]
fn write_options_are_validated_before_output() {
    let (_dir, path) = file("");
    check(&format!("main :- open('{path}',write,W),catch(write_term(W,a,[quoted(maybe)]),error(domain_error(write_option,quoted(maybe)),_),true),catch(write_term(W,a,[bogus(true)]),error(domain_error(write_option,bogus(true)),_),true),catch(write_term(W,a,[_]),error(instantiation_error,_),true),close(W),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(path).unwrap(), b"");
}
#[test]
fn term_io_enforces_stream_direction_and_text_type() {
    let (_dir, path) = file("a.");
    check(&format!("main :- open('{path}',read,S,[type(binary)]),catch(read(S,_),error(permission_error(input,binary_stream,S),_),true),catch(writeq(S,a),error(permission_error(output,stream,S),_),true),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn cyclic_output_fails_before_writing() {
    let (_dir, path) = file("");
    check(&format!("main :- X=f(X),open('{path}',write,W),catch(write_term(W,X,[]),error(representation_error(cyclic_term),_),true),close(W),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(path).unwrap(), b"");
}

#[test]
fn generated_ground_terms_round_trip_with_and_without_operator_notation() {
    fn term(seed: &mut u64, depth: usize) -> String {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let n = *seed >> 32;
        if depth == 0 || n % 3 == 0 {
            return [
                "a",
                "'hello world'",
                "'+'",
                "','",
                "[]",
                "!",
                "-42",
                "0.125",
                "'a.b'",
                "'quote\\'slash\\\\'",
                "'é🙂'",
            ][n as usize % 11]
                .into();
        }
        let f = ["f", "'+'", "'-'", "'*'", "';'", "','", "'.'", "'->'", "'^'"][n as usize % 9];
        let a = term(seed, depth - 1);
        if n % 7 == 0 {
            format!("'-'({a})")
        } else {
            format!("{f}({a},{})", term(seed, depth - 1))
        }
    }
    let seed = std::env::var("LAM_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0x7e12_2026);
    let cases = std::env::var("LAM_TERM_CASES")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(128);
    let mut state = seed;
    let (_dir, path) = file("");
    for batch in 0..cases.div_ceil(16) {
        let terms = (batch * 16..((batch + 1) * 16).min(cases))
            .map(|_| term(&mut state, 4))
            .collect::<Vec<_>>()
            .join(",");
        let source=format!("main :- test([{terms}]),write(ok),nl. test([]). test([T|Ts]) :- roundtrip(T,writeq),roundtrip(T,write_canonical),test(Ts). roundtrip(T,Mode) :- open('{path}',write,W),call(Mode,W,T),put_char(W,'.'),close(W),open('{path}',read,R),read(R,U),close(R),T==U.");
        eprintln!("term roundtrip seed={seed}, batch={batch}");
        check(&source, "ok\n", true);
    }
}

#[test]
fn runtime_operator_fixities_and_shared_variables_round_trip() {
    let (_dir, path) = file("");
    check(&format!("main :- op(600,yfx,joins),op(300,fy,pre),op(200,yf,post),T=joins(pre(post(A)),joins(B,A)),open('{path}',write,W),write_term(W,T,[quoted(true)]),put_char(W,'.'),close(W),open('{path}',read,R),read(R,joins(pre(post(C)),joins(D,E))),close(R),C==E,C\\==D,var(A),var(B),write(ok),nl."),"ok\n",true);
}

#[test]
fn failed_read_option_unification_rolls_back_bindings_but_not_input() {
    let (_dir, path) = file("f(X). next.");
    check(&format!("main :- open('{path}',read,S),(read_term(S,T,[variables([X]),variable_names([wrong])])->fail;true),var(T),var(X),read(S,next),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn read_quoted_delimiters_numeric_escapes_and_character_constants() {
    let (_dir, path) = file(r#"f('a''b','\x2e\','\056\',0''',0'%,0'/,0'\n). next."#);
    check(&format!("main :- open('{path}',read,S),read(S,f('a\\'b','.','.',39,37,47,10)),read(S,next),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn explicit_default_write_options_and_current_stream() {
    let (_dir, path) = file("");
    check(&format!("main :- open('{path}',write,W,[alias(destination)]),set_output(destination),write_term('hello world',[quoted(false),ignore_ops(false),numbervars(false)]),nl,write_term(destination,[a],[quoted(true),ignore_ops(true)]),close(W),write(ok),nl."),"ok\n",true);
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "hello world\n'.'(a, [])"
    );
}

#[test]
fn quoted_empty_list_functor_is_distinct_from_list_syntax() {
    let (_dir, path) = file("");
    check(&format!("main :- T='[]'(a),open('{path}',write,W),write_canonical(W,T),put_char(W,'.'),close(W),open('{path}',read,R),read(R,U),close(R),T==U,write(ok),nl."),"ok\n",true);
}

#[test]
fn write_uses_standard_defaults_and_current_operators() {
    check("main :- write((a+b)*c),nl,write('$VAR'(27)),nl,write_term('$VAR'(27),[numbervars(true)]),nl,op(600,xfx,joins),write(joins(a,b)),nl,write(a-b),nl.","(a + b) * c\nB1\nB1\na joins b\na-b\n",true);
}
#[test]
fn write_one_and_two_share_cycle_checks_and_stream_routing() {
    let (_d, p) = file("");
    check(&format!("main :- open('{p}',write,W),write(W,'$VAR'(0)),set_output(W),write('$VAR'(1)),X=f(X),catch(write(X),error(representation_error(cyclic_term),_),true),catch(write(W,X),error(representation_error(cyclic_term),_),true),close(W),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read_to_string(p).unwrap(), "AB");
}

#[test]
fn heap_and_reference_share_standard_write_semantics() {
    use lam::{prolog::compiler::compile_prolog};
    let source = "main :- write((a+b)*c),nl,write('$VAR'(27)),nl,write([a-b,'-'(1)]),nl.";
    let (code, _) = compile_prolog(source).unwrap();
    assert!(lam::machine::Program::load(code.clone()).is_lowered());
    let expected = "(a + b) * c\nB1\n[a-b, - (1)]\n";
    check(source, expected, true);
    check(
        "main :- call(write((a+b)*c)),nl,call(write('$VAR'(27))),nl,call(write([a-b,'-'(1)])),nl.",
        expected,
        true,
    );
}

#[test]
fn heap_writer_handles_long_flat_lists_without_nesting_limit() {
    use lam::{prolog::compiler::compile_prolog};
    let items = (0..300).map(|n| n.to_string()).collect::<Vec<_>>();
    let source = format!("main :- write([{}]),nl.", items.join(","));
    let (code, _) = compile_prolog(&source).unwrap();
    assert!(lam::machine::Program::load(code.clone()).is_lowered());
    check(&source, &format!("[{}]\n", items.join(", ")), true);
}

#[test]
fn numeric_representation_errors_consume_the_term_and_allow_recovery() {
    for text in ["9.9e999", "0.1e-999", "1152921504606846976", "-1152921504606846977", "0xffffffffffffffffffff"] {
        for reader in ["read(S,_)", "read_term(S,_,[])"] {
            let (_dir, path) = file(&format!("f({text}). good."));
            check(&format!("main :- open('{path}',read,S),catch({reader},error(representation_error(number),_),C=yes),C==yes,read(S,good),close(S),write(ok),nl."), "ok\n", true);
        }
    }
}

#[test]
fn read_metadata_uses_nested_source_order_and_original_occurrences() {
    let (_dir, path) = file("f(Z,[A,Z|Tail],{B},_,_Named,_Named,_).");
    check(&format!("main :- open('{path}',read,S),read_term(S,T,[variables(Vs),variable_names(Ns),singletons(Ss)]),close(S),T=f(Z,[A,Z|Tail],{{B}},U,N,N,V),Vs==[Z,A,Tail,B,U,N,V],Ns==['Z'=Z,'A'=A,'Tail'=Tail,'B'=B,'_Named'=N],Ss==['A'=A,'Tail'=Tail,'B'=B],U\\==V,U\\==N,V\\==N,write(ok),nl."), "ok\n", true);
}

#[test]
fn read_metadata_preserves_source_variables_after_output_aliasing() {
    let (_dir, path) = file("f(X,Y,X). f(X,Y).");
    check(&format!("main :- open('{path}',read,S),read_term(S,f(A,A,A),[variables(Vs),variable_names(Ns),singletons(Ss)]),Vs==[A,A],Ns==['X'=A,'Y'=A],Ss==['Y'=A],read_term(S,f(a,b),[variables([a,b]),variable_names(['X'=a,'Y'=b]),singletons(['X'=a,'Y'=b])]),close(S),write(ok),nl."), "ok\n", true);
}

#[test]
fn read_option_output_unification_is_independent_of_option_order() {
    for options in [
        "variables([a,b]),variable_names(Ns),singletons(Ss)",
        "variables([a,b]),singletons(Ss),variable_names(Ns)",
        "variable_names(Ns),variables([a,b]),singletons(Ss)",
        "variable_names(Ns),singletons(Ss),variables([a,b])",
        "singletons(Ss),variables([a,b]),variable_names(Ns)",
        "singletons(Ss),variable_names(Ns),variables([a,b])",
    ] {
        let (_dir, path) = file("f(X,Y,X).");
        check(&format!("main :- open('{path}',read,S),read_term(S,T,[{options}]),close(S),T==f(a,b,a),Ns==['X'=a,'Y'=b],Ss==['Y'=b],write(ok),nl."), "ok\n", true);
    }
}

#[test]
fn wg17_read_variable_names_follow_first_occurrence_not_alphabetical_order() {
    // Adapted WG17 variable_names cases 32/29 (retrieved 2026-12-01).
    // https://www.complang.tuwien.ac.at/ulrich/iso-prolog/variable_names
    let (_dir, path) = file("B+C+A+B+C+A.");
    check(&format!("main :- open('{path}',read,S),read_term(S,T,[variable_names(Ns)]),close(S),Ns=[_=1,_=2,_=3],Ns==['B'=1,'C'=2,'A'=3],T==1+2+3+1+2+3,write(ok),nl."), "ok\n", true);
}
