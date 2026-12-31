//! Render CommonMark for interactive stdout. Only the renderer emits ANSI.
//! Keep destination URLs visible and never interpret HTML or fetch resources.
use super::terminal_text;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::{
    env,
    io::{self, IsTerminal},
};
use unicode_width::UnicodeWidthStr;

const ACCENT: &str = "\x1b[1;36m";
const CODE: &str = "\x1b[33m";
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

fn stdout_width() -> Option<usize> {
    if !io::stdout().is_terminal()
        || env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
        || env::var("TERM").as_deref() == Ok("dumb")
    {
        return None;
    }
    #[cfg(unix)]
    let width = rustix::termios::tcgetwinsize(io::stdout())
        .map(|s| usize::from(s.ws_col))
        .unwrap_or(0);
    #[cfg(not(unix))]
    let width = 0;
    Some(if width == 0 { 80 } else { width })
}

pub(super) fn for_stdout(source: &str) -> Option<String> {
    Some(render(source, stdout_width()?))
}

// Never repaint earlier terminal rows. Stream plain prose immediately, but
// wait for complete Markdown before committing styles to the terminal.
pub(super) fn chunk(previous: &str, delta: &str) -> Option<(String, String)> {
    Some(render_chunk(previous, delta, stdout_width()?))
}

// A leading '+' marks a continuation of prose already printed. A leading
// ':' holds an unprinted line or block. The empty state starts a new line.
fn render_chunk(previous: &str, delta: &str, width: usize) -> (String, String) {
    let mut prose = previous.starts_with('+');
    let pending = previous.strip_prefix(['+', ':']).unwrap_or(previous);
    let source = format!("{pending}{delta}");
    let mut rest = source.as_str();
    let mut out = String::new();
    let flush = delta.is_empty();
    while !rest.is_empty() {
        if !prose && rest.starts_with(char::is_alphabetic) {
            prose = true;
        }
        if prose {
            let end = rest
                .find(['*', '_', '`', '[', '!', '~', '<', '&', '\\', '\n'])
                .unwrap_or(rest.len());
            out.push_str(&terminal_text(&rest[..end]));
            rest = &rest[end..];
            if rest.is_empty() {
                break;
            }
        }
        let Some(len) = block_length(rest, prose, flush) else {
            break;
        };
        let (block, tail) = rest.split_at(len);
        let body = block.strip_suffix('\n').unwrap_or(block);
        if prose {
            // Keep inline markup from becoming a list, heading or code block.
            let inline = render(&format!("x {body}"), usize::MAX);
            out.push_str(inline.strip_prefix("x ").unwrap_or(""));
        } else {
            let trimmed = body.trim_start_matches(' ');
            let indent = &body[..body.len() - trimmed.len()];
            out.push_str(indent);
            let formatted = render(trimmed, width.saturating_sub(indent.len()));
            out.push_str(&formatted.replace('\n', &format!("\n{indent}")));
        }
        if block.ends_with('\n') {
            out.push('\n');
        }
        prose = false;
        rest = tail;
    }
    let state = if flush || (!prose && rest.is_empty()) {
        String::new()
    } else if prose {
        format!("+{rest}")
    } else {
        format!(":{rest}")
    };
    (state, out)
}

// Pipe tables need all rows to measure columns. Fenced code must remain
// literal even when a line inside it looks like a list or another fence.
fn block_length(source: &str, prose: bool, flush: bool) -> Option<usize> {
    let mut lines = source.split_inclusive('\n');
    let first = lines.next()?;
    let mut len = first.len();
    let start = first.trim_start();
    if !prose && start.starts_with('|') {
        for line in lines {
            if !line.trim_start().starts_with('|') {
                if line.ends_with('\n') || !line.trim().is_empty() {
                    return Some(len);
                }
                break;
            }
            len += line.len();
        }
        return flush.then_some(source.len());
    }
    if !prose && (start.starts_with("```") || start.starts_with("~~~")) {
        let marker = start.as_bytes()[0] as char;
        let fence = start.len() - start.trim_start_matches(marker).len();
        for line in lines {
            len += line.len();
            let close = line.trim();
            if close.len() >= fence && close.trim_matches(marker).is_empty() && line.ends_with('\n')
            {
                return Some(len);
            }
        }
        return flush.then_some(source.len());
    }
    (flush || first.ends_with('\n')).then_some(len)
}

