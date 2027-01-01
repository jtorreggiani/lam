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

const DEFAULT_BYTES: usize = 64 * 1024;
const FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;

#[cfg(feature = "search")]
mod search;

pub(crate) fn supported(name: &str, arity: usize) -> bool {
    #[cfg(feature = "search")]
    if arity == 4 && matches!(name, "workspace_read" | "workspace_search") {
        return true;
    }
    matches!(
        (name, arity),
        ("workspace_list", 2)
            | ("workspace_file", 2 | 3)
            | ("workspace_write", 3 | 4)
            | ("workspace_move", 3)
    )
}

fn allowed(name: &str, regular_file: bool) -> bool {
    // Git ignore rules are already read by the directory walker. Never
    // allow the exception to authorize traversal through a dot directory.
    if regular_file && name == ".gitignore" {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    !name.starts_with('.')
        && name.trim() == name
        && !name.contains(['\\', ':'])
        && !name.chars().any(crate::text::hidden_control)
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
    resolve_with(path, directory, false)
}

fn resolve_with(path: &str, directory: bool, create: bool) -> io::Result<(File, Option<&str>)> {
    if path.is_empty() || (!directory && path.ends_with('/')) {
        return Err(io::Error::other("expected a relative path"));
    }
    // Validate the entire path before looking up or creating any parents.
    let mut parts = Vec::new();
    for part in Path::new(path).components() {
        if part == Component::CurDir {
            continue;
        }
        let Component::Normal(name) = part else {
            return Err(io::Error::other("path leaves workspace"));
        };
        let name = name
            .to_str()
            .ok_or_else(|| io::Error::other("restricted path"))?;
        parts.push(name);
    }
    let leaf = if directory {
        None
    } else {
        Some(
            parts
                .pop()
                .ok_or_else(|| io::Error::other("expected file path"))?,
        )
    };
    if leaf.is_some_and(|name| !allowed(name, true)) {
        return Err(io::Error::other("restricted path"));
    }
    for name in &parts {
        if !allowed(name, false) {
            // Direct grep first probes its target as a directory.
            if allowed(name, true) {
                return Err(io::ErrorKind::NotADirectory.into());
            }
            return Err(io::Error::other("restricted path"));
        }
    }
    let mut dir = File::open(".")?;
    for name in parts {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let open = || fs::openat(&dir, name, flags, Mode::empty());
        dir = match open() {
            Err(rustix::io::Errno::NOENT) if create => {
                match fs::mkdirat(&dir, name, Mode::from_raw_mode(0o700)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => (),
                    Err(e) => return Err(e.into()),
                }
                open()?
            }
            result => result?,
        }
        .into();
    }
    Ok((dir, leaf))
}

fn entries(m: &Machine, dir: &File, max: usize) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for (index, entry) in Dir::read_from(dir)?.enumerate() {
        if index % 256 == 0 && crate::streams::interrupted(m) {
            return Err(io::Error::other("cancelled"));
        }
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if !allowed(name, entry.file_type() == FileType::RegularFile) {
            continue;
        }
        match entry.file_type() {
            FileType::Directory => names.push(format!("{name}/")),
            FileType::RegularFile => names.push(name.to_owned()),
            _ => continue,
        }
        if names.len() > max {
            return Err(io::Error::other(format!(
                "more than {max} entries; choose a subdirectory"
            )));
        }
    }
    names.sort();
    Ok(names)
}

fn read_text(dir: &File, name: &str, max: usize) -> io::Result<Option<(String, u32)>> {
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
    if meta.len() > max as u64 {
        return Err(io::Error::other(format!("file exceeds {max} bytes")));
    }
    let mut text = String::new();
    file.take((max + 1) as u64).read_to_string(&mut text)?;
    validate(&text, max)?;
    Ok(Some((text, meta.mode() & 0o777)))
}

fn validate(text: &str, max: usize) -> io::Result<()> {
    if text.len() > max || text.contains('\0') {
        return Err(io::Error::other(format!(
            "expected UTF-8 text up to {max} bytes without NUL"
        )));
    }
    Ok(())
}

