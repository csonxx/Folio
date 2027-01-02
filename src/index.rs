//! Incremental declarations and a contentless word-to-file index.
use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::UNIX_EPOCH,
};
use tree_sitter::{Language, Node, Parser};

#[path = "index/go.rs"]
mod go;
mod imports;

// Large parse trees and temporary search buffers can otherwise stay resident
// in Apple's allocator long after the worker has finished.
pub fn release_pages() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: The documented null zone visits all zones. 0 requests maximum release.
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}

pub static DATA_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub fn home() -> PathBuf {
    if let Some(dir) = DATA_OVERRIDE.get() {
        return dir.clone();
    }
    std::env::var_os("FOLIO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            directories::ProjectDirs::from("com", "csonxx", "Folio")
                .expect("home directory")
                .data_local_dir()
                .into()
        })
}
pub fn key(path: &Path) -> String {
    blake3::hash(path.as_os_str().as_encoded_bytes())
        .to_hex()
        .to_string()
}
pub fn language(path: &Path) -> &'static str {
    match path.extension().and_then(|s| s.to_str()).unwrap_or("") {
        "go" => "go",
        "py" | "pyi" => "python",
        "rs" => "rust",
        "dart" => "dart",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "patch" | "diff" => "diff",
        "md" => "markdown",
        _ => "text",
    }
}
pub fn grammar(lang: &str) -> Option<Language> {
    Some(
        match lang {
            "go" => tree_sitter_go::LANGUAGE,
            "json" => tree_sitter_json::LANGUAGE,
            "toml" => tree_sitter_toml_ng::LANGUAGE,
            "yaml" => tree_sitter_yaml::LANGUAGE,
            "python" => tree_sitter_python::LANGUAGE,
            "rust" => tree_sitter_rust::LANGUAGE,
            "dart" => tree_sitter_dart::LANGUAGE,
            "javascript" => tree_sitter_javascript::LANGUAGE,
            "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            "tsx" => tree_sitter_typescript::LANGUAGE_TSX,
            _ => return None,
        }
        .into(),
    )
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Hit {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub label: String,
    pub detail: String,
    #[serde(skip)]
    pub matched: Option<TextSpan>,
}
#[derive(Clone, Copy, Debug)]
pub struct TextSpan {
    pub start: usize,
    pub len: usize,
}
impl TextSpan {
    pub fn visible(self, label: &str) -> std::ops::Range<usize> {
        self.start..(self.start + self.len).min(label.len())
    }
}
fn text_hit(path: &Path, line: usize, offset: usize, body: &str, m: regex::Match<'_>) -> Hit {
    let start = body.ceil_char_boundary(m.start().saturating_sub(55));
    let before = body[start..m.start()].trim_start();
    let label = body[m.start() - before.len()..].chars().take(150).collect();
    Hit {
        path: path.into(),
        line,
        col: offset + m.start(),
        label,
        matched: Some(TextSpan {
            start: before.len(),
            len: m.len(),
        }),
        ..Default::default()
    }
}
impl Hit {
    pub fn file(path: PathBuf) -> Self {
        Self {
            label: base(&path).into(),
            path,
            ..Default::default()
        }
    }
}
pub fn base(p: &Path) -> &str {
    p.file_name().and_then(|x| x.to_str()).unwrap_or("/")
}
fn field<'a>(node: Node<'a>, key: &str) -> Option<Node<'a>> {
    node.child_by_field_name(key)
}
fn text<'a>(n: Node, s: &'a str) -> &'a str {
    &s[n.byte_range()]
}
fn ident(n: Node) -> bool {
    matches!(
        n.kind(),
        "identifier"
            | "field_identifier"
            | "type_identifier"
            | "property_identifier"
            | "name"
            | "simple_identifier"
            | "shorthand_property_identifier_pattern"
    )
}
fn member(n: Node, key: &str, s: &str) -> String {
    field(n, key)
        .map(|v| text(v, s).to_owned())
        .unwrap_or_default()
}
fn decl(n: Node) -> Option<Node> {
    match n.kind() {
        "constructor_signature" | "factory_constructor_signature" => {
            let mut c = n.walk();
            n.named_children(&mut c).filter(|x| ident(*x)).nth(1)
        }
        "getter_signature"
        | "setter_signature"
        | "extension_declaration"
        | "static_final_declaration"
        | "initialized_identifier" => field(n, "name"),
        "function_declaration"
        | "function_definition"
        | "function_signature"
        | "function_item"
        | "function_signature_item"
        | "method_definition"
        | "method_declaration"
        | "method_elem"
        | "method_signature"
        | "class_definition"
        | "class_declaration"
        | "abstract_class_declaration"
        | "type_spec"
        | "type_alias"
        | "interface_declaration"
        | "type_alias_declaration"
        | "enum_declaration"
        | "struct_item"
        | "enum_item"
        | "trait_item"
        | "mod_item"
        | "type_item"
        | "const_item"
        | "static_item"
        | "var_spec"
        | "const_spec"
        | "variable_declarator"
        | "field_declaration"
        | "property_signature"
        | "type_parameter"
        | "enum_variant"
        | "decorated_definition"
        | "mixin_declaration" => field(n, "name").or_else(|| {
            let mut c = n.walk();
            n.named_children(&mut c).find(|x| ident(*x))
        }),
        "assignment" if n.parent()?.parent()?.kind() == "module" => {
            field(n, "left").filter(|v| ident(*v))
        }
        _ => None,
    }
}
fn owner(n: Node, s: &str) -> String {
    if let Some(r) = field(n, "receiver") {
        if let Some(param) = r.named_child(0) {
            return member(param, "type", s)
                .trim_start_matches('*')
                .split('[')
                .next()
                .unwrap_or("")
                .into();
        }
    }
    let mut parent = n.parent();
    while let Some(p) = parent {
        if p.kind() == "impl_item" {
            return member(p, "type", s);
        }
        if let Some(d) = decl(p) {
            return text(d, s).into();
        }
        parent = p.parent();
    }
    String::new()
}
fn walk<'tree>(root: Node<'tree>, mut visit: impl FnMut(Node<'tree>)) {
    let mut c = root.walk();
    loop {
        visit(c.node());
        if c.goto_first_child() {
            continue;
        }
        while !c.goto_next_sibling() {
            if !c.goto_parent() {
                return;
            }
        }
    }
}
pub fn parse(lang: &str, s: &str) -> Option<tree_sitter::Tree> {
    let mut parser = Parser::new();
    parser.set_language(&grammar(lang)?).ok()?;
    parser.parse(s, None)
}
pub fn symbols(path: &Path, s: &str) -> Vec<Hit> {
    declarations(language(path), path, s)
        .into_iter()
        .map(|(h, _)| h)
        .collect()
}
pub fn declarations(lang: &str, path: &Path, s: &str) -> Vec<(Hit, bool)> {
    let mut out = vec![];
    if let Some(t) = parse(lang, s) {
        walk(t.root_node(), |n| {
            let data = matches!(lang, "json" | "yaml" | "toml");
            let id = if data {
                match n.kind() {
                    "pair"
                    | "block_mapping_pair"
                    | "flow_pair"
                    | "table"
                    | "table_array_element" => field(n, "key").or_else(|| n.named_child(0)),
                    _ => None,
                }
            } else {
                decl(n)
            };
            if let Some(id) = id {
                let name = if data {
                    text(id, s).trim_matches(['"', '\''])
                } else {
                    text(id, s)
                };
                if name.is_empty() || name.len() > 200 {
                    return;
                }
                let pos = id.start_position();
                let scope = owner(n, s);
                let signature = text(n, s)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split('{')
                    .next()
                    .unwrap()
                    .trim()
                    .chars()
                    .take(180)
                    .collect::<String>();
                let callable = matches!(
                    n.kind(),
                    "function_declaration"
                        | "function_definition"
                        | "function_signature"
                        | "function_item"
                        | "function_signature_item"
                        | "constructor_signature"
                        | "factory_constructor_signature"
                        | "setter_signature"
                        | "getter_signature"
                        | "method_definition"
                        | "method_declaration"
                        | "method_elem"
                        | "method_signature"
                ) || field(n, "value").or_else(|| field(n, "right")).is_some_and(
                    |v| {
                        matches!(
                            v.kind(),
                            "arrow_function"
                                | "function_expression"
                                | "lambda"
                                | "func_literal"
                                | "closure_expression"
                        )
                    },
                );
                out.push((
                    Hit {
                        matched: None,
                        path: path.into(),
                        line: pos.row,
                        col: pos.column,
                        label: name.into(),
                        detail: if scope.is_empty() {
                            signature
                        } else {
                            format!("{scope} · {signature}")
                        },
                    },
                    callable,
                ))
            }
        })
    }
    out
}
pub fn skip(p: &Path) -> bool {
    matches!(
        base(p),
        ".git"
            | "node_modules"
            | "target"
            | ".venv"
            | "__pycache__"
            | ".dart_tool"
            | ".gradle"
            | ".idea"
            | ".cache"
            | "dist"
            | "build"
    )
}
pub fn files(root: &Path) -> Vec<PathBuf> {
    scan(root, None)
}
// Paths are sorted component by component. A subtree occupies one contiguous range.
pub fn subtree<'a>(paths: &'a [PathBuf], scope: Option<&Path>) -> &'a [PathBuf] {
    let Some(dir) = scope else { return paths };
    let start = paths.partition_point(|p| p.as_path() < dir);
    let tail = &paths[start..];
    &tail[..tail.partition_point(|p| p.starts_with(dir))]
}

