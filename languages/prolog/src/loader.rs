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
    // Unit zero is reserved for in-memory source. Includes inherit their
    // enclosing unit. A canonical file gets one positive ID on first load.
    entries: Vec<(usize, Clause)>,
    completed: Vec<usize>,
    multifile: HashMap<usize, HashSet<String>>,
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
        let owner = self.loaded.len();
        let mut initializers = Vec::new();
        self.file(&path, owner, &mut initializers)?;
        self.complete(owner, initializers);
        Ok(())
    }
    fn file(&mut self, path: &Path, owner: usize, initializers: &mut Vec<Clause>) -> Result<()> {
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
        owner: usize,
        initializers: &mut Vec<Clause>,
    ) -> Result<()> {
        let mut chars = source.chars();
        while let Some(clause) = self
            .reader
            .next_clause(&mut chars)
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
                        self.multifile.entry(owner).or_default().insert(name);
                    }
                }
            }
            self.entries.push((owner, clause));
        }
        Ok(())
    }
    fn complete(&mut self, owner: usize, initializers: Vec<Clause>) {
        self.completed.push(owner);
        self.entries
            .extend(initializers.into_iter().map(|c| (owner, c)));
    }

    fn finish(self) -> Vec<Clause> {
        // With a single owning unit replacement is impossible, including
        // when textual includes contribute more clauses.
        if self.completed.len() <= 1 {
            return self.entries.into_iter().map(|(_, clause)| clause).collect();
        }
        // The last unit to finish wins unless every defining unit declared
        // the predicate multifile. Keep original order within the survivors.
        let mut rank = vec![0; self.loaded.len() + 1];
        for (index, owner) in self.completed.into_iter().enumerate() {
            rank[owner] = index;
        }
        let mut definitions = HashMap::new();
        for (owner, clause) in &self.entries {
            if let Some(k) = key(clause) {
                let declared = self
                    .multifile
                    .get(owner)
                    .is_some_and(|names| names.contains(&k));
                let (last, shared) = definitions.entry(k).or_insert((0, true));
                *last = (*last).max(rank[*owner]);
                *shared &= declared;
            }
        }
        self.entries
            .into_iter()
            .filter_map(|(owner, clause)| {
                let keep = key(&clause).is_none_or(|k| {
                    let (last, shared) = definitions[&k];
                    shared || last == rank[owner]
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
    let mut loader = Loader::default();
    let mut initializers = Vec::new();
    loader.text(source, &base, 0, &mut initializers)?;
    loader.complete(0, initializers);
    Ok(loader.finish())
}