#[derive(Default)]
struct Output {
    buf: String,
    width: usize,
    column: usize,
    indent: String,
    styles: Vec<&'static str>,
    // Delay spacing until there is content. Adjacent block boundaries
    // share a single gap, including at the start and end of the reply.
    gap: usize,
    space: bool,
}

impl Output {
    fn newline(&mut self, lines: usize) {
        self.gap = self.gap.max(lines);
        self.space = false;
    }

    fn span(&mut self, text: &str, style: &str) {
        let width = text.width();
        if self.space && self.column + 1 + width > self.width {
            self.newline(1);
        }
        if self.gap > 0 {
            if !self.buf.is_empty() {
                self.buf.push_str(&"\n".repeat(self.gap));
            }
            self.buf.push_str(&self.indent);
            self.column = self.indent.width();
            self.gap = 0;
        } else if self.space {
            self.buf.push(' ');
            self.column += 1;
        }
        self.space = false;
        self.column += width;
        for s in &self.styles {
            self.buf.push_str(s);
        }
        self.buf.push_str(style);
        self.buf.push_str(text);
        if !style.is_empty() || !self.styles.is_empty() {
            self.buf.push_str(RESET);
        }
    }

    fn prose(&mut self, text: &str) {
        for part in text.split_inclusive(char::is_whitespace) {
            let word = part.trim_end();
            if !word.is_empty() {
                self.span(word, "");
            }
            self.space |= word.len() < part.len();
        }
    }

    fn code_block(&mut self, language: &str, code: &str) {
        self.newline(1);
        if let Some(label) = language.split_whitespace().next() {
            self.span(&format!("╭─ {label}"), ACCENT);
            self.newline(1);
        }
        for line in code.lines() {
            self.span("│ ", DIM);
            self.span(line, CODE);
            self.newline(1);
        }
        self.newline(2);
    }

    fn table(&mut self, rows: &[Vec<String>]) {
        let Some(head) = rows.first() else { return };
        let mut widths = vec![0; head.len()];
        for row in rows {
            for (w, cell) in widths.iter_mut().zip(row) {
                *w = (*w).max(cell.width());
            }
        }
        let size = widths.iter().sum::<usize>() + widths.len().saturating_sub(1) * 3;
        self.newline(1);
        if self.indent.width() + size > self.width && rows.len() > 1 {
            // Stack fields when the columns would wrap across terminal rows.
            for row in &rows[1..] {
                for (label, cell) in head.iter().zip(row) {
                    self.span(label, ACCENT);
                    self.span(": ", "");
                    self.prose(cell);
                    self.newline(1);
                }
                self.newline(2);
            }
            return;
        }
        for (i, row) in rows.iter().enumerate() {
            for (j, (cell, w)) in row.iter().zip(&widths).enumerate() {
                if j != 0 {
                    self.span(" │ ", DIM);
                }
                self.span(cell, if i == 0 { ACCENT } else { "" });
                if j + 1 < row.len() {
                    self.span(&" ".repeat(w - cell.width()), "");
                }
            }
            self.newline(1);
            if i == 0 {
                self.span(&"─".repeat(size), DIM);
                self.newline(1);
            }
        }
        self.newline(2);
    }
}

fn table_rows<'a>(events: &mut impl Iterator<Item = Event<'a>>) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut links = Vec::new();
    for event in events {
        match event {
            Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) => {
                cell.push_str(&terminal_text(&t))
            }
            Event::Start(tag @ (Tag::Link { .. } | Tag::Image { .. })) => {
                links.push(destination(tag));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(Some(url)) = links.pop() {
                    cell.push(' ');
                    cell.push_str(&url);
                }
            }
            Event::End(TagEnd::TableCell) => row.push(std::mem::take(&mut cell)),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => rows.push(std::mem::take(&mut row)),
            Event::End(TagEnd::Table) => break,
            _ => {}
        }
    }
    rows
}

fn destination(tag: Tag<'_>) -> Option<String> {
    let (kind, url) = match tag {
        Tag::Link {
            link_type,
            dest_url,
            ..
        }
        | Tag::Image {
            link_type,
            dest_url,
            ..
        } => (link_type, dest_url),
        _ => return None,
    };
    if matches!(kind, LinkType::Autolink | LinkType::Email) || url.is_empty() {
        None
    } else {
        Some(format!("({})", terminal_text(&url)))
    }
}

