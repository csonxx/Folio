// Direct, local source imports only. Do not execute Python or Dart configuration.
use super::*;
fn read(root: &Path, file: &Path, name: &str) -> Vec<Hit> {
    let Ok(p) = file.canonicalize() else {
        return vec![];
    };
    if !root.canonicalize().is_ok_and(|r| p.starts_with(r))
        || !p
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
    {
        return vec![];
    }
    let Ok(body) = fs::read_to_string(&p) else {
        return vec![];
    };
    symbols(file, &body)
        .into_iter()
        .filter(|h| h.label == name && !h.detail.contains(" · "))
        .collect()
}
pub(super) fn direct(
    root: &Path,
    path: &Path,
    src: &str,
    at: usize,
    name: &str,
) -> Option<Vec<Hit>> {
    let parent = path.parent()?;
    let qualifier = src[..at]
        .trim_end()
        .strip_suffix('.')
        .map(|s| word(s, s.len()).0);
    let mut out = vec![];
    match language(path) {
        "python" => {
            let mut budget = 32;
            return python(root, path, src, at, name, qualifier, &mut budget);
        }
        "dart" => {
            let import=regex::Regex::new(r#"(?m)^\s*import\s+['"]([^'"]+)['"](?:\s+as\s+(\w+))?((?:\s+(?:show|hide)\s+[\w,\s]+)?)\s*;"#).ok()?;
            let mut seen = std::collections::HashSet::new();
            for row in import.captures_iter(src) {
                if row.get(2).map(|v| v.as_str()) != qualifier || !visible(&row[3], name) {
                    continue;
                }
                if let Some(target) = dart_uri(root, parent, &row[1]) {
                    dart_export(root, &target, name, &mut seen, &mut out);
                }
            }
            out.sort_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
            if !seen.is_empty() {
                return Some(out);
            }
        }
        _ => return None,
    }
    (!out.is_empty()).then_some(out)
}
#[test]
fn aliases_resolve_inside_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::create_dir(dir.join("lib"))?;
    fs::write(dir.join("lib/api.py"), "def fetch(): pass\n")?;
    fs::write(dir.join("pubspec.yaml"), "name: demo\n")?;
    fs::write(dir.join("lib/api.dart"), "void fetch() {}\n")?;
    for (path, src, key) in [
        (
            "lib/main.py",
            "from .api import fetch as load\nload()",
            "load",
        ),
        (
            "main.dart",
            "import 'package:demo/api.dart' as api;\nvoid main(){api.fetch();}",
            "fetch",
        ),
    ] {
        let result = direct(dir, &dir.join(path), src, src.rfind(key).unwrap(), key).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].label, "fetch");
    }
    Ok(())
}