pub fn checkout(path: &Path, root: &Path) -> PathBuf {
    path.ancestors()
        .skip(1)
        .take_while(|p| p.starts_with(root))
        .find(|p| p.join(".git").exists())
        .map(Path::to_owned)
        .unwrap_or_else(|| project(path, root))
}

pub fn project(path: &Path, root: &Path) -> PathBuf {
    path.ancestors()
        .skip(1)
        .take_while(|p| *p != root && p.starts_with(root))
        .find(|p| p.join(".git").exists() || p.join("go.mod").is_file())
        .unwrap_or(root)
        .to_owned()
}

pub fn collection(root: &Path) -> bool {
    !root.join(".git").exists()
        && fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.path().join(".git").exists())
            .take(2)
            .count()
            == 2
}
pub fn copy_folder(p: &Path) -> bool {
    matches!(base(p), "output" | "outputs" | "backups" | ".worktrees")
        || base(p).ends_with("-worktrees")
}

pub fn scan(root: &Path, folders: Option<&mut Vec<PathBuf>>) -> Vec<PathBuf> {
    scan_until(root, folders, &AtomicBool::new(false))
}

fn walker(root: &Path, multi: bool) -> ignore::WalkBuilder {
    let mut walker = ignore::WalkBuilder::new(root);
    walker
        .hidden(false)
        .require_git(false)
        .add_custom_ignore_filename(".folioignore")
        .threads(4)
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            let p = e.path();
            if skip(p) {
                return false;
            }
            if multi && e.file_type().is_some_and(|t| t.is_dir()) {
                if e.depth() == 1 && copy_folder(p) {
                    return false;
                }
                if p.join(".git").is_file()
                    && fs::read_to_string(p.join(".git"))
                        .is_ok_and(|s| s.replace('\\', "/").contains("/worktrees/"))
                {
                    return false;
                }
            }
            true
        });
    walker
}

// A tree expansion reads exactly one level, including parent ignore rules.
pub fn children_at(dir: &Path, multi: bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut folders, mut files) = (vec![], vec![]);
    for e in walker(dir, multi)
        .max_depth(Some(1))
        .build()
        .flatten()
        .filter(|e| e.depth() == 1)
    {
        if let Some(t) = e.file_type() {
            if t.is_dir() {
                folders.push(e.into_path())
            } else if t.is_file() {
                files.push(e.into_path())
            }
        }
    }
    (folders, files)
}

pub fn scan_until(
    root: &Path,
    folders: Option<&mut Vec<PathBuf>>,
    cancel: &AtomicBool,
) -> Vec<PathBuf> {
    let output = std::sync::Mutex::new((Vec::new(), Vec::new()));
    let dirs = folders.is_some();
    walker(root, collection(root)).build_parallel().run(|| {
        Box::new(|entry| {
            if cancel.load(Relaxed) {
                return ignore::WalkState::Quit;
            }
            if let Ok(e) = entry {
                if e.file_type().is_some_and(|t| t.is_file()) {
                    output.lock().unwrap().0.push(e.into_path());
                } else if dirs && e.depth() > 0 && e.file_type().is_some_and(|t| t.is_dir()) {
                    output.lock().unwrap().1.push(e.into_path());
                }
            }
            ignore::WalkState::Continue
        })
    });
    let (mut paths, dirs) = output.into_inner().unwrap();
    if let Some(folders) = folders {
        folders.extend(dirs);
    }
    paths.sort_unstable();
    paths
}
// Minified bundles create enormous trees with little navigational value.
fn bundled(path: &Path, src: &str) -> bool {
    language(path) == "javascript" && src.len() > 32768 && src.lines().any(|l| l.len() > 32768)
}
pub fn stamp(p: &Path) -> Option<(i64, i64)> {
    metadata_stamp(&fs::metadata(p).ok()?)
}
fn metadata_stamp(m: &fs::Metadata) -> Option<(i64, i64)> {
    let version = m
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos() as i64;
    // An atomic replacement may copy mtime and length exactly.
    #[cfg(unix)]
    let version = {
        use std::os::unix::fs::MetadataExt;
        version
            ^ (m.ino() as i64).rotate_left(13)
            ^ m.ctime().rotate_left(31)
            ^ m.ctime_nsec().rotate_left(42)
    };
    #[cfg(windows)]
    let version = {
        use std::os::windows::fs::MetadataExt;
        version ^ (m.creation_time() as i64).rotate_left(13)
    };
    Some((version, m.len() as i64))
}
// Normalize only Windows paths. Backslashes are valid filename characters on Unix.
fn db_path(relative: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(windows)]
    if relative.contains('/') {
        return relative.replace('/', "\\").into();
    }
    relative.into()
}

pub struct Index {
    conn: Connection,
    pub root: PathBuf,
}
impl Index {
    pub fn open(root: &Path) -> Result<Self> {
        let dir = home().join("index");
        fs::create_dir_all(&dir)?;
        let conn = Connection::open(dir.join(format!("{}-v4.db", key(root))))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-4096;
        CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY,path TEXT UNIQUE,mtime INTEGER,size INTEGER);
        CREATE VIRTUAL TABLE IF NOT EXISTS terms USING fts5(words, content='',contentless_delete=1,detail=none,tokenize='unicode61 tokenchars ''_''');
        CREATE TABLE IF NOT EXISTS defs(file INTEGER,name TEXT,line INTEGER,col INTEGER,detail TEXT,callable INTEGER);
        CREATE INDEX IF NOT EXISTS by_name ON defs(name COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS by_file ON defs(file);")?;
        Ok(Self {
            conn,
            root: root.into(),
        })
    }
    pub fn current(&self, path: &Path) -> bool {
        let Some((time, size)) = stamp(path) else {
            return false;
        };
        let Ok(rel) = path.strip_prefix(&self.root) else {
            return false;
        };
        self.conn
            .query_row(
                "SELECT 1 FROM files WHERE path=? AND mtime=? AND size=?",
                params![db_path(&rel.to_string_lossy()), time, size],
                |_| Ok(()),
            )
            .is_ok()
    }
    pub fn warm(&mut self, path: &Path) -> Result<usize> {
        let files = if language(path) == "go" {
            go::direct_files(&self.root, path)
        } else {
            vec![path.to_owned()]
        };
        self.update(&files, false, |_, _| {})
    }
    pub fn sync(&mut self, paths: &[PathBuf]) -> Result<usize> {
        self.update(paths, true, |_, _| {})
    }

    // A priority pass can publish a subtree without pruning the rest of the workspace.
    pub fn update(
        &mut self,
        paths: &[PathBuf],
        prune: bool,
        progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        let root = self.root.clone();
        self.reconcile(
            paths,
            prune.then_some(root.as_path()),
            &AtomicBool::new(false),
            progress,
        )
    }

    // None is a bounded warm-up. Only a complete inventory may prune its own subtree.
    pub fn reconcile(
        &mut self,
        paths: &[PathBuf],
        scope: Option<&Path>,
        cancel: &AtomicBool,
        progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        self.reconcile_query(paths, scope, cancel, None, None, progress)
    }

