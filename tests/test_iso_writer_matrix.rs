#![cfg(feature = "prolog")]
//! Generated structural checks across every standard operator fixity.
//! Reader/writer agreement is regression evidence, not independent certification.
mod support;
use support::check;

#[test]
fn all_fixities_preserve_nested_terms_in_four_contexts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("term.pl");
    for fixity in ["fx", "fy", "xf", "yf", "xfx", "xfy", "yfx"] {
        let unary = fixity.len() == 2;
        for operand in ["a", "-1", "1.5", "'+'", "low(a,b)", "high(a,b)", "{a,b}"] {
            let term = if unary {
                format!("custom({operand})")
            } else {
                format!("custom({operand},{operand})")
            };
            for wrapped in [
                term.clone(),
                format!("f({term})"),
                format!("[{term}]"),
                format!("[head|{term}]"),
            ] {
                check(&format!("main :- op(500,{fixity},custom),op(300,xfy,low),op(700,yfx,high),T={wrapped},open('{}',write,W),write_term(W,T,[quoted(true)]),put_char(W,'.'),close(W),open('{}',read,R),read(R,U),close(R),T==U,write(ok),nl.",path.display(),path.display()), "ok\n", true);
            }
        }
    }
}