// Follow explicit imports without importing a user's interpreter or executing packages.
fn python(
    root: &Path,
    path: &Path,
    src: &str,
    at: usize,
    name: &str,
    qualifier: Option<&str>,
    budget: &mut usize,
) -> Option<Vec<Hit>> {
    if *budget == 0 {
        return Some(vec![]);
    }
    *budget -= 1;
    let tree = parse("python", src)?;
    let wanted = qualifier.unwrap_or(name);
    let mut imports = vec![];
    let mut shadow = None;
    walk(tree.root_node(), |n| {
        if n.start_byte() >= at {
            return;
        }
        let mut parent = n.parent();
        while let Some(node) = parent {
            if matches!(
                node.kind(),
                "function_definition" | "class_definition" | "lambda"
            ) && node.end_byte() < at
            {
                return;
            }
            parent = node.parent();
        }
        if matches!(n.kind(), "assignment" | "parameters") {
            let mut c = n.walk();
            for id in n.named_children(&mut c) {
                if n.kind() == "assignment" && Some(id) != field(n, "left") {
                    continue;
                }
                let id = field(id, "name").unwrap_or(id);
                if text(id, src) == wanted {
                    shadow = Some(id);
                }
            }
        }
        if !matches!(n.kind(), "import_statement" | "import_from_statement") {
            return;
        }
        let from = field(n, "module_name").map(|m| text(m, src));
        let mut c = n.walk();
        for item in n.children_by_field_name("name", &mut c) {
            let target = field(item, "name").unwrap_or(item);
            let raw = text(target, src);
            let alias = field(item, "alias").map(|a| text(a, src)).unwrap_or(raw);
            if alias != wanted {
                continue;
            }
            imports.push((n.start_byte(), from, raw));
        }
    });
    if let Some(id) = shadow
        && imports
            .last()
            .is_none_or(|(start, _, _)| id.start_byte() > *start)
    {
        if qualifier.is_some() {
            return None;
        }
        let pos = id.start_position();
        return Some(vec![Hit {
            matched: None,
            path: path.into(),
            line: pos.row,
            col: pos.column,
            label: wanted.into(),
            detail: "local".into(),
        }]);
    }
    let (_, from, raw) = imports.last().copied()?;
    let (module, item) = match (from, qualifier) {
        (Some(m), None) => (m.to_owned(), raw),
        (None, Some(_)) => (raw.to_owned(), name),
        (Some(m), Some(_)) => (
            format!("{m}{}{raw}", if m.ends_with('.') { "" } else { "." }),
            name,
        ),
        _ => return None,
    };
    let dots = module.bytes().take_while(|&b| b == b'.').count();
    let parent = path.parent()?;
    let dirs = if dots > 0 {
        vec![parent.ancestors().nth(dots - 1)?.to_owned()]
    } else {
        vec![root.into(), root.join("src"), parent.into()]
    };
    for dir in dirs {
        let target = dir.join(module[dots..].replace('.', "/"));
        for file in [
            target.join("__init__.py"),
            target.with_extension("py"),
            target.with_extension("pyi"),
        ] {
            if !file.is_file()
                || !file
                    .canonicalize()
                    .ok()?
                    .starts_with(root.canonicalize().ok()?)
            {
                continue;
            }
            let found = read(root, &file, item);
            if !found.is_empty() {
                return Some(found);
            }
            if file.metadata().ok()?.len() <= 2 * 1024 * 1024 {
                let body = fs::read_to_string(&file).ok()?;
                if let Some(found) = python(root, &file, &body, body.len(), item, None, budget) {
                    return Some(found);
                }
            }
        }
    }
    None
}

#[test]
fn multiple_imports_and_shadowing() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("lib"))?;
    fs::write(
        root.join("lib/__init__.py"),
        "from .inner import api as fetch\n",
    )?;
    fs::write(root.join("lib/inner.py"), "def api(): pass\n")?;
    let src = "from lib import (a,\n fetch as load,)\nload()\ndef foo(load):\n    load()\n";
    let p = root.join("entry.py");
    let hits = direct(root, &p, src, src.find("load()").unwrap(), "load").unwrap();
    assert_eq!(hits[0].path, root.join("lib/inner.py"));
    let hits = direct(root, &p, src, src.rfind("load").unwrap(), "load").unwrap();
    assert_eq!(hits[0].line, 3);
    Ok(())
}
#[test]
fn dart_accessors_and_closures() {
    let src = "class U { U.named(); String get name => 'x'; set enabled(bool x) {} } extension UserExt on U { String label()=>name; } final onEvent=(int i)=>i;";
    let hits = declarations("dart", Path::new("u.dart"), src);
    for name in ["named", "name", "enabled", "UserExt", "label", "onEvent"] {
        assert!(
            hits.iter()
                .any(|(h, f)| h.label == name && (*f || name == "UserExt")),
            "{name}: {hits:?}"
        );
    }
}

