use crate::machine::instruction::{CmpOp, Instruction};
use crate::machine::arithmetic::{parse_expression, checked_integer};
use crate::machine::term::Term;

/// Parse an input string (from a file) containing one LAM instruction per line.
/// Lines starting with ';' or '#' are treated as comments and ignored.
/// Returns a Vec of Instructions or an error string.
pub fn parse_instructions(input: &str) -> Result<Vec<Instruction>, String> {
    let mut instructions = Vec::new();
    for (line_num, line) in input.lines().enumerate() {
        let line = line.trim();
        // Skip empty lines or comment lines.
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let tokens = split_tokens(line).map_err(|e| format!("Line {}: {}", line_num + 1, e))?;
        let (first, rest) = tokens.split_first()
            .ok_or_else(|| format!("Line {}: missing mnemonic", line_num + 1))?;
        let mnemonic = first.to_uppercase();
        let params = rest;

        // Match on the mnemonic and parse parameters accordingly.
        let instr = match mnemonic.as_str() {
            "PUT_CONST" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: PUT_CONST expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let value = params[1]
                    .parse::<i64>()
                    .map_err(|e| format!("Line {}: failed to parse integer in PUT_CONST: {}", line_num + 1, e))?;
                Instruction::PutConst { register, value: checked_integer(value).map_err(|e| e.to_string())? }
            }
            "PUT_VAR" => {
                if params.len() != 3 {
                    return Err(format!(
                        "Line {}: PUT_VAR expects 3 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let var_id = params[1]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse variable id in PUT_VAR: {}", line_num + 1, e))?;
                let name = parse_string(params[2])?;
                Instruction::PutVar { register, var_id, name }
            }
            "GET_CONST" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: GET_CONST expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let value = params[1]
                    .parse::<i64>()
                    .map_err(|e| format!("Line {}: failed to parse integer in GET_CONST: {}", line_num + 1, e))?;
                Instruction::GetConst { register, value: checked_integer(value).map_err(|e| e.to_string())? }
            }
            "GET_VAR" => {
                if params.len() != 3 {
                    return Err(format!(
                        "Line {}: GET_VAR expects 3 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let var_id = params[1]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse variable id in GET_VAR: {}", line_num + 1, e))?;
                let name = parse_string(params[2])?;
                Instruction::GetVar { register, var_id, name }
            }
            "CALL" => {
                if params.len() != 1 {
                    return Err(format!(
                        "Line {}: CALL expects 1 parameter, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                Instruction::Call { predicate }
            }
            "PROCEED" => {
                if !params.is_empty() {
                    return Err(format!(
                        "Line {}: PROCEED expects no parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                Instruction::Proceed
            }
            "CHOICE" => {
                if params.len() != 1 {
                    return Err(format!(
                        "Line {}: CHOICE expects 1 parameter, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let alternative = params[0]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse alternative in CHOICE: {}", line_num + 1, e))?;
                Instruction::Choice { alternative }
            }
            "JUMP_REL" | "CHOICE_REL" => {
                if params.len() != 1 { return Err(format!("{} expects one offset", mnemonic)); }
                let offset = params[0].parse::<isize>().map_err(|e| e.to_string())?;
                if mnemonic == "JUMP_REL" { Instruction::JumpRelative { offset } }
                else { Instruction::ChoiceRelative { offset } }
            },
            "SAVE_CHOICE" | "CUT_TO" => {
                if params.len() != 1 { return Err(format!("{} expects one variable offset", mnemonic)); }
                let var_id = params[0].parse::<usize>().map_err(|e| e.to_string())?;
                if mnemonic == "SAVE_CHOICE" { Instruction::SaveChoice { var_id } }
                else { Instruction::CutTo { var_id } }
            },
            "ALLOCATE" => {
                if params.len() != 1 {
                    return Err(format!(
                        "Line {}: ALLOCATE expects 1 parameter, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let n = params[0]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse integer in ALLOCATE: {}", line_num + 1, e))?;
                Instruction::Allocate { n }
            }
            "DEALLOCATE" => {
                if !params.is_empty() {
                    return Err(format!(
                        "Line {}: DEALLOCATE expects no parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                Instruction::Deallocate
            }
            "ARITHMETIC_IS" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: ARITHMETIC_IS expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let target = parse_register(params[0])?;
                let expr = parse_expression(params[1])
                    .map_err(|e| format!("Line {}: failed to parse expression in ARITHMETIC_IS: {}", line_num + 1, e))?;
                Instruction::ArithmeticIs { target, expression: expr }
            }
            "SET_LOCAL" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: SET_LOCAL expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let index = params[0]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse index in SET_LOCAL: {}", line_num + 1, e))?;
                let value = parse_term_literal(params[1])?;
                Instruction::SetLocal { index, value }
            }
            "GET_LOCAL" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: GET_LOCAL expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let index = params[0]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse index in GET_LOCAL: {}", line_num + 1, e))?;
                let register = parse_register(params[1])?;
                Instruction::GetLocal { index, register }
            }
            "FAIL" => {
                if !params.is_empty() {
                    return Err(format!(
                        "Line {}: FAIL expects no parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                Instruction::Fail
            }
            "GET_STRUCTURE" => {
                if params.len() != 3 {
                    return Err(format!(
                        "Line {}: GET_STRUCTURE expects 3 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let functor = parse_string_or_ident(params[1]);
                let arity = params[2]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse arity in GET_STRUCTURE: {}", line_num + 1, e))?;
                Instruction::GetStructure { register, functor, arity }
            }
            "INDEXED_CALL" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: INDEXED_CALL expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                let index_register = parse_register(params[1])?;
                Instruction::IndexedCall { predicate, index_register }
            }
            "MULTI_INDEXED_CALL" => {
                if params.len() < 2 {
                    return Err(format!(
                        "Line {}: MULTI_INDEXED_CALL expects at least 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                let mut index_registers = Vec::new();
                for token in &params[1..] {
                    let reg = parse_register(token)?;
                    index_registers.push(reg);
                }
                Instruction::MultiIndexedCall { predicate, index_registers }
            }
            "TAIL_CALL" => {
                if params.len() != 1 {
                    return Err(format!(
                        "Line {}: TAIL_CALL expects 1 parameter, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                Instruction::TailCall { predicate }
            }
            "ASSERT_CLAUSE" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: ASSERT_CLAUSE expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                let address = params[1]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse address in ASSERT_CLAUSE: {}", line_num + 1, e))?;
                Instruction::AssertClause { predicate, address }
            }
            "RETRACT_CLAUSE" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: RETRACT_CLAUSE expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                let address = params[1]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse address in RETRACT_CLAUSE: {}", line_num + 1, e))?;
                Instruction::RetractClause { predicate, address }
            }
            "CUT" => {
                if !params.is_empty() {
                    return Err(format!(
                        "Line {}: CUT expects no parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                Instruction::Cut
            }
            "BUILD_COMPOUND" => {
                if params.len() < 3 {
                    return Err(format!(
                        "Line {}: BUILD_COMPOUND expects at least 3 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let target = parse_register(params[0])?;
                let functor = parse_string_or_ident(params[1]);
                let mut arg_registers = Vec::new();
                for token in &params[2..] {
                    let reg = parse_register(token)?;
                    arg_registers.push(reg);
                }
                Instruction::BuildCompound { target, functor, arg_registers }
            }
            "PUT_STR" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: PUT_STR expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let value = parse_string(params[1])?;
                Instruction::PutStr { register, value }
            }
            "GET_STR" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: GET_STR expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let value = parse_string(params[1])?;
                Instruction::GetStr { register, value }
            }
            "MOVE" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: MOVE expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let src = parse_register(params[0])?;
                let dst = parse_register(params[1])?;
                Instruction::Move { src, dst }
            }
            "HALT" => {
                if !params.is_empty() {
                    return Err(format!(
                        "Line {}: HALT expects no parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                Instruction::Halt
            }
            "CLAUSE_HEAD" => {
                if params.is_empty() {
                    return Err(format!(
                        "Line {}: CLAUSE_HEAD expects at least 1 parameter, got 0",
                        line_num + 1
                    ));
                }
                let nvars = params[0]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse nvars in CLAUSE_HEAD: {}", line_num + 1, e))?;
                let mut patterns = Vec::new();
                for token in &params[1..] {
                    let term = parse_term_syntax(token)
                        .map_err(|e| format!("Line {}: failed to parse pattern in CLAUSE_HEAD: {}", line_num + 1, e))?;
                    patterns.push(term);
                }
                Instruction::ClauseHead { nvars, patterns: patterns.into() }
            }
            "CALL_ARGS" => {
                if params.is_empty() {
                    return Err(format!(
                        "Line {}: CALL_ARGS expects at least 1 parameter, got 0",
                        line_num + 1
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                let mut args = Vec::new();
                for token in &params[1..] {
                    let term = parse_term_syntax(token)
                        .map_err(|e| format!("Line {}: failed to parse argument in CALL_ARGS: {}", line_num + 1, e))?;
                    args.push(term);
                }
                Instruction::CallArgs { predicate, args: args.into() }
            }
            "TAIL_CALL_ARGS" => {
                if params.is_empty() {
                    return Err(format!(
                        "Line {}: TAIL_CALL_ARGS expects at least 1 parameter, got 0",
                        line_num + 1
                    ));
                }
                let predicate = parse_string_or_ident(params[0]);
                let mut args = Vec::new();
                for token in &params[1..] {
                    let term = parse_term_syntax(token)
                        .map_err(|e| format!("Line {}: failed to parse argument in TAIL_CALL_ARGS: {}", line_num + 1, e))?;
                    args.push(term);
                }
                Instruction::TailCallArgs { predicate, args: args.into() }
            }
            "COMPARE" => {
                if params.len() != 3 {
                    return Err(format!(
                        "Line {}: COMPARE expects 3 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let op_str = parse_string(params[0])?;
                let op = CmpOp::from_symbol(&op_str)
                    .ok_or_else(|| format!("Line {}: unknown comparison operator '{}'", line_num + 1, op_str))?;
                let lhs = parse_term_syntax(params[1])
                    .map_err(|e| format!("Line {}: failed to parse lhs in COMPARE: {}", line_num + 1, e))?;
                let rhs = parse_term_syntax(params[2])
                    .map_err(|e| format!("Line {}: failed to parse rhs in COMPARE: {}", line_num + 1, e))?;
                Instruction::Compare { op, lhs, rhs }
            }
            "META_CALL" => {
                let count = params.first().and_then(|p| p.parse::<usize>().ok())
                    .ok_or_else(|| format!("Line {}: META_CALL needs an argument count", line_num + 1))?;
                if !(1..=8).contains(&count) || params.len() != count + 1 {
                    return Err(format!("Line {}: META_CALL expects 1 to 8 terms matching its count", line_num + 1));
                }
                let args: Result<Vec<_>, _> = params[1..].iter().map(|p| parse_term_syntax(p)).collect();
                Instruction::MetaCall { args: args?.into() }
            }
            "CLAUSE_INFO" => {
                if params.len()!=3 {return Err("CLAUSE_INFO expects address, head, body".into());}
                Instruction::ClauseInfo {address:params[0].parse().map_err(|_|"Invalid clause address")?,head:parse_term_syntax(params[1])?,body:parse_term_syntax(params[2])?}
            },
            "IS_TERM" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: IS_TERM expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let target = parse_term_syntax(params[0])
                    .map_err(|e| format!("Line {}: failed to parse target in IS_TERM: {}", line_num + 1, e))?;
                let expr = parse_term_syntax(params[1])
                    .map_err(|e| format!("Line {}: failed to parse expr in IS_TERM: {}", line_num + 1, e))?;
                Instruction::IsTerm { target, expr }
            }
            "ENTER_CLAUSE" => {
                if params.len() != 1 {
                    return Err(format!(
                        "Line {}: ENTER_CLAUSE expects 1 parameter, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let nvars = params[0]
                    .parse::<usize>()
                    .map_err(|e| format!("Line {}: failed to parse nvars in ENTER_CLAUSE: {}", line_num + 1, e))?;
                Instruction::EnterClause { nvars }
            }
            "PUT_TERM" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: PUT_TERM expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let term = parse_term_syntax(params[1])
                    .map_err(|e| format!("Line {}: failed to parse term in PUT_TERM: {}", line_num + 1, e))?;
                Instruction::PutTerm { register, term }
            }
            "GET_TERM" => {
                if params.len() != 2 {
                    return Err(format!(
                        "Line {}: GET_TERM expects 2 parameters, got {}",
                        line_num + 1,
                        params.len()
                    ));
                }
                let register = parse_register(params[0])?;
                let term = parse_term_syntax(params[1])
                    .map_err(|e| format!("Line {}: failed to parse term in GET_TERM: {}", line_num + 1, e))?;
                Instruction::GetTerm { register, term }
            }
            _ => {
                return Err(format!(
                    "Line {}: unknown instruction mnemonic '{}'",
                    line_num + 1,
                    mnemonic
                ))
            }
        };
        instructions.push(instr);
    }
    Ok(instructions)
}

/// Whitespace separates the mnemonic and initial arguments. After the
/// first comma only commas separate arguments. Quoted text and nested
/// terms may contain either delimiter.
fn split_tokens(line: &str) -> Result<Vec<&str>, String> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut first = true;
    let mut quoted = false;
    let mut depth = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                // Numeric escapes end with a backslash. It belongs to the
                // escape, even immediately before the closing quote.
                if let Some((_, escape)) = chars.next() {
                    let radix = match escape {
                        'x' => 16,
                        '0'..='7' => 8,
                        _ => continue,
                    };
                    while chars.next_if(|(_, c)| c.is_digit(radix)).is_some() {}
                    chars.next_if(|(_, c)| *c == '\\');
                }
            }
            _ if quoted => {}
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                let token = line[start..i].trim();
                if !first || !token.is_empty() || tokens.is_empty() {
                    tokens.push(token);
                }
                first = false;
                start = i + 1;
            }
            _ if first && depth == 0 && c.is_whitespace() => {
                if start < i {
                    tokens.push(&line[start..i]);
                }
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    if quoted {
        return Err("Unterminated string literal".into());
    }
    tokens.push(line[start..].trim());
    if tokens.iter().any(|token| token.is_empty()) {
        return Err("Empty token detected: possible trailing comma or missing parameter".into());
    }
    Ok(tokens)
}

/// Parse a register token. For example, "R0" or "r1" returns 0 or 1.
/// Now, if the token is too short or does not start with 'R' or 'r', it produces an error message containing
/// the expected phrase.
fn parse_register(token: &str) -> Result<usize, String> {
    let token = token.trim();
    if token.len() < 2 || !(token.starts_with('R') || token.starts_with('r')) {
        return Err(format!("Register token '{}' must start with 'R' or 'r'", token));
    }
    let num_str: String = token.chars().skip(1).collect();
    num_str
        .parse::<usize>()
        .map_err(|e| format!("Failed to parse register number in '{}': {}", token, e))
}

/// Parse a string literal. If the token is enclosed in double quotes, remove them.
fn parse_string(token: &str) -> Result<String, String> {
    let token = token.trim();
    if token.starts_with('"') && token.ends_with('"') && token.len() >= 2 {
        read_quoted(&token.chars().collect::<Vec<_>>(),0).map(|(s,_)|s)
    } else {
        // Allow bare strings if they contain no spaces.
        if token.contains(' ') {
            Err(format!("Expected a quoted string if spaces are present: {}", token))
        } else {
            Ok(token.to_string())
        }
    }
}

/// Parse a token that can be either a quoted string literal or an identifier.
fn parse_string_or_ident(token: &str) -> String {
    let token = token.trim();
    if token.starts_with('"') && token.ends_with('"') && token.len() >= 2 {
        parse_string(token).unwrap_or_else(|_|token.to_string())
    } else {
        token.to_string()
    }
}

/// Parse a term literal for instructions such as SET_LOCAL.
/// Supports integer constants, quoted string literals, or register references (which become variables).
fn parse_term_literal(token: &str) -> Result<Term, String> {
    let token = token.trim();
    if token.starts_with('R') || token.starts_with('r') {
        let reg = parse_register(token)?;
        Ok(Term::Var(reg))
    } else if token.starts_with('"') && token.ends_with('"') && token.len() >= 2 {
        Ok(Term::Str(parse_string(token)?.into()))
    } else if token.contains(['.', 'e', 'E']) && token.parse::<f64>().is_ok() {
        Ok(Term::Float(crate::machine::numeric::Float::parse_literal(token).map_err(|e| e.to_string())?))
    } else if let Ok(n) = token.parse::<i64>() {
        Ok(Term::Const(checked_integer(n).map_err(|e| e.to_string())?))
    } else if token.trim_start_matches('-').chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Err(format!("Invalid integer: {}", token))
    } else {
        // If the token is unquoted and contains spaces, produce an error.
        if token.contains(' ') {
            Err(format!("Expected a quoted string if spaces are present: {}", token))
        } else {
            // Otherwise, treat as a bare identifier string.
            Ok(Term::Str(token.to_string().into()))
        }
    }
}

/// Parses the textual term syntax used by PUT_TERM / GET_TERM (the output of
/// `fmt_term_syntax`): integers (possibly negative), `"strings"`, `V<n>`
/// variables, and `functor(arg, ...)` compounds where the functor may be a
/// bare identifier or a quoted string.
pub fn parse_term_syntax(input: &str) -> Result<Term, String> {
    let chars: Vec<char> = input.trim().chars().collect();
    let (term, pos) = parse_term_at(&chars, 0)?;
    let rest: String = chars[pos..].iter().collect();
    if !rest.trim().is_empty() {
        return Err(format!("Trailing input after term: '{}'", rest.trim()));
    }
    Ok(term)
}

fn skip_ws(chars: &[char], mut pos: usize) -> usize {
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    pos
}

fn parse_term_at(chars: &[char], pos: usize) -> Result<(Term, usize), String> {
    let pos = skip_ws(chars, pos);
    if pos >= chars.len() {
        return Err("Unexpected end of term".to_string());
    }
    match chars[pos] {
        '"' => {
            // Quoted string: either a Str leaf or a quoted compound functor.
            let (value,after_quote)=read_quoted(chars,pos)?;
            let end=after_quote-1;
            let after = skip_ws(chars, end + 1);
            if after < chars.len() && chars[after] == '(' {
                let (args, next) = parse_args(chars, after)?;
                Ok((Term::compound(value, args), next))
            } else {
                Ok((Term::Str(value.into()), end + 1))
            }
        },
        'V' if pos + 1 < chars.len() && chars[pos + 1].is_ascii_digit() => {
            let mut end = pos + 1;
            let mut digits = String::new();
            while end < chars.len() && chars[end].is_ascii_digit() {
                digits.push(chars[end]);
                end += 1;
            }
            let id = digits.parse::<usize>().map_err(|e| format!("Invalid variable id: {}", e))?;
            Ok((Term::Var(id), end))
        },
        c if c.is_ascii_digit() || c == '-' => {
            let mut end = pos;
            let mut digits = String::new();
            if c == '-' {
                digits.push('-');
                end += 1;
            }
            while end < chars.len() && chars[end].is_ascii_digit() {
                digits.push(chars[end]);
                end += 1;
            }
            if digits == "-" {
                return Err("Expected digits after '-'".to_string());
            }
            if chars.get(end) == Some(&'.') && chars.get(end + 1).is_some_and(|c| c.is_ascii_digit()) {
                digits.push('.'); end += 1;
                while end < chars.len() && chars[end].is_ascii_digit() { digits.push(chars[end]); end += 1; }
            }
            if matches!(chars.get(end), Some('e' | 'E')) {
                digits.push(chars[end]); end += 1;
                if matches!(chars.get(end), Some('+' | '-')) { digits.push(chars[end]); end += 1; }
                while end < chars.len() && chars[end].is_ascii_digit() { digits.push(chars[end]); end += 1; }
            }
            if digits.contains(['.', 'e', 'E']) {
                let value = crate::machine::numeric::Float::parse_literal(&digits).map_err(|e| e.to_string())?;
                Ok((Term::Float(value), end))
            } else {
                let n = digits.parse::<i64>().map_err(|e| format!("Invalid integer: {}", e))?;
                Ok((Term::Const(checked_integer(n).map_err(|e| e.to_string())?), end))
            }
        },
        c if c.is_alphabetic() || c == '_' => {
            // Bare identifier: atom (Str) or compound functor.
            let mut end = pos;
            let mut ident = String::new();
            while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
                ident.push(chars[end]);
                end += 1;
            }
            let after = skip_ws(chars, end);
            if after < chars.len() && chars[after] == '(' {
                let (args, next) = parse_args(chars, after)?;
                Ok((Term::compound(ident, args), next))
            } else {
                Ok((Term::Str(ident.into()), end))
            }
        },
        other => Err(format!("Unexpected character '{}' in term", other)),
    }
}

fn parse_args(chars: &[char], open_paren: usize) -> Result<(Vec<Term>, usize), String> {
    // chars[open_paren] == '('
    let mut pos = skip_ws(chars, open_paren + 1);
    let mut args = Vec::new();
    if pos < chars.len() && chars[pos] == ')' {
        return Ok((args, pos + 1));
    }
    loop {
        let (arg, next) = parse_term_at(chars, pos)?;
        args.push(arg);
        pos = skip_ws(chars, next);
        if pos >= chars.len() {
            return Err("Unterminated argument list in term".to_string());
        }
        match chars[pos] {
            ',' => pos = skip_ws(chars, pos + 1),
            ')' => return Ok((args, pos + 1)),
            other => return Err(format!("Expected ',' or ')' in argument list, found '{}'", other)),
        }
    }
}

fn read_quoted(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let mut result = String::new();
    let mut pos = start + 1;
    while let Some(&c) = chars.get(pos) {
        pos += 1;
        match c {
            '"' => return Ok((result, pos)),
            '\\' if matches!(
                chars.get(pos),
                Some('\\' | '"' | 'n' | 'r' | 't' | 'a' | 'b' | 'f' | 'v' | 'x' | '0'..='7')
            ) => {
                if let Some(decoded) = crate::strings::escape_char(chars, &mut pos)? {
                    result.push(decoded);
                }
            }
            // Keep unknown escapes literal for existing instruction files.
            _ => result.push(c),
        }
    }
    Err("Unterminated quoted string".into())
}