fn checkbox(done: bool) -> &'static str {
    if done {
        "☑ "
    } else {
        "☐ "
    }
}

fn render(source: &str, width: usize) -> String {
    let mut out = Output {
        width,
        ..Default::default()
    };
    let mut lists = Vec::new();
    let mut indents = Vec::new();
    let mut links = Vec::new();
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut events = Parser::new_ext(source, options).peekable();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::Heading { .. }) => out.styles.push(ACCENT),
            Event::Start(Tag::Strong) => out.styles.push("\x1b[1m"),
            Event::Start(Tag::Emphasis) => out.styles.push("\x1b[3m"),
            Event::Start(Tag::Strikethrough) => out.styles.push("\x1b[9m"),
            Event::End(TagEnd::Heading(_)) => {
                out.styles.pop();
                out.newline(2);
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough) => {
                out.styles.pop();
            }
            Event::Start(tag @ (Tag::Link { .. } | Tag::Image { .. })) => {
                links.push(destination(tag));
                out.styles.push("\x1b[4;36m");
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                out.styles.pop();
                if let Some(Some(url)) = links.pop() {
                    out.space = true;
                    out.span(&url, DIM);
                }
            }
            Event::Start(Tag::List(first)) => lists.push(first),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                out.newline(if lists.is_empty() { 2 } else { 1 });
            }
            Event::Start(Tag::Item) => {
                let marker = if let Some(Some(n)) = lists.last_mut() {
                    let marker = format!("{n}. ");
                    *n += 1;
                    marker
                } else if let Some(Event::TaskListMarker(done)) = events.peek() {
                    let marker = checkbox(*done).to_owned();
                    events.next();
                    marker
                } else {
                    "• ".to_owned()
                };
                out.newline(1);
                out.span(&marker, ACCENT);
                indents.push(out.indent.len());
                out.indent.push_str(&" ".repeat(marker.width()));
            }
            Event::Start(Tag::BlockQuote(_)) => {
                out.newline(1);
                indents.push(out.indent.len());
                out.indent.push_str("│ ");
            }
            Event::End(TagEnd::Item | TagEnd::BlockQuote(_)) => {
                out.indent.truncate(indents.pop().unwrap_or_default());
                out.newline(1);
            }
            Event::TaskListMarker(done) => out.span(checkbox(done), ACCENT),
            Event::Start(Tag::CodeBlock(kind)) => {
                let mut code = String::new();
                for part in events.by_ref() {
                    match part {
                        Event::Text(text) => code.push_str(&text),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => terminal_text(&info),
                    CodeBlockKind::Indented => String::new(),
                };
                out.code_block(&lang, &terminal_text(&code));
            }
            Event::Start(Tag::Table(_)) => out.table(&table_rows(&mut events)),
            // Escape after parsing as character references can decode to
            // control characters even when the source contains only ASCII.
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => out.prose(&terminal_text(&t)),
            Event::Code(t) => out.span(&terminal_text(&t), CODE),
            Event::End(TagEnd::Paragraph | TagEnd::HtmlBlock) => {
                out.newline(if lists.is_empty() { 2 } else { 1 })
            }
            Event::SoftBreak => out.space = true,
            Event::HardBreak => out.newline(1),
            Event::Rule => {
                out.newline(1);
                out.span(&"─".repeat(width.min(72)), DIM);
                out.newline(2);
            }
            _ => {}
        }
    }
    out.buf
}

#[cfg(test)]
mod tests {
    use super::*;

