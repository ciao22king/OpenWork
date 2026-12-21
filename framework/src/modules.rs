//! Loading a program made of several `.ow` files.
//!
//! `import "lib/util.ow" as util` at the top level of a file brings another
//! file in under the alias `util`; its top-level variables and functions are
//! reached as `util.name` and `util.name(...)`. Paths are relative to the
//! importing file, never to the working directory, so a project folder can
//! move as a whole. Every module runs once, dependencies first, however
//! many files import it. Cycles are an error that shows the chain.
//!
//! The graph this builds is also the shape a future single-file bundle
//! needs: a list of modules with their sources, imports and execution
//! order, independent of where the sources came from.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use crate::parser::{self, ImportBinding, ModuleExports, Statement};
use crate::{lexer, Error};

/// Most modules one program may pull in, entry file included.
const MAX_MODULES: usize = 256;
/// Deepest import chain, entry file included.
const MAX_IMPORT_DEPTH: usize = 32;
/// Largest single source file, and largest total across the graph. The
/// per-file bound matches the other 10 MB text limits in the language.
const MAX_SOURCE_BYTES: usize = 10_000_000;
const MAX_TOTAL_SOURCE_BYTES: usize = 16_000_000;

/// One loaded `.ow` file.
pub(crate) struct Module {
    /// How errors name this file: the path it was reached by.
    pub(crate) name: String,
    /// Kept with the graph so a future single-file bundle can embed module
    /// sources without re-reading them from disk.
    #[allow(dead_code)]
    pub(crate) source: String,
    pub(crate) statements: Vec<Statement>,
    pub(crate) imports: Vec<ImportBinding>,
    pub(crate) exports: ModuleExports,
    /// Canonical path of the file, when it came from one. Sessions use it
    /// to run an imported module once however it is reached again.
    pub(crate) identity: Option<PathBuf>,
}

