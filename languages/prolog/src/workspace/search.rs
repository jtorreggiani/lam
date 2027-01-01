//! Text discovery uses the same descriptor-relative file checks as writes.
//! Paths for matching are relative to the search root. Returned paths can
//! be passed directly to workspace_read, even for a nested search root.
use super::{atom, entries, read_text, resolve, DEFAULT_BYTES, FILE_BYTES};
use crate::{
    library::{domain_error, type_error},
    machine::{error_handling::MachineError, term::Term},
    Machine,
};
use globset::{GlobBuilder, GlobMatcher};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use regex::{Regex, RegexBuilder};
use std::{
    fmt::Write,
    fs::File,
    io,
    path::Path,
    time::{Duration, Instant},
};

const OUTPUT_BYTES: usize = 50 * 1024;
const MAX_ENTRIES: usize = 20_000;

fn number(m: &Machine, arg: &Term, min: usize, max: usize) -> Result<usize, MachineError> {
    match m.uf.resolve_ref(arg) {
        Term::Const(v) if (min as i64..=max as i64).contains(v) => Ok(*v as usize),
        v => Err(domain_error("workspace_range", v)),
    }
}

fn flag(m: &Machine, arg: &Term) -> Result<bool, MachineError> {
    match atom(m, arg)? {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(domain_error("boolean", arg)),
    }
}

fn prefix(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn read(path: &str, offset: usize, limit: usize) -> io::Result<String> {
    let (dir, leaf) = resolve(path, false)?;
    let (text, _) = read_text(&dir, leaf.unwrap(), FILE_BYTES)?
        .ok_or_else(|| io::Error::other("no such file"))?;
    let mut out = String::new();
    for (i, line) in text.split_inclusive('\n').skip(offset - 1).enumerate() {
        if i == limit || out.len() + line.len() > OUTPUT_BYTES {
            if i == 0 {
                out.push_str(prefix(line, OUTPUT_BYTES));
                out.push_str("\n[Long line clipped]");
            }
            write!(out, "\n[More text: use offset={}]", offset + i.max(1)).unwrap();
            break;
        }
        out.push_str(line);
    }
    if out.is_empty() && offset > 1 {
        return Err(io::Error::other("offset past end of file"));
    }
    Ok(out)
}

fn glob(pattern: &str) -> io::Result<GlobMatcher> {
    if pattern.is_empty() || pattern.len() > 1024 {
        return Err(io::Error::other("expected a glob of 1-1024 bytes"));
    }
    let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
    let pattern = if pattern.contains('/') {
        pattern.to_owned()
    } else {
        format!("**/{pattern}")
    };
    GlobBuilder::new(&pattern)
        .literal_separator(true)
        .build()
        .map(|g| g.compile_matcher())
        .map_err(io::Error::other)
}

struct Search<'a> {
    machine: &'a Machine,
    filter: GlobMatcher,
    grep: Option<(Regex, usize)>,
    remaining: usize,
    visited: usize,
    bytes: usize,
    deadline: Instant,
    out: String,
    stopped: bool,
    skipped: usize,
}

