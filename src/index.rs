//! The on-disk index stores declarations only. Resolve uses on demand so memory
//! and write amplification don't scale with every token in the workspace.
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
    let mut out = vec![];
    if let Some(t) = parse(language(path), s) {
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
pub fn scan(root: &Path, mut folders: Option<&mut Vec<PathBuf>>) -> Vec<PathBuf> {
    let mut out: Vec<_> = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.depth() == 0 || !skip(e.path()))
        .build()
        .flatten()
        .filter(|e| {
            if e.depth() > 0 && e.file_type().is_some_and(|t| t.is_dir()) {
                if let Some(dirs) = folders.as_deref_mut() {
                    dirs.push(e.path().to_owned());
                }
            }
            e.file_type().is_some_and(|t| t.is_file())
        })
        .map(|e| e.into_path())
        .collect();
    out.sort_unstable();
    out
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
pub struct Index {
    conn: Connection,
    pub root: PathBuf,
}
impl Index {
    pub fn open(root: &Path) -> Result<Self> {
        let dir = home().join("index");
        fs::create_dir_all(&dir)?;
        let conn = Connection::open(dir.join(format!("{}-v1.db", key(root))))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-4096;
        CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY,path TEXT UNIQUE,mtime INTEGER,size INTEGER);
        CREATE TABLE IF NOT EXISTS defs(file INTEGER,name TEXT,line INTEGER,col INTEGER,detail TEXT);
        CREATE INDEX IF NOT EXISTS by_name ON defs(name COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS by_file ON defs(file);")?;
        Ok(Self {
            conn,
            root: root.into(),
        })
    }
    pub fn sync(&mut self, paths: &[PathBuf]) -> Result<usize> {
        let mut old: HashMap<String, (i64, i64, i64)> = self
            .conn
            .prepare("SELECT path,id,mtime,size FROM files")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
            .collect::<rusqlite::Result<_>>()?;
        let mut changed = 0;
        let tx = self.conn.transaction()?;
        for path in paths {
            if grammar(language(path)).is_none() {
                continue;
            }
            let Some((time, size)) = stamp(path) else {
                continue;
            };
            if size > 8 * 1024 * 1024 {
                continue;
            }
            let Some(rel) = path.strip_prefix(&self.root)?.to_str() else {
                continue;
            };
            let prev = old.remove(rel);
            if let Some((id, t, l)) = prev {
                if (t, l) == (time, size) {
                    continue;
                }
                tx.execute("DELETE FROM defs WHERE file=?", [id])?;
                tx.execute("DELETE FROM files WHERE id=?", [id])?;
            }
            changed += 1;
            let Ok(s) = fs::read_to_string(path) else {
                continue;
            };
            tx.execute(
                "INSERT INTO files(path,mtime,size) VALUES(?,?,?)",
                params![rel, time, size],
            )?;
            let id = tx.last_insert_rowid();
            let mut st = tx.prepare_cached("INSERT INTO defs VALUES(?,?,?,?,?)")?;
            for h in symbols(path, &s) {
                st.execute(params![id, h.label, h.line, h.col, h.detail])?;
            }
        }
        for (id, _, _) in old.values() {
            tx.execute("DELETE FROM defs WHERE file=?", [id])?;
            tx.execute("DELETE FROM files WHERE id=?", [id])?;
            changed += 1;
        }
        tx.commit()?;
        Ok(changed)
    }
    pub fn find(&self, q: &str, exact: bool) -> Result<Vec<Hit>> {
        let filter = if exact {
            "name = ? COLLATE NOCASE AND name = ?1"
        } else {
            "name LIKE ? ESCAPE '\\' ORDER BY name COLLATE NOCASE LIMIT 300"
        };
        let sql = format!(
            "SELECT path,name,line,col,detail FROM defs JOIN files ON files.id=defs.file WHERE {filter}"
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
            .query_map([arg], |r| {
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
    // Rank ambiguous names but keep all candidates, including other packages.
    hits.sort_by_key(|h| {
        let scope = h.detail.split_once(" · ").map(|a| a.0);
        let matched = scope.is_some() && scope == ty.as_deref()
            || !recv.is_empty() && h.path.parent().is_some_and(|p| base(p) == recv);
        (!matched, h.path != path, h.path.parent() != path.parent())
    });
    Ok(hits)
}
pub fn search(
    paths: &[PathBuf],
    query: &str,
    refs: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Hit>> {
    if query.is_empty() {
        return Ok(vec![]);
    }
    let pattern = if refs {
        format!(r"\b{}\b", regex::escape(query))
    } else if let Some(expr) = query.strip_prefix("re:") {
        expr.into()
    } else {
        format!("(?i){}", regex::escape(query))
    };
    let re = regex::Regex::new(&pattern)?;
    let mut out = vec![];
    for path in paths {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        if fs::metadata(path).map_or(true, |m| m.len() > 8 * 1024 * 1024) {
            continue;
        }
        let Ok(s) = fs::read_to_string(path) else {
            continue;
        };
        if s.contains('\0') || !re.is_match(&s) {
            continue;
        }
        if refs {
            if let Some(t) = parse(language(path), &s) {
                walk(t.root_node(), |n| {
                    if out.len() >= 500 || !ident(n) || text(n, &s) != query {
                        return;
                    }
                    if n.parent().and_then(decl) == Some(n) {
                        return;
                    }
                    let mut caller = n.parent();
                    let mut label = query.to_owned();
                    while let Some(p) = caller {
                        if let Some(id) = decl(p) {
                            label = format!("{} → {query}", text(id, &s));
                            break;
                        }
                        caller = p.parent()
                    }
                    let pos = n.start_position();
                    out.push(Hit {
                        path: path.clone(),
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
                    out.push(Hit {
                        path: path.clone(),
                        line,
                        col: m.start(),
                        label: body.trim().chars().take(150).collect(),
                        detail: String::new(),
                    });
                    if out.len() >= 500 {
                        break;
                    }
                }
            }
        }
        if out.len() >= 500 {
            break;
        }
    }
    Ok(out)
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
