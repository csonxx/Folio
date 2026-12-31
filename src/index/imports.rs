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
            let import=regex::Regex::new(r"(?m)^[ \t]*(?:from\s+([.\w]+)\s+)?import\s+([.\w]+)(?:\s+as\s+(\w+))?[ \t]*(?:#.*)?$").ok()?;
            for row in import.captures_iter(src) {
                let from = row.get(1).map(|v| v.as_str());
                let alias = row.get(3).map(|v| v.as_str()).unwrap_or(&row[2]);
                if qualifier.unwrap_or(name) != alias {
                    continue;
                }
                let (module, item) = match (from, qualifier) {
                    (Some(m), None) => (m.to_owned(), &row[2]),
                    (None, Some(_)) => (row[2].to_owned(), name),
                    (Some(m), Some(_)) => (
                        format!("{m}{}{}", if m.ends_with('.') { "" } else { "." }, &row[2]),
                        name,
                    ),
                    _ => continue,
                };
                let dot = module.bytes().take_while(|b| *b == b'.').count();
                let base = if dot > 0 {
                    parent.ancestors().nth(dot - 1)?
                } else {
                    root
                };
                let target = base.join(module[dot..].replace('.', "/"));
                for file in [target.with_extension("py"), target.join("__init__.py")] {
                    out.extend(read(root, &file, item))
                }
            }
        }
        "dart" => {
            let import =
                regex::Regex::new(r#"(?m)^\s*import\s+['"]([^'"]+)['"](?:\s+as\s+(\w+))?\s*;"#)
                    .ok()?;
            for row in import.captures_iter(src) {
                if row.get(2).map(|v| v.as_str()) != qualifier {
                    continue;
                }
                let uri = &row[1];
                let target = if let Some(package) = uri.strip_prefix("package:") {
                    let (pkg, tail) = package.split_once('/')?;
                    let dir = parent
                        .ancestors()
                        .take_while(|p| p.starts_with(root))
                        .find(|d| d.join("pubspec.yaml").exists())?;
                    if !fs::read_to_string(dir.join("pubspec.yaml"))
                        .ok()?
                        .lines()
                        .any(|l| l.strip_prefix("name:").is_some_and(|n| n.trim() == pkg))
                    {
                        continue;
                    }
                    dir.join("lib").join(tail)
                } else if !uri.contains(':') {
                    parent.join(uri)
                } else {
                    continue;
                };
                out.extend(read(root, &target, name))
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