impl Search<'_> {
    fn full(&mut self) -> bool {
        self.stopped |= self.out.len() >= OUTPUT_BYTES
            || self.visited >= MAX_ENTRIES
            || self.bytes >= 64 * 1024 * 1024
            || Instant::now() >= self.deadline
            || (self.visited % 32 == 0 && crate::streams::interrupted(self.machine));
        self.stopped
    }

    fn file(&mut self, dir: &File, name: &str, path: &str, direct: bool) -> io::Result<()> {
        let Some((regex, context)) = &self.grep else {
            if self.remaining == 0 {
                self.stopped = true;
                return Ok(());
            }
            writeln!(self.out, "{path}").unwrap();
            self.remaining -= 1;
            return Ok(());
        };
        let text = match read_text(dir, name, FILE_BYTES) {
            Ok(Some((s, _))) => s,
            Err(e) if direct => return Err(e),
            Ok(None) if direct => return Err(io::Error::other("no such file")),
            _ => {
                self.skipped += 1;
                return Ok(());
            }
        };
        self.bytes += text.len();
        // Merge overlapping context windows without indexing the entire file.
        let mut before = std::collections::VecDeque::new();
        let mut through = 0;
        for (i, line) in text.lines().enumerate() {
            let n = i + 1;
            let hit = regex.is_match(line);
            if hit {
                if self.remaining == 0 {
                    self.stopped = true;
                    break;
                }
                self.remaining -= 1;
                through = n + context;
                for (index, previous) in before.drain(..) {
                    writeln!(self.out, "{path}-{index}- {previous}").unwrap();
                }
            }
            let clipped = prefix(line, 500);
            let display = if clipped.len() < line.len() {
                format!("{clipped}…")
            } else {
                clipped.to_owned()
            };
            if n <= through {
                let sep = if hit { ':' } else { '-' };
                writeln!(self.out, "{path}{sep}{n}{sep} {display}").unwrap();
            } else if *context > 0 {
                if before.len() == *context {
                    before.pop_front();
                }
                before.push_back((n, display));
            }
            if self.out.len() >= OUTPUT_BYTES
                || (i % 1024 == 0
                    && (Instant::now() >= self.deadline
                        || crate::streams::interrupted(self.machine)))
            {
                self.stopped = true;
                break;
            }
        }
        Ok(())
    }

    fn walk(
        &mut self,
        dir: File,
        root: &Path,
        path: &Path,
        rules: &mut Vec<Gitignore>,
    ) -> io::Result<()> {
        if rules.len() >= 64 {
            self.skipped += 1;
            return Ok(());
        }
        let mut builder = GitignoreBuilder::new(path);
        if let Some((text, _)) = read_text(&dir, ".gitignore", DEFAULT_BYTES)? {
            for line in text.lines() {
                builder.add_line(None, line).map_err(io::Error::other)?;
            }
        }
        rules.push(builder.build().map_err(io::Error::other)?);
        for name in entries(self.machine, &dir, MAX_ENTRIES)? {
            if self.full() {
                break;
            }
            self.visited += 1;
            let directory = name.ends_with('/');
            let name = name.trim_end_matches('/');
            let child = path.join(name);
            if rules
                .iter()
                .rev()
                .map(|r| r.matched(&child, directory))
                .find(|m| !m.is_none())
                .is_some_and(|m| m.is_ignore())
            {
                continue;
            }
            let display = child.to_str().unwrap();
            if directory {
                let (sub, _) = resolve(display, true)?;
                self.walk(sub, root, &child, rules)?;
            } else if self.filter.is_match(child.strip_prefix(root).unwrap()) {
                self.file(&dir, name, display, false)?;
            }
        }
        rules.pop();
        Ok(())
    }

    fn run(mut self, path: &str) -> io::Result<String> {
        let root = if path == "." {
            Path::new("")
        } else {
            Path::new(path)
        };
        match resolve(path, true) {
            Ok((dir, _)) => self.walk(dir, root, root, &mut Vec::new())?,
            Err(e) if self.grep.is_some() && e.kind() == io::ErrorKind::NotADirectory => {
                let (dir, leaf) = resolve(path, false)?;
                let name = leaf.unwrap();
                if self.filter.is_match(name) {
                    self.file(&dir, name, path, true)?;
                }
            }
            Err(e) => return Err(e),
        }
        if self.out.is_empty() && !self.stopped {
            self.out.push_str("No matches.\n");
        }
        if self.stopped {
            self.out.truncate(prefix(&self.out, OUTPUT_BYTES).len());
            self.out
                .push_str("\n[Results truncated. Narrow the search or raise the limit.]");
        }
        if self.skipped > 0 {
            write!(
                self.out,
                "\n[Skipped {} unreadable or restricted entries]",
                self.skipped
            )
            .unwrap();
        }
        Ok(self.out)
    }
}

pub(super) fn execute(
    m: &Machine,
    name: &str,
    path: &str,
    args: &[Term],
) -> Result<io::Result<String>, MachineError> {
    if name == "workspace_read" {
        return Ok(read(
            path,
            number(m, &args[1], 1, FILE_BYTES)?,
            number(m, &args[2], 1, 2000)?,
        ));
    }
    let limit = number(m, &args[2], 1, 2000)?;
    let (pattern, grep) = match m.uf.resolve_ref(&args[1]) {
        Term::Str(s) if s.as_ref() == "ls" => {
            return Ok((|| {
                let (dir, _) = resolve(path, true)?;
                let names = entries(m, &dir, MAX_ENTRIES)?;
                let mut out = String::new();
                for (i, name) in names.iter().enumerate() {
                    if i == limit || out.len() + name.len() > OUTPUT_BYTES {
                        write!(out, "[Showing {i} of {} entries]", names.len()).unwrap();
                        break;
                    }
                    writeln!(out, "{name}").unwrap();
                }
                Ok(out)
            })())
        }
        Term::Compound(f, a) if f.as_ref() == "find" && a.len() == 1 => (atom(m, &a[0])?, None),
        Term::Compound(f, a) if f.as_ref() == "grep" && a.len() == 5 => {
            let pat = atom(m, &a[0])?;
            if pat.is_empty() || pat.len() > 4096 {
                return Ok(Err(io::Error::other("expected a pattern of 1-4096 bytes")));
            }
            let pat = if flag(m, &a[3])? {
                regex::escape(pat)
            } else {
                pat.to_owned()
            };
            let re = RegexBuilder::new(&pat)
                .case_insensitive(flag(m, &a[2])?)
                .size_limit(2 * 1024 * 1024)
                .build();
            let re = match re {
                Ok(re) => re,
                Err(e) => return Ok(Err(io::Error::other(e))),
            };
            (atom(m, &a[1])?, Some((re, number(m, &a[4], 0, 20)?)))
        }
        v => return Err(type_error("workspace_query", v)),
    };
    Ok(glob(pattern).and_then(|filter| {
        Search {
            machine: m,
            filter,
            grep,
            remaining: limit,
            visited: 0,
            bytes: 0,
            deadline: Instant::now() + Duration::from_secs(5),
            out: String::new(),
            stopped: false,
            skipped: 0,
        }
        .run(path)
    }))
}