    // For a cold interactive symbol query, parse only files containing the
    // requested prefix. Unmatched files never receive a false "current" stamp.
    pub fn reconcile_query(
        &mut self,
        paths: &[PathBuf],
        scope: Option<&Path>,
        cancel: &AtomicBool,
        prefix: Option<&str>,
        misses: Option<&MissCache>,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        let filter = prefix
            .filter(|q| !q.is_empty())
            .map(|q| {
                regex::RegexBuilder::new(&regex::escape(q))
                    .case_insensitive(true)
                    .build()
            })
            .transpose()?;
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        if cancel.load(Relaxed) {
            return Ok(0);
        }
        let mut old: HashMap<String, (i64, i64, i64)> = HashMap::new();
        if let Some(dir) = scope {
            let relative = dir.strip_prefix(&self.root)?.to_string_lossy();
            let prefix = if relative.is_empty() {
                String::new()
            } else {
                format!("{}{}", db_path(&relative), std::path::MAIN_SEPARATOR)
            };
            let upper = format!("{prefix}{}", char::MAX);
            let mut stmt = self
                .conn
                .prepare("SELECT path,id,mtime,size FROM files WHERE path>=?1 AND path<?2")?;
            old = stmt
                .query_map([prefix, upper], |r| {
                    Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        let mut lookup = self
            .conn
            .prepare("SELECT id,mtime,size FROM files WHERE path=?")?;
        let cache = misses.filter(|_| {
            cfg!(unix)
                && paths.len() <= 140_000
                && prefix.is_some_and(|q| !q.is_empty() && q.len() <= 1024)
        });
        let excluded = prefix.and_then(|term| cache?.lookup(term, false));
        let mut negatives = std::sync::Mutex::new(Vec::new());
        let expand_misses = excluded
            .as_ref()
            .is_some_and(|set| set.stamps.len() < paths.len());
        let mut skipped = 0;
        let mut jobs = Vec::new();
        for p in paths {
            if cancel.load(Relaxed) {
                return Ok(0);
            }
            if grammar(language(p)).is_none() {
                continue;
            }
            let Some(rel) = p.strip_prefix(&self.root)?.to_str() else {
                continue;
            };
            let Some((mtime, size)) = stamp(p) else {
                continue;
            };
            if size > 8 * 1024 * 1024 {
                continue;
            }
            let rel = db_path(rel);
            if let Some(miss) = excluded
                .as_ref()
                .and_then(|set| set.get(p, (mtime, size)))
                .filter(|m| m.text)
            {
                // A miss for one prefix does not invalidate other declarations.
                // Leave stale rows in old for removal at the end of the scan.
                if old
                    .get(rel.as_ref())
                    .is_some_and(|&(_, t, l)| (t, l) == (mtime, size))
                {
                    old.remove(rel.as_ref());
                }
                skipped += 1;
                if expand_misses {
                    negatives.get_mut().unwrap().push(miss);
                }
                continue;
            }
            let prev = if scope.is_some() {
                old.remove(rel.as_ref())
            } else {
                use rusqlite::OptionalExtension;
                lookup
                    .query_row([rel.as_ref()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .optional()?
            };
            if prev.is_some_and(|(_, t, l)| (t, l) == (mtime, size)) {
                continue;
            }
            jobs.push((p, rel, mtime, size, prev.map(|v| v.0)));
        }
        if std::env::var_os("FOLIO_METRICS").is_some() {
            eprintln!("folio.plan pending={} reused_misses={skipped}", jobs.len());
        }
        drop(lookup);
        let mut removed = old.into_values().map(|r| r.0).collect::<Vec<_>>();
        let total = jobs.len() + removed.len();
        if total == 0 {
            return Ok(0);
        }
        progress(0, total);
        self.conn
            .execute_batch("PRAGMA cache_size=-16384; PRAGMA wal_autocheckpoint=8192;")?;
        let jobs = jobs.into_iter();
        let (send, receive) = std::sync::mpsc::sync_channel(4);
        let queue = std::sync::Mutex::new(jobs);
        let workers = if total > 512 && filter.is_none() {
            1
        } else if cfg!(target_os = "macos") && filter.is_some() && total > 16000 {
            std::thread::available_parallelism().map_or(4, |n| (n.get() * 2).min(16))
        } else {
            std::thread::available_parallelism()
                .map_or(3, |n| n.get().saturating_sub(2).clamp(2, 6))
                .min(total)
        };
        std::thread::scope(|scope| -> Result<()> {
            for _ in 0..workers {
                let queue = &queue;
                let tx = send.clone();
                let filter = filter.clone();
                let negatives = &negatives;
                scope.spawn(move || {
                    let mut local = vec![];
                    loop {
                        let Some((path, rel, t, size, id)) = queue.lock().unwrap().next() else {
                            break;
                        };
                        if cancel.load(Relaxed) {
                            break;
                        }
                        let data = fs::read_to_string(path)
                            .ok()
                            .filter(|s| {
                                if filter.as_ref().is_none_or(|r| r.is_match(s)) {
                                    return true;
                                }
                                if cache.is_some() && s.len() as i64 == size {
                                    local.push(Miss {
                                        tag: file_tag(path, (t, size)),
                                        text: true,
                                    });
                                }
                                false
                            })
                            .map(|s| {
                                if bundled(path, &s) {
                                    (vec![], String::new())
                                } else {
                                    (declarations(language(path), Path::new(""), &s), s)
                                }
                            });
                        if tx.send((rel, t, size, id, data)).is_err() {
                            break;
                        }
                    }
                    negatives.lock().unwrap().append(&mut local);
                });
            }
            drop(send);
            // Drop the receiver before joining producers if a transaction is cancelled.
            let receive = receive;
            let mut done = 0;
            while done < total {
                let tx = self.conn.transaction()?;
                {
                    let mut del_defs = tx.prepare_cached("DELETE FROM defs WHERE file=?")?;
                    let mut del_words = tx.prepare_cached("DELETE FROM terms WHERE rowid=?")?;
                    let mut del_file = tx.prepare_cached("DELETE FROM files WHERE id=?")?;
                    let mut add =
                        tx.prepare_cached("INSERT INTO files(path,mtime,size) VALUES(?,?,?)")?;
                    let mut term =
                        tx.prepare_cached("INSERT INTO terms(rowid,words) VALUES(?,?)")?;
                    let mut def = tx.prepare_cached("INSERT INTO defs VALUES(?,?,?,?,?,?)")?;
                    let mut remove = |id: i64| -> Result<()> {
                        del_defs.execute([id])?;
                        del_words.execute([id])?;
                        del_file.execute([id])?;
                        Ok(())
                    };
                    for _ in 0..(total - done).min(512) {
                        if cancel.load(Relaxed) {
                            return Ok(());
                        }
                        done += 1;
                        if let Some(id) = removed.pop() {
                            remove(id)?;
                            continue;
                        }
                        let Ok((rel, t, size, id, data)) = receive.recv() else {
                            if cancel.load(Relaxed) {
                                return Ok(());
                            }
                            anyhow::bail!("Index worker interrupted");
                        };
                        if let Some(id) = id {
                            remove(id)?;
                        }
                        let Some((hits, s)) = data else { continue };
                        add.execute(params![rel, t, size])?;
                        let id = tx.last_insert_rowid();
                        term.execute(params![id, s])?;
                        for (h, callable) in hits {
                            def.execute(params![id, h.label, h.line, h.col, h.detail, callable])?;
                        }
                    }
                }
                tx.commit()?;
                progress(done, total);
                if prefix.is_none() && total > 512 && done % 2048 == 0 {
                    release_pages();
                }
            }
            Ok(())
        })?;
        if let (Some(cache), Some(term)) = (cache, prefix)
            && !cancel.load(Relaxed)
        {
            let stamps = negatives.into_inner().unwrap();
            // Keep a broader text inventory when a narrow symbol pass reuses it.
            if excluded
                .as_ref()
                .is_none_or(|set| stamps.len() > set.stamps.len())
            {
                cache.record(term, false, stamps);
            }
        }
        Ok(total)
    }
    // Postings are only authoritative for the exact file version in the index.
    // Re-read new and stale files, including files modified outside the editor.
    pub fn reference_inputs(
        &self,
        name: &str,
        paths: &mut Vec<&Path>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let hits = self
            .candidates(name)?
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let mut lookup = self
            .conn
            .prepare_cached("SELECT mtime,size FROM files WHERE path=?")?;
        paths.retain(|p| {
            if cancel.load(Relaxed) {
                return false;
            }
            let Ok(rel) = p.strip_prefix(&self.root) else {
                return true;
            };
            if hits.contains(*p) {
                return true;
            }
            let row = lookup.query_row([db_path(&rel.to_string_lossy())], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            });
            !row.is_ok_and(|v| stamp(p) == Some(v))
        });
        Ok(())
    }
    pub fn candidates(&self, name: &str) -> Result<Vec<PathBuf>> {
        let mut stmt = self.conn.prepare(
            "SELECT path FROM terms JOIN files ON files.id=terms.rowid WHERE terms MATCH ?",
        )?;
        let q = format!("\"{}\"", name.replace('"', "\"\""));
        Ok(stmt
            .query_map([q], |r| Ok(self.root.join(r.get::<_, String>(0)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn find(&self, q: &str, exact: bool) -> Result<Vec<Hit>> {
        self.scoped(q, exact, None)
    }
    pub fn scoped(&self, q: &str, exact: bool, scope: Option<&Path>) -> Result<Vec<Hit>> {
        self.lookup(q, exact, scope, false)
    }
    pub fn lookup(
        &self,
        q: &str,
        exact: bool,
        scope: Option<&Path>,
        functions: bool,
    ) -> Result<Vec<Hit>> {
        self.lookup_limit(q, exact, scope, functions, 300, "")
    }
    pub fn lookup_limit(
        &self,
        q: &str,
        exact: bool,
        scope: Option<&Path>,
        functions: bool,
        max: usize,
        owner: &str,
    ) -> Result<Vec<Hit>> {
        let prefix = match scope {
            Some(p) if p.starts_with(&self.root) && p != self.root => format!(
                "{}{}",
                db_path(&p.strip_prefix(&self.root)?.to_string_lossy()),
                std::path::MAIN_SEPARATOR
            ),
            Some(p) if !self.root.starts_with(p) => return Ok(vec![]),
            _ => String::new(),
        };
        let filter = if exact {
            "name = ?1 COLLATE NOCASE AND name = ?1"
        } else {
            "name LIKE ?1 ESCAPE '\\'"
        };
        let limit = if exact {
            ""
        } else {
            &format!("ORDER BY name COLLATE NOCASE LIMIT {max}")
        };
        let sql = format!(
            "SELECT path,name,line,col,detail FROM defs JOIN files ON files.id=defs.file WHERE {filter} AND (?3=0 OR callable=1)
             AND (?4='' OR lower(substr(detail,1,length(?4)+3))=?4||' · ' OR instr('/'||lower(replace(path,char(92),'/')),'/'||?4||'/')>0) AND (?2='' OR substr(path,1,length(?2))=?2) {limit}"
        );
        let arg = if exact {
            q.to_string()
        } else {
            format!(
                "{}%",
                q.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )
        };
        Ok(self
            .conn
            .prepare_cached(&sql)?
            .query_map(params![arg, prefix, functions, owner], |r| {
                Ok(Hit {
                    matched: None,
                    path: self.root.join(r.get::<_, String>(0)?),
                    label: r.get(1)?,
                    line: r.get(2)?,
                    col: r.get(3)?,
                    detail: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

pub fn word(s: &str, at: usize) -> (&str, usize) {
    let at = s.floor_char_boundary(at.min(s.len()));
    let is_word = |c: char| c == '_' || c == '$' || c.is_alphanumeric();
    let a = s[..at].trim_end_matches(is_word).len();
    let b = s.len() - s[at..].trim_start_matches(is_word).len();
    (&s[a..b], a)
}
// F12 can resolve a cache miss without building a project index. Parse only files
// of the requested language containing the identifier.
fn lookup_on_disk(dir: &Path, source: &Path, name: &str, cancel: &AtomicBool) -> Vec<Hit> {
    if name.is_empty() || grammar(language(source)).is_none() {
        return vec![];
    }
    let mut hits = vec![];
    let lang = language(source);
    for entry in walker(dir, collection(dir)).build().flatten() {
        if cancel.load(Relaxed) || hits.len() >= 300 {
            break;
        }
        let path = entry.path();
        if path == source
            || language(path) != lang
            || !entry.file_type().is_some_and(|t| t.is_file())
            || !entry.metadata().is_ok_and(|m| m.len() <= 8 * 1024 * 1024)
        {
            continue;
        }
        let Ok(s) = fs::read_to_string(path) else {
            continue;
        };
        if s.contains(name) && !bundled(path, &s) {
            hits.extend(symbols(path, &s).into_iter().filter(|h| h.label == name));
        }
    }
    hits.sort_by_key(|h| h.path.parent() != source.parent());
    hits
}
fn receiver_type(src: &str, recv: &str) -> Option<String> {
    if recv.is_empty() {
        return None;
    }
    let re = regex::Regex::new(&format!(
        r"\b{}(?:\s*:?=\s*(?:&|new\s+)?(?:\w+\.)?(?:New)?|\s+\*?)(\w+)",
        regex::escape(recv)
    ))
    .ok()?;
    re.captures_iter(src).last().map(|c| c[1].to_string())
}
pub fn confident(path: &Path, src: &str, at: usize, h: &Hit) -> bool {
    let (_, start) = word(src, at);
    let selector = src[..start].trim_end().ends_with('.');
    if !selector && h.path == path {
        return true;
    }
    if language(path) == "go" {
        if selector {
            if h.path.parent() == path.parent()
                && let Some(recv) = go::receiver(src, start)
            {
                return h
                    .detail
                    .split_once(" · ")
                    .is_some_and(|(owner, _)| owner == recv);
            }
            return go::matches_import(path, src, start, &h.path);
        }
        return h.path.parent() == path.parent() && !h.detail.contains(" · ");
    }
    false
}
pub fn definitions(path: &Path, src: &str, at: usize, indices: &[Index]) -> Result<Vec<Hit>> {
    resolve_definition(path, src, at, indices, None)
}

pub fn resolve_definition(
    path: &Path,
    src: &str,
    at: usize,
    indices: &[Index],
    disk: Option<&AtomicBool>,
) -> Result<Vec<Hit>> {
    let (name, start) = word(src, at);
    if name.is_empty() {
        return Ok(vec![]);
    }
    if language(path) == "go" && !src[..start].trim_end().ends_with('.') {
        if let Some(hit) = go::local_binding(path, src, start, name) {
            return Ok(vec![hit]);
        }
    }
    if language(path) == "go" && src[..start].trim_end().ends_with('.') {
        if let Some(found) = go::resolve(path, src, start, name, indices) {
            return Ok(found);
        }
    }
    let scope = indices
        .iter()
        .map(|i| &i.root)
        .filter(|r| path.starts_with(r))
        .max_by_key(|r| r.components().count())
        .map(|root| project(path, root));
    if let Some(root) = scope.as_deref()
        && let Some(hits) = imports::direct(root, path, src, start, name)
    {
        return Ok(hits);
    }
    let mut hits = symbols(path, src)
        .into_iter()
        .filter(|h| h.label == name)
        .collect::<Vec<_>>();
    for index in indices {
        hits.extend(
            index
                .scoped(name, true, scope.as_deref())?
                .into_iter()
                .filter(|h| {
                    h.path != path && language(&h.path) == language(path) && index.current(&h.path)
                }),
        );
    }
    let left = src[..start].trim_end();
    let recv = left
        .strip_suffix('.')
        .map(|s| word(s, s.len()).0)
        .unwrap_or("");
    let explicit = if language(path) == "go" && !recv.is_empty() {
        go::receiver(src, start)
    } else {
        None
    };
    let mut ty = explicit.clone().or_else(|| receiver_type(left, recv));
    if explicit.is_none() && language(path) == "go" && !recv.is_empty() {
        let assign = regex::Regex::new(&format!(
            r"\b{}\s*:?=\s*(?:(\w+)\.)?(\w+)\(",
            regex::escape(recv)
        ))?;
        if let Some(c) = assign.captures_iter(left).last() {
            let mut types = vec![];
            for idx in indices {
                for h in idx.scoped(&c[2], true, scope.as_deref())? {
                    if let Some((_, result)) = h.detail.rsplit_once(')') {
                        types.push(result.trim().trim_start_matches('*').to_owned())
                    }
                }
            }
            types.sort();
            types.dedup();
            if types.len() == 1 {
                ty = types.pop()
            }
        }
    }
    if hits.is_empty()
        && let (Some(dir), Some(cancel)) = (scope.as_deref(), disk)
    {
        hits = lookup_on_disk(dir, path, name, cancel);
    }
    hits.sort_unstable_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
    hits.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.col == b.col);
    hits.sort_by_key(|h| {
        let scope = h.detail.split_once(" · ").map(|a| a.0);
        let matched = scope.is_some() && scope == ty.as_deref()
            || !recv.is_empty() && h.path.parent().is_some_and(|p| base(p) == recv);
        (!matched, h.path.parent() != path.parent(), h.path != path)
    });
    Ok(hits)
}
// A miss for a literal is also a miss for any longer literal containing it.
// Never reuse a positive result. Every negative is keyed by the path
// and revalidated against the live file identity, ctime, mtime and size.
#[derive(Clone, Default)]
pub struct MissCache(std::sync::Arc<std::sync::Mutex<Vec<std::sync::Arc<Misses>>>>);
struct Misses {
    term: String,
    sensitive: bool,
    stamps: Vec<Miss>,
}
#[derive(Clone, Copy)]
struct Miss {
    tag: (u64, i64, i64),
    text: bool,
}
fn file_tag(path: &Path, stamp: (i64, i64)) -> (u64, i64, i64) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    (h.finish(), stamp.0, stamp.1)
}
impl Misses {
    fn get(&self, path: &Path, version: (i64, i64)) -> Option<Miss> {
        let tag = file_tag(path, version);
        let i = self.stamps.binary_search_by_key(&tag, |m| m.tag).ok()?;
        Some(self.stamps[i])
    }
}
impl MissCache {
    // Never let a sensitive miss suppress a case-insensitive result. Reuse
    // across scopes is safe because the path and the version must both match.
    fn lookup(&self, term: &str, sensitive: bool) -> Option<std::sync::Arc<Misses>> {
        self.0
            .lock()
            .ok()?
            .iter()
            .rev()
            .filter(|m| (!m.sensitive || sensitive) && term.contains(&m.term))
            .max_by_key(|m| m.stamps.len())
            .cloned()
    }
    fn record(&self, term: &str, sensitive: bool, mut stamps: Vec<Miss>) {
        if stamps.is_empty() {
            return;
        }
        stamps.sort_unstable_by_key(|m| m.tag);
        let mut list = self.0.lock().unwrap();
        list.retain(|prev| prev.term != term || prev.sensitive != sensitive);
        if list.len() >= 3 {
            list.remove(0);
        }
        list.push(std::sync::Arc::new(Misses {
            term: term.into(),
            sensitive,
            stamps,
        }));
    }
}
#[derive(Default, Clone, Copy)]
pub struct SearchOptions {
    pub sensitive: bool,
    pub regex: bool,
    pub whole: bool,
    pub all: bool,
}

#[cfg(test)]
pub fn search(
    paths: &[PathBuf],
    query: &str,
    refs: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Hit>> {
    let mut hits = vec![];
    SearchOptions::default().stream(
        paths.iter().map(PathBuf::as_path).collect(),
        query,
        refs,
        cancel,
        |chunk| hits.extend(chunk),
    )?;
    hits.sort_by_key(|h| (h.path.clone(), h.line, h.col));
    Ok(hits)
}

impl SearchOptions {
    pub fn pattern(self, query: &str, refs: bool) -> Result<regex::Regex> {
        let expr = if refs {
            None
        } else {
            query
                .strip_prefix("re:")
                .or_else(|| self.regex.then_some(query))
        };
        let mut pattern = expr
            .map(str::to_owned)
            .unwrap_or_else(|| regex::escape(query));
        if self.whole && !refs {
            pattern = format!(r"\b(?:{pattern})\b");
        }
        Ok(regex::RegexBuilder::new(&pattern)
            .multi_line(true)
            .crlf(true)
            .case_insensitive(!refs && !self.sensitive && !query.starts_with("re:"))
            .build()?)
    }
    #[cfg(test)]
    pub fn stream(
        self,
        paths: Vec<&Path>,
        query: &str,
        refs: bool,
        cancel: &AtomicBool,
        emit: impl FnMut(Vec<Hit>),
    ) -> Result<()> {
        self.search_buffers(paths, query, refs, cancel, &HashMap::new(), 500, emit)
    }
    #[cfg(test)]
    pub fn search_buffers(
        self,
        paths: Vec<&Path>,
        query: &str,
        refs: bool,
        cancel: &std::sync::atomic::AtomicBool,
        buffers: &HashMap<PathBuf, String>,
        limit: usize,
        emit: impl FnMut(Vec<Hit>),
    ) -> Result<()> {
        self.search_cached(paths, query, refs, cancel, buffers, limit, None, emit)
    }
    pub fn search_cached(
        self,
        paths: Vec<&Path>,
        query: &str,
        refs: bool,
        cancel: &AtomicBool,
        buffers: &HashMap<PathBuf, String>,
        limit: usize,
        cache: Option<&MissCache>,
        mut emit: impl FnMut(Vec<Hit>),
    ) -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        if query.is_empty() || cancel.load(Relaxed) {
            return Ok(());
        }
        let re = self.pattern(query, refs)?;
        let cache = cache.filter(|_| {
            cfg!(unix)
                && !refs
                && !self.regex
                && !self.whole
                && !query.starts_with("re:")
                && query.len() <= 1024
                && paths.len() <= 140_000
        });
        let prior = cache.and_then(|c| c.lookup(query, self.sensitive));
        let negatives = std::sync::Mutex::new(Vec::new());
        let errors = AtomicUsize::new(0);
        let skipped = AtomicUsize::new(0);
        let next = AtomicUsize::new(0);
        let count = AtomicUsize::new(0);
        // Bound simultaneous large buffers even with a wide small-file I/O pool.
        let large_slots = [
            std::sync::Mutex::new(Vec::new()),
            std::sync::Mutex::new(Vec::new()),
        ];
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        std::thread::scope(|scope| {
            let threads = std::thread::available_parallelism()
                .map_or(4, |v| v.get().saturating_sub(2).clamp(2, 8));
            // Small-file scans wait on open/read. Keep CPU-bound reference
            // parsing and metadata-only repeat scans on the smaller pool.
            let threads = if cfg!(target_os = "macos")
                && paths.len() >= 16000
                && !refs
                && prior
                    .as_ref()
                    .is_none_or(|m| m.stamps.len() < paths.len() / 2)
            {
                (threads * 3).min(24)
            } else {
                threads
            };
            for _ in 0..threads.min(paths.len()) {
                let large_slots = &large_slots;
                let (prior, errors, skipped, negatives) = (&prior, &errors, &skipped, &negatives);
                let tx = tx.clone();
                let (next, count, paths) = (&next, &count, &paths);
                let re = re.clone();
                scope.spawn(move || {
                    use std::io::Read;
                    let mut local = vec![];
                    let mut small = Vec::with_capacity(128 * 1024 + 1);
                    while !cancel.load(Relaxed) && count.load(Relaxed) < limit {
                        let i = next.fetch_add(1, Relaxed);
                        let Some(&path) = paths.get(i) else {
                            break;
                        };
                        let mut out = if let Some(s) = buffers.get(path) {
                            match_file(path, s, &re, query, refs, limit)
                        } else {
                            if let Some(old) = prior
                                && let Some(previous) = stamp(path).and_then(|s| old.get(path, s))
                            {
                                local.push(previous);
                                skipped.fetch_add(1, Relaxed);
                                continue;
                            }
                            let Ok(mut file) = fs::File::open(path) else {
                                errors.fetch_add(1, Relaxed);
                                continue;
                            };
                            let Ok(meta) = file.metadata() else {
                                errors.fetch_add(1, Relaxed);
                                continue;
                            };
                            if !meta.is_file() {
                                continue;
                            }
                            let mut slot = (meta.len() > 128 * 1024)
                                .then(|| large_slots[i % 2].lock().unwrap());
                            if cancel.load(Relaxed) {
                                break;
                            }
                            if meta.len() > 8 * 1024 * 1024 {
                                if refs {
                                    continue;
                                }
                                let Ok(found) = large_matches(file, path, &re, limit, cancel)
                                else {
                                    errors.fetch_add(1, Relaxed);
                                    continue;
                                };
                                if found.is_empty()
                                    && cache.is_some()
                                    && let Some(s) = metadata_stamp(&meta)
                                {
                                    local.push(Miss {
                                        tag: file_tag(path, s),
                                        text: false,
                                    });
                                }
                                found
                            } else {
                                let bytes = slot.as_deref_mut().unwrap_or(&mut small);
                                bytes.clear();
                                let mut miss = || {
                                    if cache.is_some()
                                        && let Some(s) = metadata_stamp(&meta)
                                    {
                                        local.push(Miss {
                                            tag: file_tag(path, s),
                                            text: false,
                                        });
                                    }
                                };
                                if meta.len() > 128 * 1024 {
                                    if (&mut file).take(8192).read_to_end(bytes).is_err() {
                                        errors.fetch_add(1, Relaxed);
                                        continue;
                                    }
                                    if bytes.contains(&0) {
                                        miss();
                                        continue;
                                    }
                                }
                                // Reserve from the observed size so read_to_end does not
                                // double the allocation at EOF.
                                bytes.reserve_exact(
                                    (meta.len() as usize + 1).saturating_sub(bytes.len()),
                                );
                                if file.take(8 * 1024 * 1024 + 1).read_to_end(bytes).is_err() {
                                    errors.fetch_add(1, Relaxed);
                                    continue;
                                }
                                if bytes.contains(&0) {
                                    miss();
                                    continue;
                                }
                                let Ok(s) = std::str::from_utf8(bytes) else {
                                    miss();
                                    continue;
                                };
                                if (!self.regex && !query.starts_with("re:") && !re.is_match(s))
                                    || (refs && bundled(path, s))
                                {
                                    if cache.is_some()
                                        && bytes.len() as u64 == meta.len()
                                        && let Some(s) = metadata_stamp(&meta)
                                    {
                                        local.push(Miss {
                                            tag: file_tag(path, s),
                                            text: true,
                                        });
                                    }
                                    continue;
                                }
                                match_file(path, s, &re, query, refs, limit)
                            }
                        };
                        if !out.is_empty() {
                            let used = count.fetch_add(out.len(), Relaxed);
                            if used >= limit {
                                break;
                            }
                            out.truncate(limit - used);
                            if tx.send(out).is_err() {
                                break;
                            }
                        }
                    }
                    negatives.lock().unwrap().append(&mut local);
                });
            }
            drop(tx);
            let mut chunk = vec![];
            let mut first = true;
            for hits in rx {
                chunk.extend(hits);
                if first || chunk.len() >= 24 {
                    emit(std::mem::take(&mut chunk));
                    first = false;
                }
            }
            if !chunk.is_empty() {
                emit(chunk)
            }
        });
        drop(large_slots);
        if std::env::var_os("FOLIO_METRICS").is_some() {
            eprintln!(
                "folio.search files={} skipped={} errors={}",
                paths.len(),
                skipped.load(Relaxed),
                errors.load(Relaxed)
            );
        }
        if let Some(cache) = cache
            && !cancel.load(Relaxed)
            && count.load(Relaxed) < limit
            && errors.load(Relaxed) == 0
        {
            // A small project search should not evict the workspace inventory
            // for the same literal. Stale entries are rechecked on every read.
            if prior
                .as_ref()
                .is_none_or(|set| set.term != query || set.stamps.len() <= paths.len())
            {
                cache.record(query, self.sensitive, negatives.into_inner().unwrap());
            }
        }
        if paths.len() > 1000 {
            release_pages();
        }
        anyhow::ensure!(
            errors.load(Relaxed) == 0,
            "{} unreadable files",
            errors.load(Relaxed)
        );
        Ok(())
    }
}
// Stream large text. Bound memory even on a minified single line.
fn large_matches(
    input: fs::File,
    path: &Path,
    re: &regex::Regex,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<Hit>> {
    use std::io::{BufRead, BufReader, Read};
    let mut file = BufReader::with_capacity(256 * 1024, input);
    let mut buf = vec![];
    let mut out = vec![];
    let (mut line, mut offset, mut next) = (0, 0, 0usize);
    while !cancel.load(Relaxed) && out.len() < limit {
        if buf.is_empty() {
            let block = file.fill_buf()?;
            if block.contains(&0) {
                return Ok(vec![]);
            }
            if let Some(end) = block.iter().rposition(|&b| b == b'\n')
                && let Ok(text) = std::str::from_utf8(&block[..=end])
            {
                if re.is_match(text) || re.as_str().contains('\\') {
                    for (n, body) in text.lines().enumerate() {
                        for m in re.find_iter(body) {
                            out.push(text_hit(path, line + n, 0, body, m));
                            if out.len() >= limit {
                                return Ok(out);
                            }
                        }
                    }
                }
                line += text.lines().count();
                file.consume(end + 1);
                continue;
            }
        }
        let n = (&mut file).take(1024 * 1024).read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        if buf.contains(&0) {
            return Ok(vec![]);
        }
        let end = buf.last() == Some(&b'\n');
        let text = match std::str::from_utf8(&buf) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() => std::str::from_utf8(&buf[..e.valid_up_to()])?,
            Err(_) => return Ok(vec![]),
        };
        let body = text.trim_end_matches(['\r', '\n']);
        let done = end || file.fill_buf()?.is_empty();
        let boundary = if done {
            body.len()
        } else {
            body.floor_char_boundary(body.len().saturating_sub(8192))
        };
        let resume = next.saturating_sub(offset).min(body.len());
        let mut matches = re.find_iter(body).filter(|m| m.start() >= resume);
        while let Some(m) = matches.next() {
            if !done && m.start() >= boundary {
                break;
            }
            if offset + m.start() < next {
                continue;
            }
            next = offset + m.end().max(m.start() + 1);
            out.push(text_hit(path, line, offset, body, m));
            if out.len() >= limit {
                return Ok(out);
            }
        }
        if end {
            line += 1;
            next = 0;
            offset = 0;
            buf.clear()
        } else {
            if done {
                break;
            }
            let drop = boundary;
            offset += drop;
            buf.drain(..drop);
        }
    }
    Ok(out)
}

fn match_file(
    path: &Path,
    s: &str,
    re: &regex::Regex,
    query: &str,
    refs: bool,
    limit: usize,
) -> Vec<Hit> {
    let mut out = vec![];
    if refs {
        if let Some(t) = parse(language(path), s) {
            walk(t.root_node(), |n| {
                if out.len() >= limit || !ident(n) || text(n, s) != query {
                    return;
                }
                if n.parent().and_then(decl) == Some(n) {
                    return;
                }
                let mut caller = n.parent();
                let mut label = query.to_owned();
                while let Some(p) = caller {
                    if let Some(id) = decl(p) {
                        label = format!("{} → {query}", text(id, s));
                        break;
                    }
                    caller = p.parent()
                }
                let pos = n.start_position();
                out.push(Hit {
                    matched: None,
                    path: path.to_owned(),
                    line: pos.row,
                    col: pos.column,
                    label,
                    detail: s[n.start_byte() - pos.column..]
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(150)
                        .collect(),
                })
            });
        }
    } else {
        for (line, body) in s.lines().enumerate() {
            for m in re.find_iter(body) {
                out.push(text_hit(path, line, 0, body, m));
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}
pub fn related(path: &Path, s: &str, at: usize, imports: bool) -> Vec<Hit> {
    let mut hits = vec![];
    let Some(t) = parse(language(path), s) else {
        return hits;
    };
    let mut scope = t.root_node();
    if !imports {
        let mut node = scope.descendant_for_byte_range(at, at);
        while let Some(n) = node {
            if matches!(
                n.kind(),
                "function_declaration"
                    | "method_declaration"
                    | "method_definition"
                    | "function_definition"
                    | "function_item"
                    | "arrow_function"
            ) {
                scope = n;
                break;
            }
            node = n.parent();
        }
    }
    walk(scope, |n| {
        let ok = if imports {
            matches!(
                n.kind(),
                "import_spec"
                    | "import_statement"
                    | "import_from_statement"
                    | "use_declaration"
                    | "import_or_export"
                    | "import_declaration"
            )
        } else {
            matches!(
                n.kind(),
                "call" | "call_expression" | "method_invocation" | "argument_part" | "arguments"
            ) && n
                .parent()
                .is_none_or(|p| !matches!(p.kind(), "call" | "call_expression" | "argument_part"))
        };
        if !ok {
            return;
        }
        let id = field(n, "function")
            .or_else(|| n.named_child(0))
            .unwrap_or(n);
        let p = id.start_position();
        hits.push(Hit {
            matched: None,
            path: path.into(),
            label: text(id, s).chars().take(140).collect(),
            line: p.row,
            col: p.column,
            detail: String::new(),
        });
    });
    hits
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn languages() {
        for (file, code) in [
            ("a.dart", "class Demo { void hello() {} }"),
            ("a.go", "package app\nfunc hello() {}"),
            ("a.py", "def hello(): pass"),
            ("a.ts", "function hello() {}"),
            ("a.js", "function hello() {}"),
            ("a.rs", "fn hello() {}"),
        ] {
            let defs = symbols(Path::new(file), code);
            assert!(defs.iter().any(|h| h.label == "hello"), "{file} {defs:?}");
        }
    }
    #[test]
    fn unicode() {
        assert_eq!(word("测试.имя()", 9), ("имя", 7));
    }
    #[test]
    fn incremental() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let path = root.join("a.go");
        fs::write(
            &path,
            "package app\nfunc NewClient() *Account {return nil}\nfunc (s *Wrong) Save(){}\nfunc (x *Account) Save(){}",
        )?;
        let mut idx = Index::open(root)?;
        assert_eq!(idx.sync(&files(root))?, 1);
        assert_eq!(idx.sync(&files(root))?, 0);
        let s = "package main\nfunc run(){ c:=app.NewClient(); c.Save() }";
        let found = definitions(
            &root.join("main.go"),
            s,
            s.find("Save").unwrap(),
            std::slice::from_ref(&idx),
        )?;
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].line, 3);
        fs::write(&path, "package app\nfunc Test(){}")?;
        idx.sync(&files(root))?;
        assert!(idx.find("Save", true)?.is_empty());
        assert_eq!(idx.find("Tes", false)?.len(), 1);
        fs::remove_file(path)?;
        idx.sync(&[])?;
        assert!(idx.find("Test", true)?.is_empty());
        Ok(())
    }
}
#[cfg(test)]
mod more_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    #[test]
    fn ignore_and_cancel() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join(".gitignore"), "ignored.go\n")?;
        fs::write(root.path().join("ignored.go"), "package app")?;
        fs::write(
            root.path().join("a.go"),
            "package app\nfunc Hello(){}\nfunc Run(){ Hello() } // Hello",
        )?;
        let files = files(root.path());
        assert_eq!(files.len(), 2);
        assert!(search(&files, "Hello", false, &AtomicBool::new(true))?.is_empty());
        let r = search(&files, "Hello", true, &AtomicBool::new(false))?;
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].label, "Run → Hello");
        assert_eq!(
            search(&files, "re:H.llo", false, &AtomicBool::new(false))?
                .iter()
                .map(|h| (h.line, h.col))
                .collect::<Vec<_>>(),
            [(1, 5), (2, 12), (2, 25)]
        );
        assert!(search(&files, "re:[", false, &AtomicBool::new(false)).is_err());
        Ok(())
    }
    #[test]
    fn symbols_are_byte_addressable() {
        for (file, code, name) in [
            ("a.go", "package x\nfunc 世界() {}", "世界"),
            (
                "a.py",
                "class Тест:\n    def выполнить(self): pass",
                "выполнить",
            ),
            ("a.dart", "class Wallet { void debit(int n) {} }", "debit"),
            ("a.tsx", "export function Card(){return <b/>}", "Card"),
            ("a.rs", "struct A; impl A { fn write(&self){} }", "write"),
        ] {
            let hits = symbols(Path::new(file), code);
            let target = hits.iter().find(|h| h.label == name).unwrap();
            assert!(code.lines().nth(target.line).unwrap()[target.col..].starts_with(name))
        }
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn module_alias_and_chain_before_and_after_sync() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        for repo in ["copy", "active"] {
            let p = root.join(repo);
            fs::create_dir_all(p.join("pkg"))?;
            fs::write(p.join("go.mod"), "module example.org/m\n")?;
            fs::write(
                p.join("pkg/service.go"),
                "package pkg\ntype App struct{}\nfunc New() *App {return nil}\nfunc (a *App) Start(){}",
            )?;
            fs::write(
                p.join("pkg/service_test.go"),
                "package pkg_test\nfunc New(){}",
            )?;
        }
        let main = root.join("active/main.go");
        let src = "package main\nimport api \"example.org/m/pkg\"\nfunc main(){api.New().Start()}";
        fs::write(&main, src)?;
        let mut idx = Index::open(root)?;
        for _ in 0..2 {
            for (name, line) in [("New", 2), ("Start", 3)] {
                let hits = definitions(
                    &main,
                    src,
                    src.find(name).unwrap(),
                    std::slice::from_ref(&idx),
                )?;
                assert_eq!(hits.len(), 1, "{hits:?}");
                assert_eq!(hits[0].path, root.join("active/pkg/service.go"));
                assert_eq!(hits[0].line, line);
            }
            idx.sync(&files(root))?;
        }
        Ok(())
    }

    #[test]
    fn data_keys_and_streaming_overlays() -> Result<()> {
        for (file, text) in [
            ("a.json", "{\"budget\": 1}"),
            ("a.yaml", "budget: 1\n"),
            ("a.toml", "budget = 1\n"),
        ] {
            let hits = symbols(Path::new(file), text);
            assert!(hits.iter().any(|h| h.label == "budget"), "{file} {hits:?}");
        }
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let a = dir.join("a.go");
        let b = dir.join("big.log");
        fs::write(&a, "old line")?;
        let mut bytes = "123456789\n".repeat(1000000);
        bytes.push_str("tail match\n");
        fs::write(&b, bytes)?;
        let buffers = HashMap::from([(a.clone(), "match in buffer\nmatch twice".into())]);
        let mut rows = vec![];
        SearchOptions::default().search_buffers(
            vec![&a, &b],
            "match",
            false,
            &AtomicBool::new(false),
            &buffers,
            500,
            |batch| rows.extend(batch),
        )?;
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter()
                .any(|h| h.path == b && h.line == 1000000 && h.col == 5)
        );
        Ok(())
    }

    #[test]
    fn opening_a_file_only_warms_direct_local_imports() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let main = root.join("main.go");
        let lib = root.join("lib");
        fs::create_dir(&lib)?;
        fs::create_dir(root.join("nested"))?;
        fs::write(root.join("go.mod"), "module demo\n")?;
        let src = "package main\nimport \"demo/lib\"\nfunc main() { lib.Run() }\n";
        fs::write(&main, src)?;
        fs::write(
            lib.join("run.go"),
            "package lib\nimport \"demo/nested\"\nfunc Run() { nested.Help() }",
        )?;
        fs::write(lib.join(".folioignore"), "generated.go\n")?;
        fs::write(lib.join("generated.go"), "package lib\nfunc Generated() {}")?;
        fs::write(lib.join("run_test.go"), "package lib\nfunc TestRun() {}")?;
        fs::write(
            root.join("nested/help.go"),
            "package nested\nfunc Help() {}",
        )?;
        let (dirs, paths) = children_at(root, false);
        assert!(dirs.contains(&lib) && paths.contains(&main));
        assert!(!paths.contains(&lib.join("run.go")));
        let mut idx = Index::open(root)?;
        assert_eq!(idx.warm(&main)?, 2);
        assert_eq!(idx.warm(&main)?, 0);
        assert!(idx.find("TestRun", true)?.is_empty());
        assert!(idx.find("Help", true)?.is_empty());
        assert_eq!(idx.find("Run", true)?.len(), 1);
        fs::write(lib.join("run.go"), "package lib\n\n\nfunc Run() {}")?;
        fs::write(root.join("other.go"), "package main\nfunc Missing() {}")?;
        let missing = src.replace("lib.Run", "lib.Missing");
        assert!(
            resolve_definition(
                &main,
                &missing,
                missing.find("Missing").unwrap(),
                std::slice::from_ref(&idx),
                Some(&AtomicBool::new(false))
            )?
            .is_empty()
        );
        let found = definitions(&main, src, src.find("Run").unwrap(), &[idx])?;
        assert_eq!(found[0].line, 3);
        Ok(())
    }

    #[test]
    fn functions_filter_includes_methods_but_excludes_types_and_values() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut idx = Index::open(root)?;
        fs::write(
            root.join("a.go"),
            "package a\ntype RunType struct{}\nfunc (r RunType) RunGo() {}\n",
        )?;
        fs::write(
            root.join("b.py"),
            "class RunClass:\n    def RunPy(self): pass\nRunValue = 42\n",
        )?;
        fs::write(root.join("c.dart"), "void RunDart() {}\n")?;
        fs::write(
            root.join("d.ts"),
            "const RunTS = () => 42;\nconst RunConstant = 1;",
        )?;
        idx.sync(&files(root))?;
        assert_eq!(
            idx.lookup_limit("Run", false, None, true, 5, "runtype")?
                .len(),
            1
        );
        let funcs = idx.lookup("Run", false, None, true)?;
        assert_eq!(
            funcs.iter().map(|h| h.label.as_str()).collect::<Vec<_>>(),
            ["RunDart", "RunGo", "RunPy", "RunTS"]
        );
        assert!(idx.find("Run", false)?.len() > funcs.len());
        Ok(())
    }

    #[test]
    fn partial_inventory_never_prunes_sibling_projects() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let dir = root.join("a");
        let main = dir.join("main.py");
        fs::create_dir_all(dir.join(".git"))?;
        fs::create_dir_all(root.join("ab/.git"))?;
        fs::write(&main, "def Local(): pass\n")?;
        fs::write(root.join("ab/b.py"), "def Other(): pass\n")?;
        let mut idx = Index::open(root)?;
        idx.sync(&files(root))?;
        assert!(definitions(&main, "Other()", 1, std::slice::from_ref(&idx))?.is_empty());
        fs::remove_file(main)?;
        idx.reconcile(
            &[],
            Some(&dir),
            &AtomicBool::new(true),
            |_, _| unreachable!(),
        )?;
        assert_eq!(idx.find("Local", true)?.len(), 1);
        idx.reconcile(&[], Some(&dir), &AtomicBool::new(false), |_, _| {})?;
        assert!(idx.find("Local", true)?.is_empty());
        assert_eq!(idx.find("Other", true)?.len(), 1);
        Ok(())
    }

    #[test]
    fn scoped_results_and_postings_follow_batch_commits() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut idx = Index::open(root)?;
        let reader = Index::open(root)?;
        let other = root.join("ab/old.py");
        fs::create_dir(root.join("ab"))?;
        fs::create_dir(root.join("a"))?;
        fs::write(&other, "def new_name(): pass")?;
        idx.sync(&files(root))?;
        let p = root.join("a/main.py");
        fs::write(&p, "def new_name(): run_test()")?;
        idx.update(std::slice::from_ref(&p), false, |n, _| {
            if n == 1 {
                assert_eq!(reader.candidates("run_test").unwrap(), [p.clone()]);
            }
        })?;
        assert_eq!(idx.scoped("new_", false, Some(&root.join("a")))?.len(), 1);
        assert_eq!(idx.candidates("new_name")?.len(), 2);
        fs::write(&p, "def other(): call_me()")?;
        fs::remove_file(other)?;
        idx.sync(&files(root))?;
        assert!(idx.candidates("new_name")?.is_empty());
        assert!(idx.candidates("run_test")?.is_empty());
        assert_eq!(idx.candidates("call_me")?, [p]);
        Ok(())
    }

    #[test]
    fn isolate_collection_but_keep_explicit_roots() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        for d in [
            "a/.git",
            "b/.git",
            "outputs",
            "a/outputs",
            "sample-worktrees",
            "copy",
        ] {
            fs::create_dir_all(root.join(d))?;
            fs::write(root.join(d).join("a.py"), "")?;
        }
        fs::write(
            root.join("copy/.git"),
            "gitdir: /example/.git/worktrees/test",
        )?;
        fs::write(root.join(".folioignore"), "private.py")?;
        fs::write(root.join("private.py"), "")?;
        assert_eq!(
            files(root)
                .iter()
                .filter(|p| language(p) == "python")
                .count(),
            1
        );
        assert_eq!(files(&root.join("outputs")).len(), 1);
        Ok(())
    }

    #[test]
    fn search_controls_and_unicode_offsets() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = tmp.path().join("doc.txt");
        fs::write(&p, "HiFoo\nfoo\n人 Foo\nFooBar\n")?;
        let mut hits = vec![];
        SearchOptions {
            sensitive: true,
            whole: true,
            regex: true,
            all: false,
        }
        .stream(vec![&p], "Fo+", false, &Default::default(), |v| {
            hits.extend(v)
        })?;
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].line, hits[0].col), (2, 4));
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn worktree_scope_and_index_refresh() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    for dir in ["app/.git", "app/sub", "extra/.git", "copies/app"] {
        fs::create_dir_all(root.join(dir))?;
    }
    fs::write(
        root.join("copies/app/.git"),
        "gitdir: /repo/.git/worktrees/app2",
    )?;
    fs::write(root.join("copies/app/test.go"), "package copy")?;
    fs::write(root.join("app/sub/go.mod"), "module sub")?;
    let p = root.join("app/sub/a.go");
    fs::write(&p, "package sub")?;
    assert_eq!(checkout(&p, root), root.join("app"));
    assert!(!files(root).contains(&root.join("copies/app/test.go")));
    let mut idx = Index::open(root)?;
    idx.sync(&files(root))?;
    let mut inputs = vec![p.as_path()];
    idx.reference_inputs("Added", &mut inputs, &AtomicBool::new(false))?;
    assert!(inputs.is_empty());
    fs::write(&p, "package sub\nfunc F(){Added()}")?;
    inputs.push(&p);
    idx.reference_inputs("Added", &mut inputs, &AtomicBool::new(false))?;
    assert_eq!(inputs.len(), 1);
    Ok(())
}

