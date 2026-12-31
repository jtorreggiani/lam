//! Private per-user JSON journals. Callers define the metadata, checkpoint
//! and event formats. Serialize updates and reject stale revisions.
use super::{atom, from_json, invalid, to_json, Machine, Result, Term};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub(super) fn supported(name: &str, arity: usize) -> bool {
    matches!(
        (name, arity),
        ("current_directory", 1)
            | ("journal_list", 3)
            | ("journal_read", 3)
            | ("journal_update", 6)
            | ("journal_delete", 3)
            | ("journal_export", 4)
            | ("journal_prune", 3)
    )
}

fn directory(collection: &str) -> io::Result<PathBuf> {
    if collection.is_empty()
        || !collection
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(io::Error::other("invalid collection"));
    }
    let mut dir = std::env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("missing home"))?;
    for component in [".lam", "agent", collection] {
        dir.push(component);
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.permissions().mode() & 0o022 != 0 {
            return Err(io::Error::other("unsafe journal directory"));
        }
    }
    Ok(dir)
}

fn valid(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn new_id() -> io::Result<String> {
    let mut bytes = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(format!("{:016x}", u64::from_ne_bytes(bytes)))
}

fn load(path: &Path) -> io::Result<Value> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::Error::other("invalid journal file"));
    }
    let doc: Value = serde_json::from_reader(io::BufReader::new(File::open(path)?))?;
    if doc["version"] != 1
        || !doc["events"].is_array()
        || !doc["metadata"].is_object()
        || doc["revision"].as_i64().unwrap_or(0) < 1
    {
        return Err(io::Error::other("invalid journal"));
    }
    Ok(doc)
}

fn entries(dir: &Path, query: &str) -> io::Result<Vec<(std::time::SystemTime, Value)>> {
    let mut rows = Vec::new();
    let query = query.to_lowercase();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| valid(s))
        else {
            continue;
        };
        if path.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let Ok(mut doc) = load(&path) else { continue };
        if !query.is_empty()
            && ![&doc["metadata"], &doc["events"]]
                .iter()
                .any(|v| v.to_string().to_lowercase().contains(&query))
        {
            continue;
        }
        rows.push((
            path.metadata()?.modified()?,
            json!([id, doc["metadata"].take()]),
        ));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    Ok(rows)
}

// Retention is opt-in. Hold the same lock as writers from selection through
// deletion so a concurrently updated journal never expires from a stale list.
fn prune(dir: &Path, days: u64, maximum: u64) -> io::Result<()> {
    let lock = File::open(dir)?;
    lock.lock()?;
    for (index, (modified, row)) in entries(dir, "")?.into_iter().enumerate() {
        let age = modified.elapsed().unwrap_or_default().as_secs() / 86400;
        if (days > 0 && age >= days) || (maximum > 0 && index as u64 >= maximum) {
            let id = row[0].as_str().unwrap();
            fs::remove_file(dir.join(format!("{id}.json")))?;
        }
    }
    Ok(())
}

fn private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
}

fn update(
    dir: &Path,
    id: &str,
    revision: Value,
    metadata: Value,
    mut change: Value,
    delete: bool,
) -> io::Result<String> {
    let lock = File::open(dir)?;
    lock.lock()?;
    let create = id == "new" && !delete && revision == 0;
    let id = if create { new_id()? } else { id.to_owned() };
    let path = dir.join(format!("{id}.json"));
    let mut doc = if create && !path.try_exists()? {
        json!({"version":1, "revision":0, "events":[]})
    } else {
        load(&path)?
    };
    let Some(next) = revision
        .as_i64()
        .and_then(|n| n.checked_add(1))
        .filter(|_| revision == doc["revision"])
    else {
        return Err(io::Error::other("stale journal revision"));
    };
    if delete {
        fs::remove_file(path)?;
        return Ok(id);
    }
    if !metadata.is_object() {
        return Err(io::Error::other("invalid metadata"));
    }
    doc["revision"] = json!(next);
    doc["metadata"] = metadata;
    if change["state"].is_object() {
        doc["state"] = change["state"].take();
    }
    let events = change["events"]
        .as_array_mut()
        .ok_or_else(|| io::Error::other("missing events"))?;
    doc["events"].as_array_mut().unwrap().append(events);
    let tmp = dir.join(format!(".{}.tmp", new_id()?));
    let mut file = private_file(&tmp)?;
    let result = (|| {
        file.write_all(&serde_json::to_vec(&doc)?)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result?;
    Ok(id)
}

pub(super) fn execute(m: &mut Machine, name: &str, a: &[Term]) -> Result<()> {
    let err = |e: io::Error| invalid(&e.to_string());
    if name == "current_directory" {
        let path = std::env::current_dir()
            .map_err(err)?
            .into_os_string()
            .into_string()
            .map_err(|_| invalid("non-UTF8 directory"))?;
        return m.unify(&a[0], &Term::str(path));
    }
    let dir = directory(&atom(m, &a[0])?).map_err(err)?;
    if name == "journal_prune" {
        let limit = |term: &Term| {
            to_json(m, term, 0)?
                .as_u64()
                .ok_or_else(|| invalid("invalid retention limit"))
        };
        return prune(&dir, limit(&a[1])?, limit(&a[2])?).map_err(err);
    }
    let key = atom(m, &a[1])?;
    if name != "journal_list" && !valid(&key) && !(name == "journal_update" && key == "new") {
        return Err(invalid("invalid journal id"));
    }
    let value = match name {
        "journal_list" => Value::Array(
            entries(&dir, &key)
                .map_err(err)?
                .into_iter()
                .map(|r| r.1)
                .collect(),
        ),
        "journal_read" => load(&dir.join(format!("{key}.json"))).map_err(err)?,
        "journal_export" => {
            let text = atom(m, &a[2])?;
            let path = dir.join(format!("{key}-{}.md", new_id().map_err(err)?));
            private_file(&path)
                .and_then(|mut f| f.write_all(text.as_bytes()))
                .map_err(err)?;
            Value::String(path.to_string_lossy().into_owned())
        }
        "journal_delete" => {
            update(
                &dir,
                &key,
                to_json(m, &a[2], 0)?,
                Value::Null,
                Value::Null,
                true,
            )
            .map_err(err)?;
            return Ok(());
        }
        _ => {
            let id = update(
                &dir,
                &key,
                to_json(m, &a[2], 0)?,
                to_json(m, &a[3], 0)?,
                to_json(m, &a[4], 0)?,
                false,
            )
            .map_err(err)?;
            Value::String(id)
        }
    };
    let result = from_json(m, value, 0)?;
    m.unify(a.last().unwrap(), &result)
}