fn write(path: &str, expected: Option<&str>, content: &str, max: usize) -> io::Result<()> {
    validate(content, max)?;
    let (dir, name) = resolve_with(path, false, expected.is_none())?;
    let name = name.unwrap();
    let current = read_text(&dir, name, max)?;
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
            if read_text(&dir, name, max)? != current {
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

// Refuse collisions in the rename syscall itself, even if another writer
// creates the destination between preview and approval.
#[cfg(target_os = "macos")]
fn rename_new(from: &File, old: &str, to: &File, new: &str) -> io::Result<()> {
    use std::{ffi::CString, os::fd::AsRawFd};
    let old = CString::new(old)?;
    let new = CString::new(new)?;
    // SAFETY: both directory handles and NUL-terminated names live through
    // this call. The OS does not retain either pointer.
    let rc = unsafe {
        libc::renameatx_np(
            from.as_raw_fd(),
            old.as_ptr(),
            to.as_raw_fd(),
            new.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn rename_new(from: &File, old: &str, to: &File, new: &str) -> io::Result<()> {
    fs::renameat_with(from, old, to, new, fs::RenameFlags::NOREPLACE)?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
fn rename_new(_: &File, _: &str, _: &File, _: &str) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "exclusive rename unavailable",
    ))
}

fn move_file(source: &str, destination: &str, expected: &str) -> io::Result<()> {
    let (from, old) = resolve(source, false)?;
    let (to, new) = resolve(destination, false)?;
    let (old, new) = (old.unwrap(), new.unwrap());
    let Some((current, mode)) = read_text(&from, old, FILE_BYTES)? else {
        return Err(io::Error::other("source file missing"));
    };
    if current != expected {
        return Err(io::Error::other("source changed since preview"));
    }
    if mode & 0o222 == 0 {
        return Err(io::Error::other("file is read-only"));
    }
    rename_new(&from, old, &to, new)?;
    if !matches!(
        fs::statat(&from, old, AtFlags::SYMLINK_NOFOLLOW),
        Err(rustix::io::Errno::NOENT)
    ) || !matches!(read_text(&to, new, FILE_BYTES), Ok(Some((s, _))) if s == expected)
    {
        return Err(io::Error::other(
            "rename ran but verification failed; inspect both paths",
        ));
    }
    Ok(())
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
    let max = match (name, args.len()) {
        ("workspace_file", 3) | ("workspace_write", 4) => {
            match m.uf.resolve_ref(args.last().unwrap()) {
                Term::Const(n) if (1..=FILE_BYTES as i64).contains(n) => *n as usize,
                v => return Err(domain_error("workspace_size", v)),
            }
        }
        _ => DEFAULT_BYTES,
    };
    let exception = |e: io::Error| {
        error(Term::compound(
            "workspace_error",
            vec![Term::str(e.to_string())],
        ))
    };
    if crate::streams::interrupted(m) {
        return Err(exception(io::Error::other("cancelled")));
    }
    let value = match name {
        "workspace_move" => {
            return move_file(path, atom(m, &args[1])?, atom(m, &args[2])?).map_err(exception);
        }
        #[cfg(feature = "search")]
        "workspace_read" | "workspace_search" => {
            let result = search::execute(m, name, path, args)?;
            if crate::streams::interrupted(m) {
                return Err(exception(io::Error::other("cancelled")));
            }
            return m.unify(&args[3], &Term::str(result.map_err(exception)?));
        }
        "workspace_list" => {
            let (dir, _) = resolve(path, true).map_err(exception)?;
            let names = entries(m, &dir, MAX_ENTRIES).map_err(exception)?;
            make_list(m, names.into_iter().map(Term::str), Term::str("[]"))?
        }
        "workspace_file" => {
            let state = match resolve(path, false) {
                Ok((dir, name)) => read_text(&dir, name.unwrap(), max).map_err(exception)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(exception(e)),
            };
            match state {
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
            return write(path, expected, atom(m, &args[2])?, max).map_err(exception);
        }
        _ => unreachable!(),
    };
    m.unify(&args[1], &value)
}
