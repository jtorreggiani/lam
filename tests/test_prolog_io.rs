#![cfg(feature = "prolog")]
mod support;
use support::check;

#[test]
fn format_text_numbers_and_directives() {
    check("main :- format('~a ~s ~s ~d ~D ~2d ~16R ~2f ~3c ~~ ~w ~q~n',[hello,[97,98],[x,y],-5,12345,123,255,1.5,65,p(a),'two words']), writeln(done).",
    "hello ab xy -5 12,345 1.23 FF 1.50 AAA ~ p(a) 'two words'\ndone\n",true);
    check(
        "main :- format(\"~*s~n\",[2,abc]),format('~w',ok),format('~n',[]).",
        "ab\nok\n",
        true,
    );
}

#[test]
fn capture_and_invalid_format() {
    check("main :- format(atom(A),'~w/~d',[abc,2]),writeln(A),format(codes(C,[33]),'~c',[65]),writeln(C),format(chars([a,b]),'ab',[]),format(string(s),'~s',[[115]]).","abc/2\n[65, 33]\n",true);
    check("main :- catch(format('no output ~w',[]),error(format(_),_),writeln(missing)),catch(format('~d',[a]),error(type_error(integer,a),_),writeln(integer)),catch(format('~z',[]),error(format(_),_),writeln(bad)).","missing\ninteger\nbad\n",true);
}

#[test]
fn lines_share_the_stream_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lines");
    std::fs::write(&path, "é🙂\r\n\nxyz").unwrap();
    check(&format!("main :- open('{}',read,S,[alias(src)]),peek_char(S,'é'),read_line_to_codes(src,C),writeln(C),read_line_to_string(S,''),read_line_to_string(S,xyz),read_line_to_codes(S,end_of_file),close(S).",path.display()),"[233, 128578]\n",true);
}

#[test]
fn read_whole_file_and_write_streams() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    check(&format!("main :- F='{}',setup_call_cleanup(open(F,write,S),(format(S,'~w',[a]),writeln(S,'é')),close(S)),read_file_to_codes(F,A,[encoding(utf8),tail([42])]),writeln(A),read_file_to_codes(F,B,[type(binary)]),writeln(B).",path.display()),"[97, 233, 10, 42]\n[97, 195, 169, 10]\n",true);
}

#[test]
fn file_closes_even_on_error_or_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("binary");
    std::fs::write(&path, [255]).unwrap();
    check(&format!("main :- F='{}',catch(read_file_to_codes(F,_,[alias(tmp)]),error(representation_error(character),_),true),(read_file_to_codes(F,[],[alias(tmp),encoding(octet)]) -> fail ; true),read_file_to_codes(F,[255],[alias(tmp),type(binary)]).",path.display()),"",true);
}

#[test]
fn deterministic_and_failed_setup() {
    check(
        "main :- setup_call_cleanup((X=a;X=b),Y=X,(Z=Y,write(Z))),writeln(Z).",
        "aa\n",
        true,
    );
    check(
        "main :- (setup_call_cleanup(fail,write(no),write(no));writeln(ok)).",
        "ok\n",
        true,
    );
    check(
        "main :- (setup_call_cleanup(true,fail,write(clean));writeln(failed)).",
        "cleanfailed\n",
        true,
    );
    check(
        "main :- setup_call_cleanup(true,true,fail),writeln(ok).",
        "ok\n",
        true,
    );
}

#[test]
fn cleanup_on_last_solution_exhaustion_and_cut() {
    check("main :- findall(X,(setup_call_cleanup(write(s),(X=a;X=b),write(c)),write(X)),L),writeln(L).","sacb[a, b]\n",true);
    check(
        "main :- once(setup_call_cleanup(write(s),(X=a;X=b),write(c))),writeln(X).",
        "sca\n",
        true,
    );
    check(
        "main :- setup_call_cleanup(write(s),(X=a;X=b),write(c)),write(X),!,writeln(done).",
        "sacdone\n",
        true,
    );
    check(
        "main :- findall(X,setup_call_cleanup(write(s),(X=a;fail),write(c)),L),writeln(L).",
        "sc[a]\n",
        true,
    );
}

