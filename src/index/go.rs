//! Resolve selectors inside a local Go module even before its index is ready.
use super::*;

fn qualifier<'a>(tree: &tree_sitter::Tree, src: &'a str, at: usize) -> Option<(&'a str, bool)> {
    let mut n = tree
        .root_node()
        .descendant_for_byte_range(at, at + 1)?
        .parent()?;
    let mut chained = false;
    loop {
        let operand = field(n, "operand").or_else(|| field(n, "package"))?;
        match operand.kind() {
            "identifier" | "package_identifier" => return Some((text(operand, src), chained)),
            "call_expression" => {
                chained = true;
                n = field(operand, "function")?;
            }
            _ => return None,
        }
    }
}

fn package_dir(
    path: &Path,
    src: &str,
    tree: &tree_sitter::Tree,
    qualifier: &str,
) -> Option<PathBuf> {
    let mut import = None;
    walk(tree.root_node(), |n| {
        if n.kind() != "import_spec" {
            return;
        }
        let Some(v) = field(n, "path") else { return };
        let value = text(v, src).trim_matches(['"', '`']);
        let name = field(n, "name")
            .map(|x| text(x, src))
            .unwrap_or_else(|| value.rsplit('/').next().unwrap_or(""));
        if name == qualifier {
            import = Some(value);
        }
    });
    let import = import?;
    let root = path
        .ancestors()
        .skip(1)
        .find(|p| p.join("go.mod").is_file())?;
    let manifest = fs::read_to_string(root.join("go.mod")).ok()?;
    let module = manifest
        .lines()
        .find_map(|l| {
            let mut parts = l.split_whitespace();
            if parts.next()? == "module" {
                parts.next()
            } else {
                None
            }
        })?
        .trim_matches('"');
    let tail = if import == module {
        ""
    } else {
        import.strip_prefix(module)?.strip_prefix('/')?
    };
    if tail.contains(['\\', ':']) || tail.split('/').any(|p| matches!(p, "." | "..")) {
        return None;
    }
    let dir = root.join(tail);
    if !dir
        .canonicalize()
        .ok()?
        .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    Some(dir)
}

pub(super) fn resolve(
    path: &Path,
    src: &str,
    start: usize,
    name: &str,
    indices: &[Index],
) -> Option<Vec<Hit>> {
    let tree = parse("go", src)?;
    let (recv, chain) = qualifier(&tree, src, start)?;
    let dir = package_dir(path, src, &tree, recv)?;
    if let Some(idx) = indices.iter().find(|i| dir.starts_with(&i.root)) {
        let mut saved = idx.scoped(name, true, Some(&dir)).ok()?;
        saved.retain(|h| {
            h.path.parent() == Some(&dir)
                && !base(&h.path).ends_with("_test.go")
                && if chain {
                    h.detail.contains(" · func (")
                } else {
                    h.detail.starts_with("func ")
                }
        });
        if !saved.is_empty() {
            return Some(saved);
        }
    }
    let prefix = regex::Regex::new(&format!(
        r"(?m)^[ \t]*(?:func[ \t]+{}|(?:type|const|var)[ \t]+)?{}\b",
        if chain { r"\([^\n)]*\)[ \t]*" } else { "" },
        regex::escape(name)
    ))
    .ok()?;
    let mut hits = vec![];
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if language(&p) != "go"
            || base(&p).ends_with("_test.go")
            || !entry.file_type().is_ok_and(|t| t.is_file())
            || !entry.metadata().is_ok_and(|m| m.len() <= 8 * 1024 * 1024)
        {
            continue;
        }
        let Ok(body) = fs::read_to_string(&p) else {
            continue;
        };
        if !prefix.is_match(&body) {
            continue;
        }
        let Some(tree) = parse("go", &body) else {
            continue;
        };
        let root = tree.root_node();
        let mut cursor = root.walk();
        for top in root.named_children(&mut cursor) {
            let mut add = |n: Node| {
                let Some(id) = decl(n) else { return };
                if text(id, &body) != name {
                    return;
                }
                let pos = id.start_position();
                hits.push(Hit {
                    path: p.clone(),
                    line: pos.row,
                    col: pos.column,
                    label: name.into(),
                    detail: text(n, &body)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(180)
                        .collect(),
                });
            };
            match top.kind() {
                "method_declaration" if chain => add(top),
                "function_declaration" if !chain => add(top),
                "type_declaration" | "const_declaration" | "var_declaration" if !chain => {
                    let mut c = top.walk();
                    for spec in top.named_children(&mut c) {
                        add(spec)
                    }
                }
                _ => {}
            }
        }
    }
    (!hits.is_empty()).then_some(hits)
}