    fn streamed<'a>(chunks: impl Iterator<Item = &'a str>, width: usize) -> String {
        let mut state = String::new();
        let mut out = String::new();
        for chunk in chunks.chain([""]) {
            let (next, display) = render_chunk(&state, chunk, width);
            state = next;
            out.push_str(&display);
        }
        assert!(state.is_empty());
        out
    }

    #[test]
    fn streaming_styles_are_independent_of_fragment_boundaries() {
        let source = "## Hello λ\n\nLAM is **bold**.\n- **Core**\n  - `prolog`\n- `README.md`\n\n| Tool | Description |\n|---|---|\n| `ls` | List files |\n\n~~~rust\n    - **literal**\n~~~\nlast\x1b **word**";
        for width in [16, 80] {
            let whole = streamed([source].into_iter(), width);
            let chars = source
                .char_indices()
                .map(|(i, c)| &source[i..i + c.len_utf8()]);
            assert_eq!(streamed(chars, width), whole);
            assert_eq!(whole.matches(&format!("{ACCENT}• ")).count(), 3);
            assert!(whole.contains(&format!("{CODE}prolog{RESET}")));
            assert!(whole.contains("\x1b[1mbold\x1b[0m"));
            assert!(whole.contains(&render(
                "| Tool | Description |\n|---|---|\n| `ls` | List files |",
                width
            )));
            let text = visible(&whole);
            assert!(text.contains("• Core\n  • prolog\n• README.md"));
            assert!(text.contains("│     - **literal**"));
            assert!(text.ends_with(r"last\u{1b} word"));
        }
    }

    #[test]
    fn streaming_flushes_the_last_block_once_without_a_trailing_newline() {
        for source in [
            "- **Core**",
            "| Tool | Action |\n|---|---|\n| ls | List files |",
            "~~~~rust\n~~~\n    let x = 1;\n~~~~",
        ] {
            let (state, display) = render_chunk("", source, 80);
            assert!(display.is_empty());
            let (state, display) = render_chunk(&state, "", 80);
            assert_eq!(display, render(source, 80));
            assert!(state.is_empty());
        }
    }

    #[test]
    fn streaming_never_clips_long_or_wide_lines() {
        let line = "界".repeat(2000);
        let (context, display) = render_chunk("", &line, 20);
        assert_eq!(visible(&display), line);
        assert!(context.len() <= 4096);
        let (_, display) = render_chunk(&context, "\nnext", 20);
        assert_eq!(visible(&display), "\nnext");
    }

    fn visible(rendered: &str) -> String {
        let mut s = rendered.to_owned();
        for code in [
            ACCENT,
            CODE,
            DIM,
            RESET,
            "\x1b[1m",
            "\x1b[3m",
            "\x1b[9m",
            "\x1b[4;36m",
        ] {
            s = s.replace(code, "");
        }
        assert!(!s.contains('\x1b'), "untrusted terminal escape in {s:?}");
        s
    }

    #[test]
    fn prose_lists_and_code_have_distinct_styles_and_spacing() {
        let md = "# Tools\n\n**Bold** and *light* with `code`.\n\n3. First\n   - second\n\n> line\n\n```pl\n  **literal**\n\n  ok.\n```";
        let rendered = render(md, 80);
        assert!(rendered.starts_with(&format!("{ACCENT}Tools{RESET}")));
        assert!(rendered.contains("\x1b[1mBold\x1b[0m"));
        assert!(rendered.contains(&format!("{CODE}code{RESET}.")));
        assert_eq!(visible(&rendered), "Tools\n\nBold and light with code.\n\n3. First\n   • second\n\n│ line\n\n╭─ pl\n│   **literal**\n│ \n│   ok.");
        assert_eq!(
            visible(&render("- [x] done\n- [ ] next", 20)),
            "☑ done\n☐ next"
        );
        assert_eq!(
            visible(&render("- one two three", 10)),
            "• one two\n  three"
        );
    }

    #[test]
    fn tables_measure_display_cells_and_stack_on_narrow_screens() {
        let md = "| Name | Value |\n| --- | --- |\n| 界 | [doc](a.md) |";
        assert_eq!(
            visible(&render(md, 40)),
            "Name │ Value\n─────────────────\n界   │ doc (a.md)"
        );
        assert_eq!(visible(&render(md, 16)), "Name: 界\nValue: doc\n(a.md)");
    }

    #[test]
    fn escape_controls_including_markdown_entities_and_link_destinations() {
        let md =
            "**\x1b[2J** &#x1b;[31m &#x202e; [doc](file&#x1b;xyz)\n\n```\n\x1b]52;c;data\x07\n```";
        let plain = visible(&render(md, 100));
        assert!(plain.contains(r"\u{1b}[2J"));
        assert!(plain.contains(r"\u{202e}"));
        assert!(plain.contains("doc (file"));
        assert!(!plain.contains(['\u{202e}', '\x07']));
    }
}
