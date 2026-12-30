//! Bounded, directory-relative text operations for trusted Prolog programs
//! handling untrusted paths. Ordinary open/4 retains its normal semantics.
use crate::{
    library::{domain_error, error, instantiation, type_error},
    machine::{error_handling::MachineError, term::Term},
    streams::helpers::make_list,
    Machine,
};
use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
    sync::atomic::{AtomicUsize, Ordering},
};

const MAX_BYTES: usize = 64 * 1024;
const MAX_ENTRIES: usize = 256;

pub(crate) fn supported(name: &str, arity: usize) -> bool {
    matches!(
        (name, arity),
        ("workspace_file" | "workspace_list", 2) | ("workspace_write", 3)
    )
}

fn allowed(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.starts_with('.')
        && name.trim() == name
        && !name.contains([
            '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
            '\u{2068}', '\u{2069}',
        ])
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && ![".pem", ".key", ".p12", ".pfx", ".env"]
            .iter()
            .any(|s| lower.ends_with(s))
        && !matches!(
            lower.as_str(),
            "id_rsa" | "id_ed25519" | "credentials" | "credentials.json"
        )
}

// Open each component relative to its already opened parent. A symlink
// anywhere in a path must never redirect a subsequent read or write.
fn resolve(path: &str, directory: bool) -> io::Result<(File, Option<&str>)> {
    if path.is_empty() || (!directory && path.ends_with('/')) {
        return Err(io::Error::other("expected a relative path"));
    }
    let mut dir = File::open(".")?;
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        if part == Component::CurDir {
            continue;
        }
        let Component::Normal(name) = part else {
            return Err(io::Error::other("path leaves workspace"));
        };
        let name = name
            .to_str()
            .filter(|s| allowed(s))
            .ok_or_else(|| io::Error::other("restricted path"))?;
        if parts.peek().is_none() && !directory {
            return Ok((dir, Some(name)));
        }
        dir = fs::openat(
            &dir,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?
        .into();
    }
    if !directory {
        return Err(io::Error::other("expected file path"));
    }
    Ok((dir, None))
}

fn entries(path: &str) -> io::Result<Vec<String>> {
    let (dir, _) = resolve(path, true)?;
    let mut names = Vec::new();
    for entry in Dir::read_from(&dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if !allowed(name) {
            continue;
        }
        match entry.file_type() {
            FileType::Directory => names.push(format!("{name}/")),
            FileType::RegularFile => names.push(name.to_owned()),
            _ => continue,
        }
        if names.len() > MAX_ENTRIES {
            return Err(io::Error::other(
                "more than 256 entries; choose a subdirectory",
            ));
        }
    }
    names.sort();
    Ok(names)
}

fn snapshot(dir: &File, name: &str) -> io::Result<Option<(String, u32)>> {
    let stat = match fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        result => result?,
    };
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(io::Error::other(
            "expected a regular file, not a directory, device or symlink",
        ));
    }
    let file: File = fs::openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?
    .into();
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::Error::other(
            "expected a regular file without hard links",
        ));
    }
    let mut text = String::new();
    file.take((MAX_BYTES + 1) as u64)
        .read_to_string(&mut text)?;
    validate(&text)?;
    Ok(Some((text, meta.mode() & 0o777)))
}

fn validate(text: &str) -> io::Result<()> {
    if text.len() > MAX_BYTES || text.contains('\0') {
        return Err(io::Error::other(
            "expected UTF-8 text up to 64 KiB without NUL",
        ));
    }
    Ok(())
}

fn write(path: &str, expected: Option<&str>, content: &str) -> io::Result<()> {
    validate(content)?;
    let (dir, name) = resolve(path, false)?;
    let name = name.unwrap();
    let current = snapshot(&dir, name)?;
    if current.as_ref().map(|(s, _)| s.as_str()) != expected {
        return Err(io::Error::other(
            "file changed since preview; read it again",
        ));
    }
    if let Some((_, mode)) = &current {
        if mode & 0o222 == 0 {
            return Err(io::Error::other("file is read-only"));
        }
    }
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let tmp = format!(
        ".lam-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let mut file: File = fs::openat(
        &dir,
        tmp.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?
    .into();
    let mut commit = || -> io::Result<()> {
        file.write_all(content.as_bytes())?;
        if let Some((_, mode)) = &current {
            fs::fchmod(&file, Mode::from_raw_mode(*mode as _))?;
        }
        file.sync_all()?;
        if current.is_some() {
            // Check once more after the temporary file has reached disk.
            if snapshot(&dir, name)? != current {
                return Err(io::Error::other("file changed during save"));
            }
            fs::renameat(&dir, tmp.as_str(), &dir, name)?;
        } else {
            // Create without replacing a file that appeared during staging.
            fs::linkat(&dir, tmp.as_str(), &dir, name, AtFlags::empty())?;
        }
        Ok(())
    };
    let result = commit();
    if current.is_none() || result.is_err() {
        let _ = fs::unlinkat(&dir, tmp.as_str(), AtFlags::empty());
    }
    result
}

fn atom<'a>(m: &'a Machine, t: &'a Term) -> Result<&'a str, MachineError> {
    match m.uf.resolve_ref(t) {
        Term::Str(s) => Ok(s),
        Term::Var(_) => Err(instantiation()),
        t => Err(type_error("atom", t)),
    }
}

pub(crate) fn execute(m: &mut Machine, name: &str, args: &[Term]) -> Result<(), MachineError> {
    let path = atom(m, &args[0])?;
    let exception = |e: io::Error| {
        error(Term::compound(
            "workspace_error",
            vec![Term::str(e.to_string())],
        ))
    };
    let value = match name {
        "workspace_list" => {
            let names = entries(path).map_err(exception)?;
            make_list(m, names.into_iter().map(Term::str), Term::str("[]"))?
        }
        "workspace_file" => {
            let (dir, name) = resolve(path, false).map_err(exception)?;
            match snapshot(&dir, name.unwrap()).map_err(exception)? {
                Some((s, _)) => Term::compound("text", vec![Term::str(s)]),
                None => Term::str("missing"),
            }
        }
        "workspace_write" => {
            let expected = match m.uf.resolve_ref(&args[1]) {
                Term::Str(s) if s.as_ref() == "missing" => None,
                Term::Compound(f, a) if f.as_ref() == "text" && a.len() == 1 => {
                    Some(atom(m, &a[0])?)
                }
                t => return Err(domain_error("file_snapshot", t)),
            };
            return write(path, expected, atom(m, &args[2])?).map_err(exception);
        }
        _ => unreachable!(),
    };
    m.unify(&args[1], &value)
}
