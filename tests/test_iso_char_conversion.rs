#![cfg(feature = "prolog")]
mod support;
use support::check;
fn file(text: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("input.pl");
    std::fs::write(&p, text).unwrap();
    (dir, p.to_str().unwrap().into())
}
#[test]
fn mappings_replace_remove_and_enumerate_without_identity_pairs() {
    check("main :- \\+current_char_conversion(_,_),char_conversion(a,b),char_conversion(a,c),char_conversion('é',z),findall(X-Y,current_char_conversion(X,Y),[a-c,'é'-z]),char_conversion(a,a),\\+current_char_conversion(a,_),current_char_conversion('é',z),write(ok),nl.","ok\n",true);
}
#[test]
fn mapping_queries_snapshot_answers_across_mutation() {
    check("main :- char_conversion(a,b),char_conversion(c,d),findall(X-Y,(current_char_conversion(X,Y),char_conversion(c,e),char_conversion(f,g)),[a-b,c-d]),current_char_conversion(c,e),current_char_conversion(f,g),write(ok),nl.","ok\n",true);
}
#[test]
fn changes_survive_failure_exceptions_and_collectors() {
    check("main :- (char_conversion(a,b),fail;true),current_char_conversion(a,b),catch((char_conversion(c,d),throw(done)),done,true),current_char_conversion(c,d),findall(X,(char_conversion(e,f),X=ok),[ok]),current_char_conversion(e,f),write(ok),nl.","ok\n",true);
}
#[test]
fn arguments_are_validated_before_mutation() {
    check("main :- catch(char_conversion(_,a),error(instantiation_error,_),true),catch(char_conversion(a,ab),error(type_error(character,ab),_),true),catch(current_char_conversion(42,_),error(type_error(character,42),_),true),catch(current_char_conversion(_,[]),error(type_error(character,[]),_),true),\\+current_char_conversion(_,_),write(ok),nl.","ok\n",true);
}
#[test]
fn reader_converts_once_but_preserves_quotes_codes_and_raw_reads() {
    let (_d, p) = file("a. a. f(a,'a',\"a\",0'a). a");
    check(&format!("main :- char_conversion(a,b),char_conversion(b,c),open('{p}',read,S),read(S,a),set_prolog_flag(char_conversion,on),read(S,b),read(S,f(b,a,[97],97)),get_char(S,' '),get_char(S,a),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn conversion_affects_layout_fullstops_comments_and_unicode_lookahead() {
    let (_d, p) = file("a!é🙂comment🙂é b!_c!_");
    check(&format!("main :- char_conversion('!','.'),char_conversion('_',' '),char_conversion('é','/'),char_conversion('🙂','*'),set_prolog_flag(char_conversion,on),open('{p}',read,S),read(S,a),read(S,b),read(S,c),close(S),write(ok),nl."),"ok\n",true);
}
#[test]
fn source_directives_change_subsequent_source_scanning() {
    check(":- char_conversion('A','a'). :- char_conversion('!','.'). :- set_prolog_flag(char_conversion,on). value(A)! main :- value(a),write('A'),nl!","A\n",true);
}
#[test]
fn disabling_flag_preserves_table_and_restores_raw_reader() {
    let (_d, p) = file("a. a.");
    check(&format!("main :- char_conversion(a,b),set_prolog_flag(char_conversion,on),open('{p}',read,S),read(S,b),set_prolog_flag(char_conversion,off),current_char_conversion(a,b),read(S,a),close(S),write(ok),nl."),"ok\n",true);
}

#[test]
fn generated_conversion_tables_match_single_pass_character_model() {
    let (_d, p) = file("abcdef. 'abcdef'.");
    let mut seed = std::env::var("LAM_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0xcc2026);
    for _ in 0..32 {
        let mut setup = String::new();
        let mut expected = String::new();
        for c in 'a'..='f' {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let to = char::from(b'a' + ((seed >> 32) % 6) as u8);
            setup.push_str(&format!("char_conversion('{c}','{to}'),"));
            expected.push(to);
        }
        check(&format!("main :- {setup}set_prolog_flag(char_conversion,on),open('{p}',read,S),read(S,'{expected}'),read(S,abcdef),close(S),write(ok),nl."),"ok\n",true);
    }
}
