//! A manual navigation request owns its server. No daemon or background
//! project analysis survives the request, including the timeout path.
use crate::{
    index::{Hit, base, language},
    locale::Msg,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use url::Url;

fn send(w: &mut impl Write, msg: Value) -> Result<()> {
    let data = serde_json::to_vec(&msg)?;
    write!(w, "Content-Length: {}\r\n\r\n", data.len())?;
    w.write_all(&data)?;
    w.flush()?;
    Ok(())
}
fn response(r: &mut impl BufRead, w: &mut impl Write, id: i64) -> Result<Value> {
    loop {
        let mut len = 0;
        loop {
            let mut line = String::new();
            ensure!(r.read_line(&mut line)? > 0, "LSP EOF");
            if line.trim().is_empty() {
                break;
            }
            if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse::<usize>()?
            }
        }
        ensure!((1..=32 * 1024 * 1024).contains(&len), "LSP size");
        let mut data = vec![0; len];
        r.read_exact(&mut data)?;
        let v: Value = serde_json::from_slice(&data)?;
        if let Some(method) = v["method"].as_str() {
            if !v["id"].is_null() {
                let result = if method == "workspace/configuration" {
                    json!(vec![
                        Value::Null;
                        v["params"]["items"].as_array().map_or(0, Vec::len)
                    ])
                } else {
                    Value::Null
                };
                send(w, json!({"jsonrpc":"2.0","id":v["id"],"result":result}))?;
            }
        } else if v["id"] == id {
            ensure!(v["error"].is_null(), "{}", v["error"]);
            return Ok(v["result"].clone());
        }
    }
}
fn uri(path: &Path) -> Result<String> {
    Ok(Url::from_file_path(path)
        .ok()
        .context("file URI")?
        .to_string())
}
#[cfg(test)]
pub fn lookup(root: &Path, path: &Path, s: &str, at: usize, mode: Msg) -> Result<Vec<Hit>> {
    request(
        root,
        path,
        s,
        at,
        mode,
        &Default::default(),
        Default::default(),
        None,
    )
}
pub fn request(
    root: &Path,
    path: &Path,
    s: &str,
    at: usize,
    mode: Msg,
    buffers: &std::collections::HashMap<std::path::PathBuf, String>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    executable: Option<&Path>,
) -> Result<Vec<Hit>> {
    let lang = language(path);
    let (program, args): (&str, &[&str]) = match lang {
        "go" => ("gopls", &[]),
        "python" => ("basedpyright-langserver", &["--stdio"]),
        "dart" => ("dart", &["language-server", "--protocol=lsp"]),
        "rust" => ("rust-analyzer", &[]),
        "javascript" | "typescript" | "tsx" => ("typescript-language-server", &["--stdio"]),
        _ => anyhow::bail!("LSP · {lang}"),
    };
    let started = std::time::Instant::now();
    if let Some(p) = executable {
        ensure!(
            p.is_absolute() && p.is_file(),
            "Invalid language server path"
        );
    }
    let mut command = Command::new(executable.unwrap_or_else(|| Path::new(program)));
    if lang == "go" {
        command
            .env("GOPROXY", "off")
            .env("GOTOOLCHAIN", "local")
            .env("GOVCS", "*:off");
    }
    let mut child = command
        .args(args)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(program)?;
    let mut r = BufReader::new(child.stdout.take().unwrap());
    let mut w = child.stdin.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let guard = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while !cancel.load(std::sync::atomic::Ordering::Relaxed)
            && start.elapsed() < Duration::from_secs(30)
        {
            if !matches!(
                rx.recv_timeout(Duration::from_millis(50)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    let run = || -> Result<Value> {
        let uri_root = uri(root)?;
        let file = uri(path)?;
        send(
            &mut w,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":std::process::id(),"rootUri":uri_root,"workspaceFolders":[{"name":base(root),"uri":uri_root}],"capabilities":{"general":{"positionEncodings":["utf-16"]}}}}),
        )?;
        response(&mut r, &mut w, 1)?;
        send(
            &mut w,
            json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
        )?;
        send(
            &mut w,
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":file,"languageId":lang,"text":s,"version":1}}}),
        )?;
        for (other, body) in buffers {
            if other == path || !other.starts_with(root) || language(other) != lang {
                continue;
            }
            send(
                &mut w,
                json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri(other)?,"languageId":lang,"text":body,"version":1}}}),
            )?;
        }
        let left = &s[..s.floor_char_boundary(at.min(s.len()))];
        let line = left.matches('\n').count();
        let ch = left.rsplit('\n').next().unwrap().encode_utf16().count();
        let method = match mode {
            Msg::Impl => "textDocument/implementation",
            Msg::FindRefs => "textDocument/references",
            _ => "textDocument/definition",
        };
        send(
            &mut w,
            json!({"jsonrpc":"2.0","id":2,"method":method,"params":{"textDocument":{"uri":file},"position":{"line":line,"character":ch},"context":{"includeDeclaration":false}}}),
        )?;
        response(&mut r, &mut w, 2)
    };
    let mut run = run;
    let res = run();
    let _ = tx.send(());
    let _ = guard.join();
    let res = res?;
    let mut hits = vec![];
    for v in res
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(&res))
    {
        let Some(url) = v["uri"].as_str().or_else(|| v["targetUri"].as_str()) else {
            continue;
        };
        let Ok(p) = Url::parse(url)?.to_file_path() else {
            continue;
        };
        let pos = if v["range"].is_null() {
            &v["targetSelectionRange"]["start"]
        } else {
            &v["range"]["start"]
        };
        let line = pos["line"].as_u64().unwrap_or_default() as usize;
        let ch = pos["character"].as_u64().unwrap_or_default() as usize;
        let body = if p == path {
            s.lines().nth(line).unwrap_or("").to_string()
        } else if let Some(text) = buffers.get(&p) {
            text.lines().nth(line).unwrap_or("").to_string()
        } else {
            std::fs::File::open(&p)
                .ok()
                .and_then(|f| BufReader::new(f).lines().nth(line)?.ok())
                .unwrap_or_default()
        };
        let mut col = 0;
        let mut utf16 = 0;
        for c in body.chars() {
            if utf16 >= ch {
                break;
            }
            col += c.len_utf8();
            utf16 += c.len_utf16();
        }
        hits.push(Hit {
            matched: None,
            path: p,
            line,
            col,
            label: body.trim().chars().take(150).collect(),
            detail: format!("{} · {} ms", program, started.elapsed().as_millis()),
        })
    }
    Ok(hits)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires gopls"]
    fn go() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        std::fs::write(
            root.join("go.mod"),
            "module example.test/folio\n\ngo 1.22\n",
        )?;
        std::fs::write(root.join("a.go"), "package sample\nfunc Hello() {}\n")?;
        let s = "package sample\nfunc run(){ Hello() }\n";
        let path = root.join("b.go");
        std::fs::write(&path, s)?;
        let hits = lookup(&root, &path, s, s.find("Hello").unwrap(), Msg::Precise)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, root.join("a.go"));
        assert_eq!((hits[0].line, hits[0].col), (1, 5));
        let overlay = std::collections::HashMap::from([(
            root.join("a.go"),
            "package sample\n\nfunc Unsaved() {}\n".into(),
        )]);
        let src = s.replace("Hello", "Unsaved");
        let result = request(
            &root,
            &path,
            &src,
            src.find("Unsaved").unwrap(),
            Msg::Precise,
            &overlay,
            Default::default(),
            None,
        )?;
        assert_eq!((result[0].line, result[0].col), (2, 5));
        assert_eq!(
            std::fs::read_to_string(root.join("a.go"))?,
            "package sample\nfunc Hello() {}\n"
        );
        Ok(())
    }
}
