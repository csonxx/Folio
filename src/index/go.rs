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
    local_dir(path, import?)
}
fn local_dir(path: &Path, import: &str) -> Option<PathBuf> {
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
    // A replace can redirect a package either inside this module or to a
    // sibling. Never follow a manifest outside its own Git checkout.
    let logical = root
        .ancestors()
        .find(|d| d.join(".git").exists())
        .unwrap_or(root);
    let boundary = logical.canonicalize().ok()?;
    let relative = |m: &str| {
        if import == m {
            Some("")
        } else {
            import.strip_prefix(m)?.strip_prefix('/')
        }
    };
    let mut best = relative(module).map(|tail| (module.len(), root.to_owned(), tail));
    let mut block = false;
    for line in manifest.lines() {
        let line = line.split("//").next()?.trim();
        if line == "replace (" {
            block = true;
            continue;
        }
        if line == ")" {
            block = false;
            continue;
        }
        let Some(rule) = line
            .strip_prefix("replace ")
            .or_else(|| block.then_some(line))
        else {
            continue;
        };
        let Some((left, right)) = rule.split_once("=>") else {
            continue;
        };
        let left = left.trim().trim_matches('"');
        let right = right.trim().trim_matches('"');
        if !(right.starts_with("./") || right.starts_with("../")) || right.contains(['\\', ':']) {
            continue;
        }
        if let Some(tail) = relative(left)
            && best.as_ref().is_none_or(|(n, _, _)| left.len() >= *n)
        {
            best = Some((left.len(), root.join(right), tail));
        }
    }
    // Search only explicitly listed sibling modules of this checkout.
    if let Some(dir) = root
        .ancestors()
        .take_while(|p| p.starts_with(logical))
        .find(|p| p.join("go.work").is_file())
        && let Ok(work) = fs::read_to_string(dir.join("go.work"))
    {
        let mut group = false;
        for line in work.lines() {
            let s = line.split("//").next()?.trim();
            if s == "use (" {
                group = true;
                continue;
            }
            if s == ")" {
                group = false;
                continue;
            }
            let Some(item) = s.strip_prefix("use ").or_else(|| group.then_some(s)) else {
                continue;
            };
            let item = item.trim_matches('"');
            if item.is_empty() || Path::new(item).is_absolute() {
                continue;
            }
            let Ok(folder) = dir.join(item).canonicalize() else {
                continue;
            };
            if !folder.starts_with(&boundary)
                || folder
                    .ancestors()
                    .take_while(|p| *p != boundary)
                    .any(|p| p.join(".git").exists())
            {
                continue;
            }
            let Ok(content) = fs::read_to_string(folder.join("go.mod")) else {
                continue;
            };
            let Some(name) = content
                .lines()
                .find_map(|s| s.trim().strip_prefix("module "))
                .and_then(|s| s.split_whitespace().next())
            else {
                continue;
            };
            let name = name.trim_matches('"');
            if let Some(tail) = relative(name)
                && best.as_ref().is_none_or(|(n, _, _)| name.len() > *n)
            {
                best = Some((name.len(), folder, tail));
            }
        }
    }
    if best.is_none()
        && import
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
        && !import.contains([':', '\\'])
        && root.join("vendor").join(import).is_dir()
    {
        best = Some((0, root.join("vendor"), import));
    }
    let (_, dest, tail) = best?;
    if tail.starts_with('/')
        || tail.contains(['\\', ':'])
        || tail.split('/').any(|p| matches!(p, "." | ".."))
    {
        return None;
    }
    let dir = dest.join(tail).canonicalize().ok()?;
    // A nested module is not part of its parent's import namespace.
    let base = dest.canonicalize().ok()?;
    if !dir.starts_with(&base)
        || dir
            .ancestors()
            .take_while(|p| *p != base)
            .any(|p| p.join("go.mod").is_file())
    {
        return None;
    }
    if !dir.starts_with(&boundary)
        || dir
            .ancestors()
            .take_while(|p| *p != boundary)
            .any(|p| p.join(".git").exists())
    {
        return None;
    }
    Some(logical.join(dir.strip_prefix(boundary).ok()?))
}