fn visible(clause: &str, name: &str) -> bool {
    let mut parts = clause
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty());
    match parts.next() {
        Some("show") => parts.any(|s| s == name),
        Some("hide") => !parts.any(|s| s == name),
        _ => true,
    }
}
fn dart_uri(root: &Path, parent: &Path, uri: &str) -> Option<PathBuf> {
    let file = if let Some(package) = uri.strip_prefix("package:") {
        let (pkg, tail) = package.split_once('/')?;
        let dir = parent
            .ancestors()
            .take_while(|p| p.starts_with(root))
            .find(|d| d.join("pubspec.yaml").exists())?;
        if fs::read_to_string(dir.join("pubspec.yaml"))
            .ok()?
            .lines()
            .any(|l| l.strip_prefix("name:").is_some_and(|n| n.trim() == pkg))
        {
            dir.join("lib").join(tail)
        } else {
            let config = dir
                .ancestors()
                .take_while(|d| d.starts_with(root))
                .map(|d| d.join(".dart_tool/package_config.json"))
                .find(|p| p.is_file())?
                .canonicalize()
                .ok()?;
            if !config.starts_with(root.canonicalize().ok()?)
                || config.metadata().ok()?.len() > 2 * 1024 * 1024
            {
                return None;
            }
            let value: serde_json::Value = serde_json::from_slice(&fs::read(&config).ok()?).ok()?;
            let spec = value["packages"]
                .as_array()?
                .iter()
                .find(|p| p["name"] == pkg)?;
            let base = url::Url::from_file_path(&config)
                .ok()?
                .join(spec["rootUri"].as_str()?)
                .ok()?
                .to_file_path()
                .ok()?;
            base.join(spec["packageUri"].as_str().unwrap_or(""))
                .join(tail)
        }
    } else if !uri.contains(':') {
        parent.join(uri)
    } else {
        return None;
    };
    let canon = file.canonicalize().ok()?;
    let rel = canon.strip_prefix(root.canonicalize().ok()?).ok()?;
    (language(&canon) == "dart").then(|| root.join(rel))
}
fn dart_export(
    root: &Path,
    path: &Path,
    name: &str,
    seen: &mut std::collections::HashSet<PathBuf>,
    out: &mut Vec<Hit>,
) {
    if seen.len() >= 32
        || !seen.insert(path.to_owned())
        || !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
    {
        return;
    }
    let Ok(body) = fs::read_to_string(path) else {
        return;
    };
    let local: Vec<_> = symbols(path, &body)
        .into_iter()
        .filter(|h| h.label == name && !h.detail.contains(" · "))
        .collect();
    if !local.is_empty() {
        out.extend(local);
        return;
    }
    let export = regex::Regex::new(
        r#"(?m)^\s*export\s+['"]([^'"]+)['"]((?:\s+(?:show|hide)\s+[\w,\s]+)?)\s*;"#,
    )
    .unwrap();
    for row in export.captures_iter(&body) {
        if visible(&row[2], name)
            && let Some(p) = dart_uri(root, path.parent().unwrap(), &row[1])
        {
            dart_export(root, &p, name, seen, out)
        }
    }
}
#[test]
fn dart_local_config_and_cycles() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir_all(root.join(".dart_tool"))?;
    fs::create_dir_all(root.join("vendor/lib"))?;
    fs::write(root.join("pubspec.yaml"), "name: root\n")?;
    fs::write(
        root.join(".dart_tool/package_config.json"),
        r#"{"packages":[{"name":"api","rootUri":"../vendor","packageUri":"lib/"}]}"#,
    )?;
    fs::write(
        root.join("vendor/lib/api.dart"),
        "export 'cycle.dart';\nexport 'fetch.dart' show fetch;",
    )?;
    fs::write(root.join("vendor/lib/cycle.dart"), "export 'api.dart';")?;
    fs::write(
        root.join("vendor/lib/fetch.dart"),
        "void fetch() {}\nvoid other() {}",
    )?;
    for name in ["fetch", "other"] {
        let src = format!("import 'package:api/api.dart' as api;\nvoid main(){{api.{name}();}}");
        let hits = direct(
            root,
            &root.join("main.dart"),
            &src,
            src.rfind(name).unwrap(),
            name,
        )
        .unwrap();
        assert_eq!(hits.len(), usize::from(name == "fetch"));
    }
    Ok(())
}

