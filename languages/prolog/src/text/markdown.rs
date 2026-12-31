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

// Append only the new source bytes. Markdown offsets provide styling hints,
// never cursor movement. The terminal handles wrapping, including on resize.
pub(super) fn chunk(previous: &str, delta: &str) -> Option<(String, String)> {
    stdout_width()?;
    Some(render_chunk(previous, delta))
}

fn render_chunk(previous: &str, delta: &str) -> (String, String) {
    if delta.is_empty() {
        return (String::new(), String::new());
    }
    let source = format!("{previous}{delta}");
    let mut cursor = previous.len();
    let mut out = String::new();
    for (event, range) in Parser::new(&source).into_offset_iter() {
        let style = match event {
            Event::Start(Tag::Heading { .. }) => ACCENT,
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => CODE,
            Event::Start(Tag::Strong) => "\x1b[1m",
            Event::Start(Tag::Emphasis) => "\x1b[3m",
            _ => continue,
        };
        // Nested spans already covered by a parent must not be emitted twice.
        if range.end <= cursor {
            continue;
        }
        let start = range.start.max(cursor);
        out.push_str(&terminal_text(&source[cursor..start]));
        out.push_str(style);
        out.push_str(&terminal_text(&source[start..range.end]));
        out.push_str(RESET);
        cursor = range.end;
    }
    out.push_str(&terminal_text(&source[cursor..]));
    // Bound parser context without ever truncating the displayed answer.
    let context = if source.len() <= 4096 {
        source.as_str()
    } else {
        source[source.ceil_char_boundary(source.len() - 4096)..]
            .split_once('\n')
            .map_or("", |(_, tail)| tail)
    };
    (context.to_owned(), out)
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

    #[test]
    fn streaming_appends_each_fragment_once_with_line_breaks_and_indentation() {
        let mut context = String::new();
        for delta in [
            "## He",
            "llo λ\n\n",
            "A **bold",
            " word** and \x60code\x60.\n",
            "~~~rust\nfn f() {\n\n",
            "    do_it();\n}\n~~~\n",
            "last\x1b",
            "",
        ] {
            let (next, display) = render_chunk(&context, delta);
            assert_eq!(visible(&display), terminal_text(delta));
            context = next;
        }
        assert!(context.is_empty());
    }

    #[test]
    fn streaming_never_clips_long_or_wide_lines() {
        let line = "界".repeat(2000);
        let (context, display) = render_chunk("prefix", &line);
        assert_eq!(visible(&display), line);
        assert!(context.len() <= 4096);
        let (_, display) = render_chunk(&context, "\nnext");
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