#[test]
fn sibling_replace_stays_in_checkout() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    for d in ["repo/.git", "repo/api", "repo/lib/sub", "outside"] {
        fs::create_dir_all(root.join(d))?;
    }
    fs::write(
        root.join("repo/api/go.mod"),
        "module test/api\nreplace (\n test/lib => ../lib // local\n test/external => ../../outside\n)\n",
    )?;
    let file = root.join("repo/api/main.go");
    assert_eq!(
        local_dir(&file, "test/lib/sub"),
        Some(root.join("repo/lib/sub"))
    );
    assert_eq!(local_dir(&file, "test/external"), None);
    Ok(())
}

// Limit work at tab-open time independently of the size of a Go package.
// The selector resolver can read the rest on demand.
pub(super) fn direct_files(root: &Path, path: &Path) -> Vec<PathBuf> {
    let mut files = vec![path.to_owned()];
    if stamp(path).is_none_or(|(_, n)| n > 512 * 1024) {
        return files;
    }
    let Ok(src) = fs::read_to_string(path) else {
        return files;
    };
    let Some(tree) = parse("go", &src) else {
        return files;
    };
    let mut dirs = vec![];
    walk(tree.root_node(), |n| {
        if n.kind() != "import_spec" || dirs.len() >= 8 {
            return;
        }
        if let Some(v) = field(n, "path") {
            let import = text(v, &src).trim_matches(['"', '`']);
            if let Some(dir) = local_dir(path, import).filter(|p| p.starts_with(root)) {
                dirs.push(dir)
            }
        }
    });
    let mut remaining = 1024 * 1024;
    for dir in dirs {
        if dir
            .strip_prefix(root)
            .is_ok_and(|rel| rel.ancestors().any(skip))
        {
            continue;
        }
        let entries = walker(&dir, false).max_depth(Some(1)).build();
        let mut count = 0;
        for entry in entries.flatten().take(128) {
            let p = entry.path();
            if language(p) != "go"
                || base(p).ends_with("_test.go")
                || !entry.file_type().is_some_and(|t| t.is_file())
            {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.len() > remaining || metadata.len() > 256 * 1024 {
                continue;
            }
            remaining -= metadata.len();
            files.push(p.to_owned());
            count += 1;
            if count == 4 {
                break;
            }
        }
    }
    files.sort_unstable();
    files.dedup();
    files
}

pub(super) fn matches_import(path: &Path, src: &str, start: usize, target: &Path) -> bool {
    let Some(tree) = parse("go", src) else {
        return false;
    };
    let Some((recv, false)) = qualifier(&tree, src, start) else {
        return false;
    };
    if let Some(pos) = src[..start].rfind(recv)
        && binding_in(&tree, path, src, pos, recv).is_some()
    {
        return false;
    }
    package_dir(path, src, &tree, recv).is_some_and(|d| target.parent() == Some(d.as_path()))
}
pub(super) fn resolve(
    path: &Path,
    src: &str,
    start: usize,
    name: &str,
    indices: &[Index],
) -> Option<Vec<Hit>> {
    let tree = parse("go", src)?;
    let member = tree
        .root_node()
        .descendant_for_byte_range(start, start + name.len())?;
    if let Some(sel) = member
        .parent()
        .filter(|n| n.kind() == "selector_expression")
        && let Some(var) = field(sel, "operand")
    {
        let expr = if var.kind() == "identifier" {
            binding_expression(&tree, src, var)
        } else {
            Some(var)
        };
        if let Some(expr) = expr
            && let Some((dir, ty)) = imported_receiver(path, src, &tree, expr, indices)
        {
            let mut hits = package_hits(&dir, name, true, indices)?;
            if let Some(ty) = ty {
                let exact = hits
                    .iter()
                    .filter(|h| h.detail.split_once(" · ").is_some_and(|(r, _)| r == ty))
                    .cloned()
                    .collect::<Vec<_>>();
                if !exact.is_empty() {
                    return Some(exact);
                }
            }
            hits.sort_by_key(|h| h.path.clone());
            return Some(hits);
        }
    }
    let (recv, chain) = qualifier(&tree, src, start)?;
    let dir = package_dir(path, src, &tree, recv)?;
    if let Some(pos) = src[..start].rfind(recv)
        && binding_in(&tree, path, src, pos, recv).is_some()
    {
        return None;
    }
    package_hits(&dir, name, chain, indices)
}

fn binding_expression<'t>(
    tree: &'t tree_sitter::Tree,
    src: &str,
    var: Node<'t>,
) -> Option<Node<'t>> {
    let id = binding_in(tree, Path::new(""), src, var.start_byte(), text(var, src))?;
    let pos = tree_sitter::Point::new(id.line, id.col);
    let mut decl = tree
        .root_node()
        .descendant_for_point_range(pos, pos)?
        .parent()?;
    if decl.kind() == "expression_list" {
        decl = decl.parent()?;
    }
    if matches!(decl.kind(), "parameter_declaration" | "var_spec") {
        if let Some(ty) = field(decl, "type") {
            return Some(ty);
        }
        return field(decl, "value")?.named_child(0);
    }
    if decl.kind() == "short_var_declaration" && field(decl, "left")?.named_child_count() == 1 {
        return field(decl, "right")?.named_child(0);
    }
    None
}

