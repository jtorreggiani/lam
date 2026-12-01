//! Quoted text scanning used by source and serialized term readers.
pub(crate) fn escape_char(chars: &[char], pos: &mut usize) -> Result<Option<char>, String> {
    let c = *chars.get(*pos).ok_or("Incomplete escape")?;
    *pos += 1;
    Ok(Some(match c {
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\u{b}',
        '\\' => '\\',
        '\'' => '\'',
        '"' => '"',
        '`' => '`',
        '\n' => return Ok(None),
        'x' | '0'..='7' => {
            let radix = if c == 'x' { 16 } else { 8 };
            let start = if c == 'x' { *pos } else { *pos - 1 };
            while chars.get(*pos).is_some_and(|c| c.is_digit(radix)) {
                *pos += 1;
            }
            if *pos == start || chars.get(*pos) != Some(&'\\') {
                return Err("Numeric escape needs terminating backslash".into());
            }
            let digits: String = chars[start..*pos].iter().collect();
            *pos += 1;
            u32::from_str_radix(&digits, radix)
                .ok()
                .and_then(char::from_u32)
                .ok_or("Invalid character code")?
        }
        _ => return Err(format!("Invalid escape: {c}")),
    }))
}
pub(crate) fn quoted(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let quote = chars[start];
    let mut pos = start + 1;
    let mut result = String::new();
    while let Some(&c) = chars.get(pos) {
        pos += 1;
        if c == quote {
            if chars.get(pos) == Some(&quote) {
                result.push(quote);
                pos += 1;
            } else {
                return Ok((result, pos));
            }
        } else if c == '\\' {
            if let Some(c) = escape_char(chars, &mut pos)? {
                result.push(c);
            }
        } else if c.is_control() {
            return Err("Unescaped control character in quoted text".into());
        } else {
            result.push(c);
        }
    }
    Err("Unterminated quoted text".into())
}
pub(crate) fn quote(text: &str, delimiter: char) -> String {
    let mut result = String::new();
    result.push(delimiter);
    for c in text.chars() {
        match c {
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c == delimiter => {
                result.push('\\');
                result.push(c);
            }
            c if c.is_control() => result.push_str(&format!("\\x{:x}\\", c as u32)),
            c => result.push(c),
        }
    }
    result.push(delimiter);
    result
}