// Generated regression cases exercise combinations of syntax and project layout.
// They are correlated fixtures, never a statistical estimate of precision.
#[test]
fn multi_checkout_matrix() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut checked = [0; 3];
    for tree in ["main", "copy", "worktree"] {
        for depth in ["", "services", "nested/service"] {
            let root = temp.path().join(tree).join(depth);
            fs::create_dir_all(root.join(".git"))?;
            fs::create_dir_all(root.join("lib/api"))?;
            fs::write(root.join("go.mod"), "module site.example/demo\n")?;
            fs::write(root.join("pubspec.yaml"), "name: demo\n")?;
            for (n, key) in ["Fetch", "GetByID", "Parse2", "Check_Value"]
                .iter()
                .enumerate()
            {
                let pad = "\n".repeat(n + 1);
                let go = root.join("lib/api/api.go");
                let py = root.join("lib/api/source.py");
                let dart = root.join("lib/api/source.dart");
                fs::write(&go, format!("package api\n{pad}func {key}() {{}}\n"))?;
                fs::write(
                    root.join("lib/api/decoy_test.go"),
                    format!("package api_test\nfunc {key}() {{}}\n"),
                )?;
                fs::write(&py, format!("{pad}def {key}(): pass\n"))?;
                fs::write(
                    root.join("lib/api/__init__.py"),
                    format!("from .source import {key} as run\n"),
                )?;
                fs::write(&dart, format!("{pad}void {key}() {{}}\n"))?;
                fs::write(
                    root.join("lib/api/export.dart"),
                    format!("export 'source.dart' show {key};\n"),
                )?;
                for (alias, qual) in [
                    ("", "api"),
                    ("service ", "service"),
                    ("renamed ", "renamed"),
                ] {
                    let src = format!(
                        "package app\nimport {alias}\"site.example/demo/lib/api\"\nfunc main(){{{qual}.{key}()}}"
                    );
                    let p = root.join("main.go");
                    let at = src.rfind(key).unwrap();
                    let hits = definitions(&p, &src, at, &[])?;
                    assert_eq!(hits.len(), 1);
                    assert_eq!((&hits[0].path, hits[0].line, hits[0].col), (&go, n + 2, 5));
                    assert!(confident(&p, &src, at, &hits[0]));
                    checked[0] += 1;
                }
                for (stmt, term) in [
                    (
                        format!("from lib.api.source import (ignore, {key} as call,)"),
                        "call",
                    ),
                    ("from lib.api import run as call".into(), "call"),
                    (format!("from lib.api.source import {key}"), *key),
                ] {
                    let src = format!("{stmt}\n{term}()");
                    let hit = direct(
                        &root,
                        &root.join("main.py"),
                        &src,
                        src.rfind(term).unwrap(),
                        term,
                    )
                    .unwrap();
                    assert_eq!(hit.len(), 1);
                    assert_eq!((&hit[0].path, hit[0].line, hit[0].col), (&py, n + 1, 4));
                    checked[1] += 1;
                }
                for stmt in [
                    "import 'lib/api/source.dart' as api;",
                    "import 'package:demo/api/export.dart' as api;",
                    "import 'lib/api/export.dart' as api hide Other;",
                ] {
                    let src = format!("{stmt}\nvoid main(){{api.{key}();}}");
                    let hit = direct(
                        &root,
                        &root.join("main.dart"),
                        &src,
                        src.rfind(key).unwrap(),
                        key,
                    )
                    .unwrap();
                    assert_eq!(hit.len(), 1);
                    assert_eq!((&hit[0].path, hit[0].line, hit[0].col), (&dart, n + 1, 5));
                    checked[2] += 1;
                }
            }
        }
    }
    assert_eq!(checked, [108, 108, 108]);
    Ok(())
}