#[cfg(test)]
#[test]
fn partial_prefix_never_marks_other_files_current() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let a = root.join("a.go");
    let b = root.join("b.go");
    fs::write(&a, "package p\nfunc One(){}")?;
    fs::write(&b, "package p\nfunc Two(){}")?;
    let mut index = Index::open(root)?;
    let paths = files(root);
    let flag = AtomicBool::new(false);
    index.reconcile_query(&paths, Some(root), &flag, Some("one"), None, |_, _| {})?;
    assert!(index.current(&a) && !index.current(&b));
    fs::write(&a, "package p\nfunc Third(){}")?;
    index.reconcile_query(&paths, Some(root), &flag, Some("Two"), None, |_, _| {})?;
    assert!(index.find("One", true)?.is_empty());
    assert_eq!(index.find("Two", true)?.len(), 1);
    index.sync(&paths)?;
    assert_eq!(index.find("Third", true)?.len(), 1);
    Ok(())
}
#[cfg(test)]
#[test]
fn crlf_in_streamed_text() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("data.log");
    fs::write(
        &file,
        format!(
            "{}marker\r\n{}marker\r\n",
            "row\r\n".repeat(1000000),
            "行\r\n".repeat(1000000)
        ),
    )?;
    let found = search(&[file], "re:^marker$", false, &AtomicBool::new(false))?;
    assert_eq!(
        found.iter().map(|h| h.line).collect::<Vec<_>>(),
        [1000000, 2000001]
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn go_call_sample() -> Result<()> {
    let Some(p) = std::env::var_os("FOLIO_GO_SAMPLE") else {
        return Ok(());
    };
    let mut times = Vec::new();
    let mut correct = 0;
    let mut wrong = 0;
    for row in fs::read_to_string(p)?.lines() {
        let (path, offset, target, line, col): (PathBuf, usize, PathBuf, usize, usize) =
            serde_json::from_str(row)?;
        let src = fs::read_to_string(&path)?;
        let start = std::time::Instant::now();
        let hits = definitions(&path, &src, offset, &[])?;
        times.push(start.elapsed().as_micros());
        if hits.len() == 1 && confident(&path, &src, offset, &hits[0]) {
            if hits[0].path == target && hits[0].line == line && hits[0].col == col {
                correct += 1
            } else {
                wrong += 1
            }
        } else {
            eprintln!(
                "unresolved {}:{} -> {}",
                path.display(),
                offset,
                target.display()
            );
        }
    }
    times.sort();
    anyhow::ensure!(times.len() >= 200, "Insufficient samples");
    println!(
        "Go calls={} unique_correct={correct} wrong={wrong} p50_us={} p95_us={}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100]
    );
    anyhow::ensure!(
        wrong == 0 && correct == times.len(),
        "Incorrect or unresolved"
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn match_line_oracle() -> Result<()> {
    let Some(p) = std::env::var_os("FOLIO_TEXT_SAMPLE") else {
        return Ok(());
    };
    let root = PathBuf::from(p);
    let paths = files(&root);
    for term in ["RunService", "CreateToken", "package drama"] {
        let mut got = Vec::new();
        SearchOptions {
            sensitive: true,
            ..Default::default()
        }
        .search_buffers(
            paths.iter().map(|p| p.as_path()).collect(),
            term,
            false,
            &AtomicBool::new(false),
            &HashMap::new(),
            usize::MAX,
            |batch| got.extend(batch.into_iter().map(|h| (h.path, h.line, h.col))),
        )?;
        let mut expected = Vec::new();
        for path in &paths {
            if let Ok(s) = fs::read_to_string(path)
                && !s.contains('\0')
            {
                for (n, line) in s.lines().enumerate() {
                    for (col, _) in line.match_indices(term) {
                        expected.push((path.clone(), n, col));
                    }
                }
            }
        }
        got.sort();
        println!(
            "{term} files={} hits={} expected={}",
            paths.len(),
            got.len(),
            expected.len()
        );
        anyhow::ensure!(
            !got.is_empty() && got == expected,
            "Line or column mismatch"
        );
    }
    Ok(())
}

#[test]
fn individual_hits_across_chunks() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("columns.txt");
    fs::write(&p, "中文 abc abc\r\n😀abc\n")?;
    let hits = search(std::slice::from_ref(&p), "abc", false, &Default::default())?;
    assert_eq!(
        hits.iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(),
        [(0, 7), (0, 11), (1, 4)]
    );
    let body = format!("{}abc abc\nabc\r\n", "x".repeat(1024 * 1024 - 1));
    fs::write(&p, body)?;
    let hits = large_matches(
        fs::File::open(&p)?,
        &p,
        &regex::Regex::new("abc")?,
        10,
        &Default::default(),
    )?;
    assert_eq!(
        hits.iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(),
        [(0, 1048575), (0, 1048579), (1, 0)]
    );
    Ok(())
}

pub fn reference_receiver(src: &str, at: usize) -> Option<String> {
    go::receiver(src, word(src, at).1)
}
pub fn annotate_receivers(
    hits: &mut [Hit],
    origin: &Path,
    expected: &str,
    buffers: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) {
    for group in hits.chunk_by_mut(|a, b| a.path == b.path) {
        let p = &group[0].path;
        if cancel.load(Relaxed) {
            return;
        }
        if p.parent() != origin.parent() || group.len() > 64 {
            continue;
        }
        let disk;
        let body = if let Some(body) = buffers.get(p) {
            body
        } else {
            if !fs::metadata(p).is_ok_and(|m| m.len() < 256 * 1024) {
                continue;
            }
            let Ok(s) = fs::read_to_string(p) else {
                continue;
            };
            disk = s;
            &disk
        };
        let Some(tree) = parse("go", body) else {
            continue;
        };
        for h in group {
            if cancel.load(Relaxed) {
                return;
            }
            let at = body
                .split_inclusive('\n')
                .take(h.line)
                .map(str::len)
                .sum::<usize>()
                + h.col;
            if let Some(owner) = go::receiver_in(&tree, body, at) {
                h.label = format!(
                    "{} {owner} · {}",
                    if owner == expected { "≈" } else { "≠" },
                    h.label
                );
            }
        }
    }
}

#[test]
fn repeated_search_revalidates_files_and_overlays() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let p = temp.path().join("a");
    let q = temp.path().join("b");
    fs::write(&p, "xxx")?;
    fs::write(&q, "aba")?;
    let cache = MissCache::default();
    let run = |s: &str, buf: &HashMap<PathBuf, String>| -> Result<usize> {
        let mut n = 0;
        SearchOptions::default().search_cached(
            vec![&p, &q],
            s,
            false,
            &AtomicBool::new(false),
            buf,
            500,
            Some(&cache),
            |v| n += v.len(),
        )?;
        Ok(n)
    };
    assert_eq!(run("ab", &HashMap::new())?, 1);
    assert_eq!(run("aba", &HashMap::from([(p.clone(), "aba".into())]))?, 2);
    fs::write(&p, "aba")?;
    assert_eq!(run("aba", &HashMap::new())?, 2);
    assert_eq!(run("a", &HashMap::new())?, 4);
    Ok(())
}

#[cfg(unix)]
#[test]
fn cross_query_misses_are_scoped_to_a_revision() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let p = root.join("first.go");
    let q = root.join("second.go");
    fs::write(&p, "package s\nfunc Parse(){}")?;
    fs::write(&q, "package s\nfunc Other(){}")?;
    let mut idx = Index::open(root)?;
    let cancel = AtomicBool::new(false);
    let cache = MissCache::default();
    let paths = vec![p.clone(), q.clone()];
    idx.reconcile_query(
        &paths,
        Some(root),
        &cancel,
        Some("Parse"),
        Some(&cache),
        |_, _| {},
    )?;
    assert!(
        cache
            .lookup("Parser", false)
            .unwrap()
            .get(&q, stamp(&q).unwrap())
            .unwrap()
            .text
    );
    let run = |term: &str, sensitive: bool| -> Result<Vec<Hit>> {
        let mut hits = vec![];
        SearchOptions {
            sensitive,
            ..Default::default()
        }
        .search_cached(
            vec![&q, &p],
            term,
            false,
            &cancel,
            &HashMap::new(),
            500,
            Some(&cache),
            |v| hits.extend(v),
        )?;
        Ok(hits)
    };
    assert_eq!(run("Parse", false)?.len(), 1);
    idx.reconcile(&paths, Some(root), &cancel, |_, _| {})?;
    idx.reconcile_query(
        &paths,
        Some(root),
        &cancel,
        Some("Parse"),
        Some(&cache),
        |_, _| {},
    )?;
    assert_eq!(
        idx.find("Other", true)?.len(),
        1,
        "keep valid declarations for other prefixes"
    );
    fs::write(&q, "package s\nfunc Parse(){}")?;
    assert_eq!(run("Parse", false)?.len(), 2);
    fs::write(&p, "package s\nfunc Other(){}")?;
    assert_eq!(run("Parse", false)?.len(), 1);
    idx.reconcile_query(
        &paths,
        Some(root),
        &cancel,
        Some("Parse"),
        Some(&cache),
        |_, _| {},
    )?;
    let found = idx.find("Parse", true)?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, q);
    assert_eq!(run("missing", false)?.len(), 0);
    SearchOptions::default().search_cached(
        vec![&p],
        "missing",
        false,
        &cancel,
        &HashMap::new(),
        500,
        Some(&cache),
        |_| {},
    )?;
    assert_eq!(cache.lookup("missing", false).unwrap().stamps.len(), 2);
    assert_eq!(run("PARSE", true)?.len(), 0);
    assert_eq!(run("PARSE", false)?.len(), 1);
    Ok(())
}
