//! Generate llama.cpp syntax constraints from the same unoptimized Pest
//! productions as the compiler. This is a development tool, not a runtime
//! dependency. Keep PEG-specific constructs out of the portable subset.
use pest_meta::{ast::Expr, parser, validator};
use std::fmt::Write;

const SOURCE: &str = include_str!("../grammar/english.pest");

fn expression(expr: &Expr) -> String {
    use Expr::*;
    match expr {
        Str(text) if text.is_ascii() => format!("{text:?}"),
        Insens(text) if text.chars().all(|c| c.is_ascii_alphabetic()) => text
            .chars()
            .map(|c| format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase()))
            .collect::<Vec<_>>()
            .join(" "),
        Ident(id) => match id.as_str() {
            "ASCII_ALPHA_UPPER" => "[A-Z]".into(),
            "ASCII_ALPHA_LOWER" => "[a-z]".into(),
            "ASCII_ALPHANUMERIC" => "[a-zA-Z0-9]".into(),
            "ASCII_DIGIT" => "[0-9]".into(),
            "WHITE_SPACE" => {
                r"[\x09-\x0d\x20\x85\xa0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]".into()
            }
            _ if id.starts_with(|c: char| c.is_ascii_lowercase()) => id.replace('_', "-"),
            _ => panic!("unsupported built-in {id}"),
        },
        // Pest spells a negated character class as !("a" | "b") ~ ANY.
        Seq(a, b) if matches!(&**b, Ident(s) if s == "ANY") => {
            let NegPred(chars) = &**a else { panic!("unsupported Pest expression {expr:?}") };
            let mut class = String::from("[^");
            for part in chars.iter_top_down() {
                match part {
                    Choice(_, _) => (),
                    Str(s) if s.len() == 1 => class.push_str(&s.escape_default().to_string()),
                    _ => panic!("unsupported character exclusion {part:?}"),
                }
            }
            class.push(']');
            class
        }
        // A property component is a lowercase-starting word except for
        // the separator "of". Encode that exact lexical exclusion in GBNF.
        Seq(a, b) if matches!(&**b, Ident(s) if s == "word")
            && matches!(&**a, NegPred(x) if matches!(&**x, Seq(prefix, gap)
                if matches!(&**prefix, Insens(s) if s == "of") && matches!(&**gap, Ident(s) if s == "gap"))) =>
            r#"([a-np-z] [a-zA-Z0-9_]* | "o" ([fF] [a-zA-Z0-9_]+ | [a-eg-zA-EG-Z0-9_] [a-zA-Z0-9_]*)?)"#.into(),
        Seq(a, b) => format!("{} {}", expression(a), expression(b)),
        Choice(_, _) => {
            fn alternatives(expr: &Expr, out: &mut Vec<String>) {
                if let Choice(a, b) = expr {
                    alternatives(a, out);
                    alternatives(b, out);
                } else {
                    out.push(expression(expr));
                }
            }
            let mut items = Vec::new();
            alternatives(expr, &mut items);
            format!("({})", items.join(" | "))
        }
        Opt(x) => format!("({})?", expression(x)),
        Rep(x) => format!("({})*", expression(x)),
        RepOnce(x) => format!("({})+", expression(x)),
        _ => panic!("unsupported Pest expression {expr:?}"),
    }
}

fn generate(source: &str) -> String {
    let pairs = parser::parse(parser::Rule::grammar_rules, source).unwrap();
    validator::validate_pairs(pairs.clone()).unwrap();
    let rules = parser::consume_rules(pairs).unwrap();
    let mut output = String::from("# Generated from grammar/english.pest by export_gbnf. Run lamc --check before execution.\n");
    for rule in rules {
        assert!(
            !matches!(rule.name.as_str(), "WHITESPACE" | "COMMENT"),
            "spacing must remain explicit"
        );
        writeln!(
            output,
            "{} ::= {}",
            rule.name.replace('_', "-"),
            expression(&rule.expr)
        )
        .unwrap();
    }
    output
}

fn main() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("generated/english.gbnf");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, generate(SOURCE)).unwrap();
}

#[test]
fn generated_grammar_is_current() {
    assert_eq!(
        generate(SOURCE),
        include_str!("../generated/english.gbnf"),
        "regenerate with cargo run -p lam-prolang --example export_gbnf"
    );
}

#[test]
#[should_panic(expected = "unsupported Pest expression")]
fn unsupported_lookahead_is_rejected() {
    generate(r#"root = { !"x" ~ "a" }"#);
}
