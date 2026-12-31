//! Incremental declarations and a contentless word-to-file index.
use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use tree_sitter::{Language, Node, Parser};

#[path = "index/go.rs"]
mod go;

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
fn walk(root: Node, mut visit: impl FnMut(Node)) {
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
}
fn declarations(lang: &str, path: &Path, s: &str) -> Vec<Hit> {
    let mut out = vec![];
    if let Some(t) = parse(lang, s) {
        walk(t.root_node(), |n| {
            if let Some(id) = decl(n) {
                let name = text(id, s);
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
                out.push(Hit {
                    path: path.into(),
                    line: pos.row,
                    col: pos.column,
                    label: name.into(),
                    detail: if scope.is_empty() {
                        signature
                    } else {
                        format!("{scope} · {signature}")
                    },
                })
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
    let multi = collection(root);
    let output = std::sync::Mutex::new((Vec::new(), Vec::new()));
    let dirs = folders.is_some();
    ignore::WalkBuilder::new(root)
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
            if multi && e.depth() == 1 && e.file_type().is_some_and(|t| t.is_dir()) {
                if copy_folder(p) {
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
        })
        .build_parallel()
        .run(|| {
            Box::new(|entry| {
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
    let m = fs::metadata(p).ok()?;
    Some((
        m.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos() as i64,
        m.len() as i64,
    ))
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
        let conn = Connection::open(dir.join(format!("{}-v2.db", key(root))))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-4096;
        CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY,path TEXT UNIQUE,mtime INTEGER,size INTEGER);
        CREATE VIRTUAL TABLE IF NOT EXISTS terms USING fts5(words, content='',contentless_delete=1,detail=none,tokenize='unicode61 tokenchars ''_''');
        CREATE TABLE IF NOT EXISTS defs(file INTEGER,name TEXT,line INTEGER,col INTEGER,detail TEXT);
        CREATE INDEX IF NOT EXISTS by_name ON defs(name COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS by_file ON defs(file);")?;
        Ok(Self {
            conn,
            root: root.into(),
        })
    }
    pub fn sync(&mut self, paths: &[PathBuf]) -> Result<usize> {
        self.update(paths, true, |_, _| {})
    }

    // A priority pass can publish a subtree without pruning the rest of the workspace.
    pub fn update(
        &mut self,
        paths: &[PathBuf],
        prune: bool,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        let mut old: HashMap<String, (i64, i64, i64)> = self
            .conn
            .prepare("SELECT path,id,mtime,size FROM files")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
            .collect::<rusqlite::Result<_>>()?;
        let mut jobs = Vec::new();
        for p in paths {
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
            let prev = old.remove(rel.as_ref());
            if prev.is_some_and(|(_, t, l)| (t, l) == (mtime, size)) {
                continue;
            }
            jobs.push((p, rel, mtime, size, prev.map(|v| v.0)));
        }
        let mut removed = if prune {
            old.into_values().map(|r| r.0).collect::<Vec<_>>()
        } else {
            vec![]
        };
        let total = jobs.len() + removed.len();
        if total == 0 {
            return Ok(0);
        }
        progress(0, total);
        self.conn
            .execute_batch("PRAGMA cache_size=-16384; PRAGMA wal_autocheckpoint=8192;")?;
        let jobs = jobs.into_iter();
        let (send, receive) = std::sync::mpsc::sync_channel(8);
        let queue = std::sync::Mutex::new(jobs);
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get().min(6));
        std::thread::scope(|scope| -> Result<()> {
            for _ in 0..workers {
                let queue = &queue;
                let tx = send.clone();
                scope.spawn(move || {
                    loop {
                        let Some((path, rel, t, size, id)) = queue.lock().unwrap().next() else {
                            break;
                        };
                        let data = fs::read_to_string(path).ok().map(|s| {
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
                });
            }
            drop(send);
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
                    let mut def = tx.prepare_cached("INSERT INTO defs VALUES(?,?,?,?,?)")?;
                    let mut remove = |id: i64| -> Result<()> {
                        del_defs.execute([id])?;
                        del_words.execute([id])?;
                        del_file.execute([id])?;
                        Ok(())
                    };
                    for _ in 0..(total - done).min(512) {
                        done += 1;
                        if let Some(id) = removed.pop() {
                            remove(id)?;
                            continue;
                        }
                        let (rel, t, size, id, data) = receive.recv()?;
                        if let Some(id) = id {
                            remove(id)?;
                        }
                        let Some((hits, s)) = data else { continue };
                        add.execute(params![rel, t, size])?;
                        let id = tx.last_insert_rowid();
                        term.execute(params![id, s])?;
                        for h in hits {
                            def.execute(params![id, h.label, h.line, h.col, h.detail])?;
                        }
                    }
                }
                tx.commit()?;
                progress(done, total);
            }
            Ok(())
        })?;
        Ok(total)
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
            "ORDER BY name COLLATE NOCASE LIMIT 300"
        };
        let sql = format!(
            "SELECT path,name,line,col,detail FROM defs JOIN files ON files.id=defs.file WHERE {filter} AND (?2='' OR substr(path,1,length(?2))=?2) {limit}"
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
            .query_map([arg, prefix], |r| {
                Ok(Hit {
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
pub fn definitions(path: &Path, src: &str, at: usize, indices: &[Index]) -> Result<Vec<Hit>> {
    let (name, start) = word(src, at);
    if name.is_empty() {
        return Ok(vec![]);
    }
    if language(path) == "go" && src[..start].trim_end().ends_with('.') {
        if let Some(found) = go::resolve(path, src, start, name, indices) {
            return Ok(found);
        }
    }
    let mut hits = symbols(path, src)
        .into_iter()
        .filter(|h| h.label == name)
        .collect::<Vec<_>>();
    for index in indices {
        hits.extend(
            index
                .find(name, true)?
                .into_iter()
                .filter(|h| h.path != path && language(&h.path) == language(path)),
        );
    }
    let left = src[..start].trim_end();
    let recv = left
        .strip_suffix('.')
        .map(|s| word(s, s.len()).0)
        .unwrap_or("");
    let mut ty = receiver_type(left, recv);
    if language(path) == "go" && !recv.is_empty() {
        let assign = regex::Regex::new(&format!(
            r"\b{}\s*:?=\s*(?:(\w+)\.)?(\w+)\(",
            regex::escape(recv)
        ))?;
        if let Some(c) = assign.captures_iter(left).last() {
            let mut types = vec![];
            for idx in indices {
                for h in idx.find(&c[2], true)? {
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
    if let Some(root) = indices
        .iter()
        .map(|i| &i.root)
        .filter(|r| path.starts_with(r))
        .max_by_key(|r| r.components().count())
    {
        let dir = project(path, root);
        if hits.iter().any(|h| h.path.starts_with(&dir)) {
            hits.retain(|h| h.path.starts_with(&dir));
        }
    }
    hits.sort_unstable_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
    hits.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.col == b.col);
    hits.sort_by_key(|h| {
        let scope = h.detail.split_once(" · ").map(|a| a.0);
        let matched = scope.is_some() && scope == ty.as_deref()
            || !recv.is_empty() && h.path.parent().is_some_and(|p| base(p) == recv);
        (!matched, h.path != path, h.path.parent() != path.parent())
    });
    Ok(hits)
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
    pub fn stream(
        self,
        paths: Vec<&Path>,
        query: &str,
        refs: bool,
        cancel: &std::sync::atomic::AtomicBool,
        mut emit: impl FnMut(Vec<Hit>),
    ) -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        if query.is_empty() || cancel.load(Relaxed) {
            return Ok(());
        }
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
        let re = regex::RegexBuilder::new(&pattern)
            .case_insensitive(!refs && !self.sensitive && !query.starts_with("re:"))
            .build()?;
        let next = AtomicUsize::new(0);
        let count = AtomicUsize::new(0);
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        std::thread::scope(|scope| {
            for _ in 0..4.min(paths.len()) {
                let tx = tx.clone();
                let (next, count, paths) = (&next, &count, &paths);
                let re = re.clone();
                scope.spawn(move || {
                    while !cancel.load(Relaxed) && count.load(Relaxed) < 500 {
                        let Some(&path) = paths.get(next.fetch_add(1, Relaxed)) else {
                            break;
                        };
                        if !fs::metadata(path).is_ok_and(|m| m.len() <= 8 * 1024 * 1024) {
                            continue;
                        }
                        let Ok(s) = fs::read_to_string(path) else {
                            continue;
                        };
                        if s.contains('\0') || !re.is_match(&s) || (refs && bundled(path, &s)) {
                            continue;
                        }
                        let mut out = match_file(path, &s, &re, query, refs);
                        if !out.is_empty() {
                            let used = count.fetch_add(out.len(), Relaxed);
                            if used >= 500 {
                                break;
                            }
                            out.truncate(500 - used);
                            if tx.send(out).is_err() {
                                break;
                            }
                        }
                    }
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
        Ok(())
    }
}
fn match_file(path: &Path, s: &str, re: &regex::Regex, query: &str, refs: bool) -> Vec<Hit> {
    let mut out = vec![];
    if refs {
        if let Some(t) = parse(language(path), s) {
            walk(t.root_node(), |n| {
                if out.len() >= 500 || !ident(n) || text(n, s) != query {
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
            if let Some(m) = re.find(body) {
                let start = body.ceil_char_boundary(m.start().saturating_sub(55));
                out.push(Hit {
                    path: path.to_owned(),
                    line,
                    col: m.start(),
                    label: body[start..].trim().chars().take(150).collect(),
                    detail: String::new(),
                });
                if out.len() >= 500 {
                    break;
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
            search(&files, "re:H.llo", false, &AtomicBool::new(false))?.len(),
            2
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