#[test]
fn cleanup_on_exception_and_nested_scopes() {
    check("main :- catch(setup_call_cleanup(X=setup,(Y=goal,throw(oops)),(var(Y),write(X))),oops,writeln(caught)).","setupcaught\n",true);
    check(
        "main :- catch(setup_call_cleanup(true,true,throw(clean)),E,writeln(E)).",
        "clean\n",
        true,
    );
    check(
        "main :- catch(setup_call_cleanup(true,throw(original),throw(clean)),E,writeln(E)).",
        "original\n",
        true,
    );
    check("main :- once(setup_call_cleanup(true,setup_call_cleanup(true,(true;true),write(inner)),write(outer))),nl.","innerouter\n",true);
}

#[test]
fn nested_search_preserves_thrown_bindings() {
    check("main :- catch(findall(X,setup_call_cleanup(true,(X=value,throw(ball(X))),true),_),E,writeln(E)).","ball(value)\n",true);
    check("main :- catch(setup_call_cleanup(true,write(no),_),error(instantiation_error,_),writeln(ok)).","ok\n",true);
    check("main :- catch(setup_call_cleanup(true,write(no),1),error(type_error(callable,1),_),writeln(ok)).","ok\n",true);
    check("main :- catch(setup_call_cleanup(true,_,write(clean)),error(instantiation_error,_),writeln(ok)).","cleanok\n",true);
}

#[test]
fn cleanup_when_abandoning_remaining_answers() {
    check(
        "main :- setup_call_cleanup(true,(write(first);write(second)),writeln(closed)).",
        "firstclosed\n",
        true,
    );
    check(
        "main :- catch((setup_call_cleanup(true,(true;fail),throw(finished)),fail),E,writeln(E)).",
        "finished\n",
        true,
    );
    check(
        "main :- (setup_call_cleanup(X=a,(Y=b;Y=c),Z=done),!,X=a,Y=b,Z=done,writeln(ok)).",
        "ok\n",
        true,
    );
}

#[test]
fn file_reads_can_span_many_list_segments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("text");
    std::fs::write(&path, "a".repeat(32768)).unwrap();
    check(&format!("main :- read_file_to_codes('{}',C,[]),atom_codes(A,C),atom_length(A,32768),writeln(ok).",path.display()),"ok\n",true);
}

#[test]
fn format_tabulation_options_and_arithmetic() {
    check("main :- write(a),format('~t~5|b~t~4+c~N~N~W ~d ~2f~n',['two words',[quoted(true)],1+2,5/2]).","a    b   c\n'two words' 3 2.50\n",true);
}

#[test]
fn byte_lines_and_implicit_output_selection() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bytes");
    let output = dir.path().join("out");
    std::fs::write(&input, [255, 13, 10]).unwrap();
    check(&format!("main :- setup_call_cleanup(open('{}',read,S,[type(binary)]),read_line_to_codes(S,[255]),close(S)),setup_call_cleanup(open('{}',write,O),(set_output(O),format('~a',[hello]),writeln('!')),close(O)),writeln(ok).",input.display(),output.display()),"ok\n",true);
    assert_eq!(std::fs::read_to_string(output).unwrap(), "hello!\n");
}

#[test]
fn piped_utf8_and_eof() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pipe.pl");
    std::fs::write(&path,"main :- read_line_to_string(user_input,S),format('hello ~s~n',[S]),read_line_to_codes(user_input,end_of_file),writeln(user_error,finished).").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_lamc"))
        .arg(path)
        .arg("--execute")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all("世界".as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, "hello 世界\n".as_bytes());
    assert_eq!(output.stderr, b"finished\n");
}

#[test]
fn suspended_query_runs_cleanup_when_dropped() {
    use lam::{machine::Program, prolog::compiler::compile_prolog};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cleanup");
    let source = format!(
        "main :- setup_call_cleanup(open('{}',append,F),(true;true),(writeln(F,closed),close(F))).",
        path.display()
    );
    let (code, _) = compile_prolog(&source).unwrap();
    let mut answers = Program::load(code).answers(0);
    assert!(answers.next().unwrap().is_ok());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    drop(answers);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "closed\n");
}