/// A whole program: every module, the entry module, and the order modules
/// run in (dependencies first, entry last).
pub(crate) struct ProgramGraph {
    pub(crate) modules: Vec<Module>,
    pub(crate) entry: usize,
    pub(crate) order: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadState {
    Loading,
    Done,
}

struct Loader {
    /// Sources of a single-file bundle, by normalized relative path.
    /// `None` loads modules from disk as usual.
    embedded: Option<HashMap<String, String>>,
    modules: Vec<Module>,
    states: Vec<LoadState>,
    by_identity: HashMap<PathBuf, usize>,
    stack: Vec<usize>,
    order: Vec<usize>,
    total_bytes: usize,
}

/// Load a program from an entry source whose imports resolve against
/// `base_dir`. `name` is how errors name the entry file.
pub(crate) fn load(
    source: &str,
    name: &str,
    base_dir: &Path,
    identity: Option<PathBuf>,
) -> Result<ProgramGraph, Error> {
    let mut loader = Loader {
        embedded: None,
        modules: Vec::new(),
        states: Vec::new(),
        by_identity: HashMap::new(),
        stack: Vec::new(),
        order: Vec::new(),
        total_bytes: 0,
    };
    let entry = loader.load_source(source, name, base_dir, identity, 1)?;
    // Validation runs after the whole graph is known, so a module can be
    // checked against the real exports of everything it imports.
    let all_exports: Vec<ModuleExports> = loader
        .modules
        .iter()
        .map(|module| ModuleExports {
            variables: module.exports.variables.clone(),
            functions: module.exports.functions.clone(),
        })
        .collect();
    for module in &loader.modules {
        parser::validate_module(&module.statements, &module.imports, &all_exports)
            .map_err(|error| error.in_source(&module.name))?;
    }
    Ok(ProgramGraph {
        modules: loader.modules,
        entry,
        order: loader.order,
    })
}

/// Load a program whose modules come from an in-memory bundle instead of
/// disk: the shape a compiled single-file app carries. `files` maps
/// normalized relative paths (`main.ow`, `lib/util.ow`) to sources;
/// imports resolve against the importing module's folder inside the
/// bundle and may not leave it. Error names are the bundle paths, so a
/// failure points at the original file and line.
pub(crate) fn load_embedded(
    files: &[(String, String)],
    entry: &str,
) -> Result<ProgramGraph, Error> {
    let mut map: HashMap<String, String> = HashMap::new();
    for (name, source) in files {
        let name = normalize_virtual(name).ok_or_else(|| {
            Error::new(
                0,
                format!("embedded file name `{name}` is not a relative path"),
            )
        })?;
        if map.insert(name.clone(), source.clone()).is_some() {
            return Err(Error::new(
                0,
                format!("embedded file `{name}` appears twice"),
            ));
        }
    }
    let entry = normalize_virtual(entry).ok_or_else(|| {
        Error::new(
            0,
            format!("embedded entry `{entry}` is not a relative path"),
        )
    })?;
    let source = map
        .get(&entry)
        .cloned()
        .ok_or_else(|| Error::new(0, format!("embedded entry `{entry}` is missing")))?;
    let base_dir = Path::new(&entry)
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .to_path_buf();
    let mut loader = Loader {
        embedded: Some(map),
        modules: Vec::new(),
        states: Vec::new(),
        by_identity: HashMap::new(),
        stack: Vec::new(),
        order: Vec::new(),
        total_bytes: 0,
    };
    let entry_index =
        loader.load_source(&source, &entry, &base_dir, Some(PathBuf::from(&entry)), 1)?;
    let all_exports: Vec<ModuleExports> = loader
        .modules
        .iter()
        .map(|module| ModuleExports {
            variables: module.exports.variables.clone(),
            functions: module.exports.functions.clone(),
        })
        .collect();
    for module in &loader.modules {
        parser::validate_module(&module.statements, &module.imports, &all_exports)
            .map_err(|error| error.in_source(&module.name))?;
    }
    Ok(ProgramGraph {
        modules: loader.modules,
        entry: entry_index,
        order: loader.order,
    })
}

/// Normalize a bundle path lexically: forward slashes, no `.` or empty
/// parts, `..` resolved inside the bundle. `None` when the path is
/// absolute or climbs out of the bundle.
pub(crate) fn normalize_virtual(path: &str) -> Option<String> {
    let unified = path.replace('\\', "/");
    if unified.starts_with('/')
        || (unified.len() > 2
            && unified.as_bytes()[1] == b':'
            && unified.as_bytes()[0].is_ascii_alphabetic())
    {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

impl Loader {
    fn load_source(
        &mut self,
        source: &str,
        name: &str,
        base_dir: &Path,
        identity: Option<PathBuf>,
        depth: usize,
    ) -> Result<usize, Error> {
        if depth > MAX_IMPORT_DEPTH {
            return Err(Error::new(
                0,
                format!("import chain is deeper than {MAX_IMPORT_DEPTH} modules"),
            )
            .in_source(name));
        }
        if self.modules.len() >= MAX_MODULES {
            return Err(Error::new(
                0,
                format!("program imports more than {MAX_MODULES} modules"),
            )
            .in_source(name));
        }
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        if source.len() > MAX_SOURCE_BYTES {
            return Err(Error::new(0, "source file is too large").in_source(name));
        }
        self.total_bytes = self.total_bytes.saturating_add(source.len());
        if self.total_bytes > MAX_TOTAL_SOURCE_BYTES {
            return Err(
                Error::new(0, "the imported modules are too large in total").in_source(name)
            );
        }
        let tokens = lexer::lex(source).map_err(|error| error.in_source(name))?;
        let statements = parser::parse(tokens).map_err(|error| error.in_source(name))?;
        let exports =
            parser::collect_exports(&statements).map_err(|error| error.in_source(name))?;

        let index = self.modules.len();
        self.modules.push(Module {
            name: name.to_owned(),
            source: source.to_owned(),
            statements,
            imports: Vec::new(),
            exports,
            identity: identity.clone(),
        });
        self.states.push(LoadState::Loading);
        if let Some(identity) = identity {
            self.by_identity.insert(identity, index);
        }
        self.stack.push(index);

        let imports: Vec<(String, Option<String>, usize)> = self.modules[index]
            .statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::Import { path, alias, line } => {
                    Some((path.clone(), alias.clone(), *line))
                }
                _ => None,
            })
            .collect();

        let mut bindings = Vec::new();
        for (import_path, alias, line) in imports {
            let target = resolve_import_path(base_dir, &import_path)
                .map_err(|message| Error::new(line, message).in_source(name))?;
            let alias = match alias {
                Some(alias) => alias,
                None => default_alias(&import_path).ok_or_else(|| {
                    Error::new(
                        line,
                        format!(
                            "cannot use `{import_path}` as a module name: add an alias, as in import \"{import_path}\" as name"
                        ),
                    )
                    .in_source(name)
                })?,
            };
            if parser::is_keyword(&alias) || parser::is_builtin(&alias) {
                return Err(
                    Error::new(line, format!("module alias `{alias}` is a reserved name"))
                        .in_source(name),
                );
            }
            let module = self.load_file(&target, line, name, depth + 1)?;
            bindings.push(ImportBinding {
                alias,
                module,
                line,
            });
        }

        self.modules[index].imports = bindings;
        self.stack.pop();
        self.states[index] = LoadState::Done;
        self.order.push(index);
        Ok(index)
    }

    fn load_file(
        &mut self,
        target: &Path,
        import_line: usize,
        importer: &str,
        depth: usize,
    ) -> Result<usize, Error> {
        if self.embedded.is_some() {
            return self.load_embedded_file(target, import_line, importer, depth);
        }
        let identity = std::fs::canonicalize(target).map_err(|error| {
            Error::new(
                import_line,
                format!("cannot find module `{}`: {error}", target.display()),
            )
            .in_source(importer)
        })?;
        if let Some(&index) = self.by_identity.get(&identity) {
            if self.states[index] == LoadState::Loading {
                let mut chain: Vec<String> = self
                    .stack
                    .iter()
                    .map(|module| self.modules[*module].name.clone())
                    .collect();
                chain.push(self.modules[index].name.clone());
                return Err(Error::new(
                    import_line,
                    format!("import cycle: {}", chain.join(" -> ")),
                )
                .in_source(importer));
            }
            return Ok(index);
        }
        let source = std::fs::read_to_string(&identity).map_err(|error| {
            Error::new(
                import_line,
                format!("cannot read module `{}`: {error}", target.display()),
            )
            .in_source(importer)
        })?;
        let base_dir = target.parent().unwrap_or_else(|| Path::new("."));
        let display = target.display().to_string();
        self.load_source(&source, &display, base_dir, Some(identity), depth)
    }
}

impl Loader {
    fn load_embedded_file(
        &mut self,
        target: &Path,
        import_line: usize,
        importer: &str,
        depth: usize,
    ) -> Result<usize, Error> {
        let name = normalize_virtual(&target.to_string_lossy()).ok_or_else(|| {
            Error::new(
                import_line,
                format!(
                    "module `{}` is outside the embedded bundle",
                    target.display()
                ),
            )
            .in_source(importer)
        })?;
        let identity = PathBuf::from(&name);
        if let Some(&index) = self.by_identity.get(&identity) {
            if self.states[index] == LoadState::Loading {
                let mut chain: Vec<String> = self
                    .stack
                    .iter()
                    .map(|module| self.modules[*module].name.clone())
                    .collect();
                chain.push(self.modules[index].name.clone());
                return Err(Error::new(
                    import_line,
                    format!("import cycle: {}", chain.join(" -> ")),
                )
                .in_source(importer));
            }
            return Ok(index);
        }
        let source = self
            .embedded
            .as_ref()
            .and_then(|files| files.get(&name))
            .cloned()
            .ok_or_else(|| {
                Error::new(
                    import_line,
                    format!("cannot find module `{name}` in the embedded bundle"),
                )
                .in_source(importer)
            })?;
        let base_dir = Path::new(&name)
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        self.load_source(&source, &name, &base_dir, Some(identity), depth)
    }
}

/// The alias an import gets without `as`: the file name without `.ow`, when
/// that is a usable identifier.
pub(crate) fn default_alias(import_path: &str) -> Option<String> {
    let file_name = import_path.rsplit(['/', '\\']).next()?;
    let stem = file_name.strip_suffix(".ow")?;
    let mut characters = stem.chars();
    let first = characters.next()?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !stem
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
        || parser::is_keyword(stem)
        || parser::is_builtin(stem)
    {
        return None;
    }
    Some(stem.to_owned())
}

/// Resolve an import path against the importing file's folder. The path
/// must be relative and name a `.ow` file; `..` is allowed so a project can
/// share modules between folders in development. The result is normalized
/// lexically for display; identity and cycle checks use the canonical path.
pub(crate) fn resolve_import_path(base_dir: &Path, import_path: &str) -> Result<PathBuf, String> {
    if import_path.is_empty() {
        return Err("import path is empty".to_owned());
    }
    // Forward slashes work on every platform; accept backslashes too so a
    // path written on Windows still resolves elsewhere.
    let unified = import_path.replace('\\', "/");
    let path = Path::new(&unified);
    if path.is_absolute()
        || unified.starts_with('/')
        || (unified.len() > 2
            && unified.as_bytes()[1] == b':'
            && unified.as_bytes()[0].is_ascii_alphabetic())
    {
        return Err(format!(
            "import path `{import_path}` must be relative to the importing file"
        ));
    }
    if path.extension().and_then(|extension| extension.to_str()) != Some("ow") {
        return Err(format!(
            "import path `{import_path}` must name a `.ow` file"
        ));
    }
    let mut resolved = base_dir.to_path_buf();
    for component in path.components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !resolved.pop() {
                    resolved.push("..");
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "import path `{import_path}` must be relative to the importing file"
                ));
            }
        }
    }
    Ok(resolved)
}
