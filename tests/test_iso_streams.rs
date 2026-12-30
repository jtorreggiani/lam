#![cfg(feature = "prolog")]
//! Requirement-focused stream tests run both .pl and serialized .lam paths.
mod support;
use support::check;
fn file(content: &[u8]) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.txt");
    std::fs::write(&path, content).unwrap();
    (dir, path.to_str().unwrap().to_owned())
}
#[test]
fn standard_streams_and_properties_do_not_consume_input() {
    check("main :- current_input(I),current_output(O),stream_property(I,alias(user_input)),stream_property(O,alias(user_output)),findall(S,stream_property(S,input),[I]),stream_property(_,P),write(P),nl,!.","input\n",true);
}
#[test]
fn open_alias_current_selection_and_close_reset() {
    let (_dir, path) = file(b"a");
    check(&format!("main :- current_input(I),current_output(O),open('{path}',read,S,[alias(sample)]),set_input(sample),current_input(S),get_char(a),close(sample),current_input(I),current_output(O),catch(get_char(S,_),error(existence_error(stream,S),_),write(ok)),nl."),"ok\n",true);
}
#[test]
fn utf8_peeking_positions_and_eof_states() {
    let (_dir, path) = file("é🙂".as_bytes());
    check(&format!("main :- open('{path}',read,S,[reposition(true)]),stream_property(S,position(P)),peek_char(S,'é'),peek_code(S,233),get_char(S,'é'),get_code(S,128578),stream_property(S,end_of_stream(at)),peek_char(S,end_of_file),stream_property(S,end_of_stream(at)),get_char(S,end_of_file),stream_property(S,end_of_stream(past)),catch(get_code(S,_),error(permission_error(input,past_end_of_stream,S),_),true),set_stream_position(S,P),get_char(S,'é'),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn eof_code_and_reset_options_allow_repeated_eof_reads() {
    let (_dir, path) = file(b"");
    for action in ["eof_code", "reset"] {
        check(&format!("main :- open('{path}',read,S,[eof_action({action})]),at_end_of_stream(S),get_code(S,-1),get_code(S,-1),close(S),write(ok),nl."),"ok\n",true);
    }
}
#[test]
fn write_append_flush_and_current_output_routing() {
    let (_dir, path) = file(b"old");
    check(&format!("main :- current_output(O),open('{path}',write,S,[alias(dest)]),set_output(dest),write('hé'),nl,put_code(33),flush_output,close(S),current_output(O),open('{path}',append,A),put_char(A,'?'),nl(A),close(A),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(&path).unwrap(), "hé\n!?\n".as_bytes());
}
#[test]
fn binary_bytes_and_mode_permissions() {
    let (_dir, path) = file(&[0, 127, 255]);
    check(&format!("main :- open('{path}',read,S,[type(binary)]),peek_byte(S,0),get_byte(S,0),get_byte(S,127),get_byte(S,255),get_byte(S,-1),catch(get_char(S,_),error(permission_error(input,binary_stream,S),_),true),close(S),write(ok),nl."),"ok\n",true);
    check(&format!("main :- open('{path}',write,W,[type(binary)]),put_byte(W,255),put_byte(W,0),close(W),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(&path).unwrap(), [255, 0]);
}
#[test]
fn input_consumption_survives_failed_unification_and_backtracking() {
    let (_dir, path) = file(b"abc");
    check(&format!("main :- open('{path}',read,S),(get_char(S,z);true),get_char(S,b),(get_char(S,c),fail;true),get_char(S,end_of_file),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn all_solutions_share_stream_positions_and_selection() {
    let (_dir, path) = file(b"abc");
    check(&format!("main :- open('{path}',read,S),findall(C,(true;true),[_,_]),findall(C,((true;true),get_char(S,C)),L),write(L),nl,get_char(S,c),findall(X,(set_input(S),X=ok),[ok]),current_input(S),close(S)."),"[a, b]\n",true);
}
#[test]
fn invalid_open_arguments_do_not_truncate_or_replace_aliases() {
    let (_dir, path) = file(b"preserve");
    check(&format!("main :- catch(open('{path}',write,bound),error(uninstantiation_error(bound),_),true),catch(open('{path}',write,_,[type(bogus)]),error(domain_error(stream_option,type(bogus)),_),true),catch(open('{path}',write,_,[alias(user_output)]),error(permission_error(open,source_sink,alias(user_output)),_),true),catch(open('{path}',write,_,[_]),error(instantiation_error,_),true),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(&path).unwrap(), b"preserve");
}
#[test]
fn invalid_units_do_not_consume_or_write_data() {
    let (_dir, path) = file(b"a");
    check(&format!("main :- open('{path}',read,S),catch(get_char(S,ab),error(type_error(in_character,ab),_),true),catch(get_code(S,-2),error(representation_error(in_character_code),_),true),get_char(S,a),close(S),write(ok),nl."),"ok\n",true);
    check(&format!("main :- open('{path}',write,W,[type(binary)]),catch(put_byte(W,256),error(type_error(byte,256),_),true),close(W),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(&path).unwrap(), b"");
}
#[test]
fn permission_missing_stream_and_nonseekable_errors() {
    let (_dir, path) = file(b"a");
    check(&format!("main :- open('{path}',read,S),catch(put_char(S,a),error(permission_error(output,stream,S),_),true),catch(get_byte(S,_),error(permission_error(input,text_stream,S),_),true),catch(set_output(S),error(permission_error(output,stream,S),_),true),close(S),catch(close(no_such_alias),error(existence_error(stream,no_such_alias),_),true),catch(get_char(42,_),error(domain_error(stream_or_alias,42),_),true),write(ok),nl."),"ok\n",true);
}
#[test]
fn malformed_utf8_is_a_catchable_representation_error() {
    for bytes in [&[0xff][..], &[0xc3][..], &[0xed, 0xa0, 0x80][..]] {
        let (_dir, path) = file(bytes);
        check(&format!("main :- open('{path}',read,S),catch(get_char(S,_),error(representation_error(character),_),true),close(S),write(ok),nl."),"ok\n",true);
    }
}

#[test]
fn close_releases_alias_and_all_solutions_share_output_changes() {
    let (_dir, path) = file(b"");
    check(&format!("main :- open('{path}',write,S,[alias(saved)]),findall(X,(set_output(S),write(a),X=ok),[ok]),current_output(S),close(S),open('{path}',append,T,[alias(saved)]),write(T,b),close(T,[force(true)]),write(ok),nl."),"ok\n",true);
    assert_eq!(std::fs::read(&path).unwrap(), b"ab");
}
#[test]
fn snapshots_reject_other_streams_and_closed_handles() {
    let (_dir, path) = file(b"abc");
    check(&format!("main :- open('{path}',read,A,[reposition(true)]),open('{path}',read,B,[reposition(true)]),stream_property(A,position(P)),catch(set_stream_position(B,P),error(domain_error(stream_position,P),_),true),close(A),catch(set_stream_position(A,P),error(existence_error(stream,A),_),true),close(B),write(ok),nl."),"ok\n",true);
}
#[test]
fn eof_reset_observes_data_appended_after_end() {
    let (_dir, path) = file(b"");
    // Reset the fixture inside each execution path.
    check(&format!("main :- open('{path}',write,Z),close(Z),open('{path}',read,S,[eof_action(reset)]),get_char(S,end_of_file),open('{path}',append,W),put_char(W,a),close(W),get_char(S,a),close(S),write(ok),nl."),"ok\n",true);
}

#[test]
fn property_types_stable_positions_and_close_validation() {
    let (_dir, path) = file(b"a");
    check(&format!("main :- open('{path}',read,S,[reposition(true)]),stream_property(S,position(P)),stream_property(S,position(P)),catch(stream_property(S,mode(42)),error(type_error(atom,42),_),true),catch(close(S,[force(bogus)]),error(domain_error(close_option,force(bogus)),_),true),get_char(S,a),set_stream_position(S,P),get_char(S,a),close(S),write(ok),nl."),"ok\n",true);
}

/// Compare generated operation sequences with a byte-array cursor model. The
/// oracle has no VM bindings, streams, lookahead buffer or filesystem seeking.
#[test]
fn generated_stream_sequences_match_cursor_model() {
    let initial_seed = std::env::var("LAM_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0x51ea_2026);
    let cases = std::env::var("LAM_STREAM_CASES")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(16);
    let mut seed = initial_seed;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        seed >> 32
    };
    for case in 0..cases {
        let bytes: Vec<u8> = (0..(next() % 16)).map(|_| next() as u8).collect();
        let (_dir, path) = file(&bytes);
        let mut source = format!("main :- open('{path}',read,S,[type(binary),reposition(true),eof_action(eof_code)]),stream_property(S,position(P0))");
        let mut cursor = 0;
        let mut past = false;
        let mut saved = vec![0];
        for _ in 0..128 {
            let expected = bytes.get(cursor).map_or(-1, |b| i32::from(*b));
            match next() % 7 {
                0 | 1 => {
                    source.push_str(&format!(",get_byte(S,{expected})"));
                    if cursor == bytes.len() {
                        past = true;
                    } else {
                        cursor += 1;
                    }
                }
                2 => source.push_str(&format!(",peek_byte(S,{expected})")),
                3 => {
                    source.push_str(&format!(",stream_property(S,position(P{}))", saved.len()));
                    saved.push(cursor);
                }
                4 => {
                    let index = next() as usize % saved.len();
                    source.push_str(&format!(",set_stream_position(S,P{index})"));
                    cursor = saved[index];
                    past = false;
                }
                5 => {
                    let state = if past {
                        "past"
                    } else if cursor == bytes.len() {
                        "at"
                    } else {
                        "not"
                    };
                    source.push_str(&format!(",stream_property(S,end_of_stream({state}))"));
                    source.push_str(if cursor == bytes.len() {
                        ",at_end_of_stream(S)"
                    } else {
                        ",\\+ at_end_of_stream(S)"
                    });
                }
                _ => {
                    // Deliberate unification failure still consumes one unit.
                    let wrong = if expected == 0 { 1 } else { 0 };
                    source.push_str(&format!(",(get_byte(S,{wrong});true)"));
                    if cursor == bytes.len() {
                        past = true;
                    } else {
                        cursor += 1;
                    }
                }
            }
        }
        source.push_str(",close(S),write(ok),nl.");
        eprintln!("stream model seed={initial_seed}, case={case}");
        check(&source, "ok\n", true);
    }
}

#[test]
fn buffered_unicode_boundary_and_seek_after_read_ahead() {
    let mut bytes = vec![b'a'; 8191];
    bytes.extend_from_slice("🙂z".as_bytes());
    let (_dir, path) = file(&bytes);
    check(&format!("skip(_,0). skip(S,N) :- N>0,get_char(S,a),M is N-1,skip(S,M). main :- open('{path}',read,S,[reposition(true)]),get_char(S,a),stream_property(S,position(Start)),skip(S,8190),stream_property(S,position(P)),peek_char(S,'🙂'),get_char(S,'🙂'),get_char(S,z),get_char(S,end_of_file),set_stream_position(S,P),get_char(S,'🙂'),set_stream_position(S,Start),skip(S,8190),get_char(S,'🙂'),get_char(S,z),close(S),write(ok),nl."), "ok\n", true);
}

#[test]
fn buffered_binary_boundary_and_eof_reset_after_append() {
    let (_dir, path) = file(b"");
    check(&format!("put(_,0). put(S,N) :- N>0,put_byte(S,255),M is N-1,put(S,M). take(_,0). take(S,N) :- N>0,get_byte(S,255),M is N-1,take(S,M). main :- open('{path}',write,W,[type(binary)]),put(W,16385),close(W),open('{path}',read,S,[type(binary),eof_action(reset)]),take(S,16385),get_byte(S,-1),open('{path}',append,A,[type(binary)]),put_byte(A,0),close(A),get_byte(S,0),get_byte(S,-1),close(S),write(ok),nl."), "ok\n", true);
}
