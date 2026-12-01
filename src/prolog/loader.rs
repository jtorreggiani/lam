//! Compile-time source loading. Includes share their owner's compilation unit;
//! ensure_loaded introduces a separately owned unit, loaded once by canonical path.
use super::{
    ast::{Clause, Term},
    parser::SourceReader,
};
use std::{
    collections::{HashMap, HashSet},
    error::Error,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Default)]
struct Loader {
    reader: SourceReader,
    loaded: HashSet<PathBuf>,
    active: Vec<PathBuf>,
    entries: Vec<(PathBuf, Clause)>,
    owners: HashMap<String, PathBuf>,
    multifile: HashSet<(PathBuf, String)>,
}
fn key(clause: &Clause) -> Option<String> {
    let head = match clause {
        Clause::Fact { head } | Clause::Rule { head, .. } => head,
        _ => return None,
    };
    match head {
        Term::Atom(n) => Some(format!("{n}/0")),
        Term::Compound(n, a) => Some(format!("{n}/{}", a.len())),
        _ => None,
    }
}
fn indicators(term: &Term, output: &mut Vec<String>) {
    match term {
        Term::Compound(f, a) if f == "/" && a.len() == 2 => {
            if let (Term::Atom(n), Term::Number(arity)) = (&a[0], &a[1]) {
                if *arity >= 0 {
                    output.push(format!("{n}/{arity}"));
                }
            }
        }
        Term::Compound(f, a) if f == "," && a.len() == 2 => {
            for t in a {
                indicators(t, output);
            }
        }
        _ => {} // The runtime declaration validator reports invalid indicators.
    }
}
impl Loader {
    fn resolve(base: &Path, name: &str) -> Result<PathBuf> {
        let path = base.join(name);
        let path = if !path.exists() && path.extension().is_none() {
            path.with_extension("pl")
        } else {
            path
        };
        path.canonicalize()
            .map_err(|e| format!("Cannot load {}: {e}", path.display()).into())
    }
    fn unit(&mut self, path: PathBuf) -> Result<()> {
        if !self.loaded.insert(path.clone()) {
            return Ok(());
        }
        let mut initializers = Vec::new();
        self.file(&path, &path, &mut initializers)?;
        // Completion of a source unit replaces earlier non-multifile definitions.
        for (owner, clause) in &self.entries {
            if owner == &path {
                if let Some(k) = key(clause) {
                    self.owners.insert(k, path.clone());
                }
            }
        }
        self.entries
            .extend(initializers.into_iter().map(|c| (path.clone(), c)));
        Ok(())
    }
    fn file(&mut self, path: &Path, owner: &Path, initializers: &mut Vec<Clause>) -> Result<()> {
        if self.active.iter().any(|p| p == path) {
            return Err(format!("Recursive include: {}", path.display()).into());
        }
        if self.active.len() >= 128 {
            return Err("Source nesting limit exceeded (128)".into());
        }
        let source = std::fs::read_to_string(path)
            .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        self.active.push(path.into());
        let result = self.text(
            &source,
            path.parent().unwrap_or(Path::new(".")),
            owner,
            initializers,
        );
        self.active.pop();
        result.map_err(|e| format!("{}: {e}", path.display()).into())
    }
    fn text(
        &mut self,
        source: &str,
        base: &Path,
        owner: &Path,
        initializers: &mut Vec<Clause>,
    ) -> Result<()> {
        let chars: Vec<_> = source.chars().collect();
        let mut pos = 0;
        while let Some(clause) = self
            .reader
            .next_clause(&chars, &mut pos)
            .map_err(|e| format!("Parse error: {e:?}"))?
        {
            if let Clause::Declaration {
                goal: Term::Compound(f, a),
            } = &clause
            {
                if matches!(f.as_str(), "include" | "ensure_loaded") && a.len() == 1 {
                    let Term::Atom(name) = &a[0] else {
                        return Err(format!("{f}/1 expects a source-file atom").into());
                    };
                    let path = Self::resolve(base, name)?;
                    if f == "include" {
                        self.file(&path, owner, initializers)?;
                    } else {
                        self.unit(path)?;
                    }
                    continue;
                }
                if f == "initialization" && a.len() == 1 {
                    initializers.push(clause);
                    continue;
                }
                if f == "multifile" && a.len() == 1 {
                    let mut names = Vec::new();
                    indicators(&a[0], &mut names);
                    for name in names {
                        self.multifile.insert((owner.into(), name));
                    }
                }
            }
            self.entries.push((owner.into(), clause));
        }
        Ok(())
    }
    fn finish(self) -> Vec<Clause> {
        let mut all_multifile = HashMap::new();
        for (owner, clause) in &self.entries {
            if let Some(k) = key(clause) {
                let declared = self.multifile.contains(&(owner.clone(), k.clone()));
                all_multifile
                    .entry(k)
                    .and_modify(|v| *v &= declared)
                    .or_insert(declared);
            }
        }
        self.entries
            .into_iter()
            .filter_map(|(owner, clause)| {
                let keep = key(&clause).is_none_or(|k| {
                    all_multifile[&k] || self.owners.get(&k).is_none_or(|o| o == &owner)
                });
                keep.then_some(clause)
            })
            .collect()
    }
}
pub(crate) fn load_file(path: &Path) -> Result<Vec<Clause>> {
    let mut loader = Loader::default();
    loader.unit(path.canonicalize()?)?;
    Ok(loader.finish())
}
pub(crate) fn load_text(source: &str) -> Result<Vec<Clause>> {
    let base = std::env::current_dir()?;
    let owner = base.join("<memory>");
    let mut loader = Loader::default();
    let mut initializers = Vec::new();
    loader.text(source, &base, &owner, &mut initializers)?;
    for (o, c) in &loader.entries {
        if o == &owner {
            if let Some(k) = key(c) {
                loader.owners.insert(k, owner.clone());
            }
        }
    }
    loader
        .entries
        .extend(initializers.into_iter().map(|c| (owner.clone(), c)));
    Ok(loader.finish())
}