// Narrow only on a direct qualified type, literal or one-hop package factory.
// No inference through interface dispatch, casts or multi-result assignments.
fn imported_receiver(
    path: &Path,
    src: &str,
    tree: &tree_sitter::Tree,
    expr: Node,
    indices: &[Index],
) -> Option<(PathBuf, Option<String>)> {
    let raw = text(expr, src);
    let call = expr.kind() == "call_expression";
    let head = if call {
        text(field(expr, "function")?, src)
    } else {
        raw.trim_start_matches(['&', '*']).split('{').next()?
    };
    let (alias, item) = head.split('[').next()?.trim().split_once('.')?;
    let valid = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    if !valid(alias) || !valid(item) {
        return None;
    }
    let pos = expr.start_byte() + raw.find(alias)?;
    if binding_in(tree, path, src, pos, alias).is_some() {
        return None;
    }
    let dir = package_dir(path, src, tree, alias)?;
    if !call {
        return Some((dir, Some(item.into())));
    }
    let mut fns = package_hits(&dir, item, false, indices)?;
    let ty = (|| {
        if fns.len() != 1 {
            return None;
        }
        let hit = fns.pop()?;
        if fs::metadata(&hit.path).ok()?.len() > 8 * 1024 * 1024 {
            return None;
        }
        let body = fs::read_to_string(&hit.path).ok()?;
        let tree = parse("go", &body)?;
        let pos = tree_sitter::Point::new(hit.line, hit.col);
        let func = tree
            .root_node()
            .descendant_for_point_range(pos, pos)?
            .parent()?;
        if func.kind() != "function_declaration" || text(field(func, "name")?, &body) != item {
            return None;
        }
        let ret = field(func, "result")?;
        let ident = text(ret, &body).trim_start_matches('*').split('[').next()?;
        valid(ident).then(|| ident.to_string())
    })();
    Some((dir, ty))
}

