//! Grammar recognition is independent of the program's vocabulary.
use crate::{ast::Program, lexicon::Lexicon};
use pest::{
    error::{ErrorVariant, LineColLocation},
    Parser,
};

#[derive(pest_derive::Parser)]
#[grammar = "grammar/english.pest"]
// The outer anchors and stack guard belong to the parser, not the
// generated language. The flat scan reuses the grammar's lexical rules.
#[grammar_inline = r#"
file = { SOI ~ root ~ EOI }
scan = _{ SOI ~ (text | comment | number | comparator | boundary | add_op | pow_op | mul_op | opening | ANY)* ~ EOI }
boundary = { "." | "?" }
opening = { "(" }
"#]
struct EnglishParser;

pub(super) type Node<'a> = pest::iterators::Pair<'a, Rule>;

pub fn parse(source: &str) -> Result<(Program, Lexicon), String> {
    // Bound recursive descent before entering nested groups and powers.
    // Reset at statement and comparison boundaries, never at decimal dots.
    const LIMIT: usize = 256;
    const INLINE_DEPTH: usize = 32;
    let mut needs_stack = false;
    if source
        .bytes()
        .filter(|b| b"+-*/%^(".contains(b))
        .nth(INLINE_DEPTH)
        .is_some()
    {
        let mut count = 0;
        let mut recursive = 0;
        for token in EnglishParser::parse(Rule::scan, source).map_err(|e| e.to_string())? {
            match token.as_rule() {
                Rule::boundary | Rule::comparator => {
                    count = 0;
                    recursive = 0;
                }
                Rule::opening | Rule::pow_op => {
                    recursive += 1;
                    needs_stack |= recursive > INLINE_DEPTH;
                    count += 1;
                }
                Rule::add_op | Rule::mul_op => count += 1,
                _ => continue,
            }
            if count > LIMIT {
                return Err(format!(
                    "line {}: numeric expression too long",
                    token.line_col().0
                ));
            }
        }
    }
    if !needs_stack {
        return parse_file(source);
    }
    // A deeply nested, valid formula can exceed a 2 MiB caller stack
    // in debug builds. Run recognition and resolution together once.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, || parse_file(source))
            .map_err(|e| format!("cannot start parser: {e}"))?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

fn parse_file(source: &str) -> Result<(Program, Lexicon), String> {
    let mut tree = EnglishParser::parse(Rule::file, source).map_err(|error| {
        let line = match error.line_col {
            LineColLocation::Pos((line, _)) | LineColLocation::Span((line, _), _) => line,
        };
        if let ErrorVariant::ParsingError { positives, .. } = &error.variant {
            for (rule, message) in [
                (Rule::close, "expected ')'"),
                (Rule::comparator, "expected a comparison operator"),
                (Rule::exponent_digits, "missing exponent digits"),
            ] {
                if positives.contains(&rule) {
                    return format!("line {line}: {message}");
                }
            }
        }
        format!("line {line}: {error}")
    })?;
    super::semantic::analyze(tree.next().unwrap().into_inner().next().unwrap())
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn grammar_handles_boundaries_and_comments() {
        parse(
            "a # declaration\n person IS a kind OF thing.\nWho is a person. Who is a person? # end",
        )
        .unwrap();
        parse("Let a = 1.25e2. What is a? What is a thing?").unwrap();
        for source in [
            "Aperson is a kind of thing.",
            "What is 1? garbage",
            "Let x = 2 + .",
            "Who is 3?",
        ] {
            assert!(parse(source).is_err(), "{source}");
        }
    }

    #[test]
    fn expression_guard_is_local_and_ignores_comments() {
        let nested = format!("What is {}1{}?", "(".repeat(200), ")".repeat(200));
        parse(&nested).unwrap();
        let deep = "(".repeat(300);
        assert!(parse(&format!("What is {deep}1?"))
            .unwrap_err()
            .contains("too long"));
        parse(&format!("# {deep}\n{}", "What is 1.5 + 2?".repeat(300))).unwrap();
    }

    #[test]
    fn rule_scope_and_signatures_are_checked() {
        let declarations = "A person is a kind of thing.
A city is a kind of thing.
A person can know a person.
A person can visit a city.
Ada is a person.
";
        for (sentence, expected) in [
            ("If a person called X knows a person called X, then X knows X.", "duplicate variable"),
            ("If a person called Ada knows Ada, then Ada knows Ada.", "conflicts"),
            ("If a person called X knows Ada, then X knows a person.", "then-part"),
            ("If a person called X knows Ada, then X knows Y.", "unknown name 'Y'"),
            ("If a person called X knows Ada, then X visits X.", "type error"),
            ("If a person called X knows Ada and X visits a person, then X knows X.", "type error"),
            ("If a person called X knows Ada, then X knows Ada.\nIf Ada knows X, then Ada knows Ada.", "unknown name 'X'"),
            ("What does Ada knows?", "infinitive"),
        ] {
            let err = parse(&format!("{declarations}{sentence}")).unwrap_err();
            assert!(err.contains(expected), "{sentence}: {err}");
        }
    }
}