fn package_hits(dir: &Path, name: &str, chain: bool, indices: &[Index]) -> Option<Vec<Hit>> {
    if !chain && let Some(idx) = indices.iter().find(|i| dir.starts_with(&i.root)) {
        let mut saved = idx.scoped(name, true, Some(dir)).ok()?;
        saved.retain(|h| {
            h.path.parent() == Some(dir)
                && idx.current(&h.path)
                && !base(&h.path).ends_with("_test.go")
                && h.detail.starts_with("func ")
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
                    matched: None,
                    path: p.clone(),
                    line: pos.row,
                    col: pos.column,
                    label: name.into(),
                    detail: {
                        let signature: String = text(n, &body)
                            .lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(180)
                            .collect();
                        if chain {
                            format!("{} · {signature}", owner(n, &body))
                        } else {
                            signature
                        }
                    },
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
    // A resolved import must never fall back to a namesake in a different package.
    Some(hits)
}

// Prefer lexical bindings on the path from the use to its enclosing functions.
// A declaration in a sibling block or another closure cannot bind this use.
pub(super) fn local_binding(path: &Path, src: &str, start: usize, name: &str) -> Option<Hit> {
    let tree = parse("go", src)?;
    binding_in(&tree, path, src, start, name)
}
fn binding_in(
    tree: &tree_sitter::Tree,
    path: &Path,
    src: &str,
    start: usize,
    name: &str,
) -> Option<Hit> {
    let mut scope = tree
        .root_node()
        .descendant_for_byte_range(start, start + name.len())?;
    loop {
        let mut binding = None;
        let mut inspect = |decl: Node| {
            let mut c = decl.walk();
            for id in decl.children_by_field_name("name", &mut c) {
                if text(id, src) == name {
                    binding = Some(id.start_position());
                }
            }
            if matches!(
                decl.kind(),
                "short_var_declaration" | "range_clause" | "receive_statement"
            ) && text(decl, src).contains(":=")
                && let Some(left) = field(decl, "left")
            {
                for id in left.named_children(&mut c) {
                    if id.kind() == "identifier" && text(id, src) == name {
                        binding = Some(id.start_position());
                    }
                }
            }
        };
        match scope.kind() {
            "statement_list"
            | "block"
            | "if_statement"
            | "for_statement"
            | "expression_switch_statement"
            | "communication_case" => {
                let mut c = scope.walk();
                for n in scope
                    .named_children(&mut c)
                    .take_while(|n| n.end_byte() <= start)
                {
                    match n.kind() {
                        "short_var_declaration" | "range_clause" | "receive_statement" => {
                            inspect(n)
                        }
                        "for_clause" => {
                            if let Some(node) = field(n, "initializer") {
                                inspect(node)
                            }
                        }
                        "var_declaration" | "const_declaration" => walk(n, |d| {
                            if matches!(d.kind(), "var_spec" | "const_spec") {
                                inspect(d)
                            }
                        }),
                        _ => {}
                    }
                }
            }
            "func_literal" | "function_declaration" | "method_declaration" => {
                for key in ["receiver", "parameters", "result"] {
                    if let Some(list) = field(scope, key)
                        && list.kind() == "parameter_list"
                        && list.end_byte() <= start
                    {
                        let mut c = list.walk();
                        for n in list.named_children(&mut c) {
                            inspect(n);
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(p) = binding {
            return Some(Hit {
                matched: None,
                path: path.to_owned(),
                line: p.row,
                col: p.column,
                label: name.to_string(),
                detail: src
                    .lines()
                    .nth(p.row)
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(150)
                    .collect(),
            });
        }
        scope = scope.parent()?;
    }
}
#[test]
fn lexical_shadowing() {
    for (code, line) in [
        ("func Task(){\n Run := func(){}\n Run()\n}", 3),
        ("func Task(Run func()){\n Run()\n}", 2),
        ("func Task(){\n Run := func(){}\n func(){Run()}()\n}", 3),
        ("func Task(){\n {Run := func(){};Run()}\n Run()\n}", 1),
        ("func Task(){\n var Run func()\n Run()\n}", 3),
    ] {
        let src = format!("package sample\nfunc Run(){{}}\n{code}");
        let hits =
            definitions(Path::new("main.go"), &src, src.rfind("Run()").unwrap(), &[]).unwrap();
        assert_eq!(hits[0].line, line, "{code}");
    }
}

// A receiver hint is valid only for a simple, locally typed binding.
// Resolve through the lexical declaration, so an inner variable wins.
pub(super) fn receiver(src: &str, at: usize) -> Option<String> {
    let tree = parse("go", src)?;
    receiver_in(&tree, src, at)
}
pub(super) fn receiver_in(tree: &tree_sitter::Tree, src: &str, at: usize) -> Option<String> {
    let node = tree.root_node().descendant_for_byte_range(at, at + 1)?;
    if let Some(method) = node
        .parent()
        .filter(|p| p.kind() == "method_declaration" && field(*p, "name") == Some(node))
    {
        return Some(owner(method, src));
    }
    let selector = node
        .parent()
        .filter(|p| p.kind() == "selector_expression")?;
    let var = field(selector, "operand").filter(|v| v.kind() == "identifier")?;
    let id = binding_in(tree, Path::new(""), src, var.start_byte(), text(var, src))?;
    let pos = tree_sitter::Point::new(id.line, id.col);
    let mut d = tree
        .root_node()
        .descendant_for_point_range(pos, pos)?
        .parent()?;
    if d.kind() == "expression_list" {
        d = d.parent()?;
    }
    let raw = match d.kind() {
        "parameter_declaration" | "var_spec" => text(field(d, "type")?, src),
        "short_var_declaration" if field(d, "left")?.named_child_count() == 1 => {
            text(field(d, "right")?, src)
                .trim_start_matches('&')
                .split_once('{')?
                .0
        }
        _ => return None,
    };
    let name = raw.trim_start_matches('*').split('[').next()?.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')).then(|| name.into())
}
#[test]
fn explicit_receiver_and_siblings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    for path in [".git", "app", "lib", "lib/api", "app/vendor/third/example"] {
        fs::create_dir_all(root.join(path))?;
    }
    fs::write(root.join("go.work"), "go 1.23\nuse (\n ./app\n ./lib\n)\n")?;
    fs::write(root.join("app/go.mod"), "module app")?;
    fs::write(root.join("lib/go.mod"), "module common")?;
    let path = root.join("app/main.go");
    assert_eq!(local_dir(&path, "common/api"), Some(root.join("lib/api")));
    assert_eq!(
        local_dir(&path, "third/example"),
        Some(root.join("app/vendor/third/example"))
    );
    fs::create_dir(root.join("lib/.git"))?;
    assert!(local_dir(&path, "common/api").is_none());
    let src = "package x\nfunc use(a *UserService,b OrderService){ a.GetByID(); b.GetByID(); { a := &ProductService{}; a.GetByID() } }";
    for ((at, _), kind) in
        src.match_indices("GetByID")
            .zip(["UserService", "OrderService", "ProductService"])
    {
        assert_eq!(receiver(src, at).as_deref(), Some(kind));
    }
    Ok(())
}

#[test]
fn imported_methods_do_not_cross_receivers() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("go.mod"), "module example.test/app\n")?;
    fs::create_dir(root.join("api"))?;
    fs::write(
        root.join("api/auth.go"),
        "package api\ntype Auth struct{}\nfunc (a *Auth) Get(){}\n",
    )?;
    fs::write(
        root.join("api/store.go"),
        "package api\ntype Store[T any] struct{}\nfunc (s *Store[T]) Get(){}\nfunc Build() *Store[int] {return nil}\n",
    )?;
    let p = root.join("main.go");
    let mut idx = Index::open(root)?;
    for _ in 0..2 {
        for body in [
            "func f(s *remote.Store[int]){s.Get()}",
            "func f(){s:=&remote.Store[int]{};s.Get()}",
            "func f(){s:=remote.Build();s.Get()}",
            "func f(){remote.Build().Get()}",
        ] {
            let src = format!("package app\nimport remote \"example.test/app/api\"\n{body}");
            let out = definitions(
                &p,
                &src,
                src.rfind("Get").unwrap(),
                std::slice::from_ref(&idx),
            )?;
            assert_eq!(out.len(), 1, "{body}: {out:?}");
            assert_eq!(out[0].path, root.join("api/store.go"));
        }
        idx.sync(&files(root))?;
    }
    fs::write(root.join("api/go.mod"), "module unrelated.example\n")?;
    assert!(local_dir(&p, "example.test/app/api").is_none());
    Ok(())
}
