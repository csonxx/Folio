use crate::index::*;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io::{self, BufRead},
    path::Path,
    time::Instant,
};

pub fn run(cmd: &str, args: &[OsString]) -> Result<()> {
    if cmd == "--help" {
        println!(
            "folio [folders and files...]\nfolio --index|--bench|--mcp ROOT\nfolio --symbols ROOT PREFIX"
        );
        return Ok(());
    }
    ensure!(
        matches!(cmd, "--bench" | "--mcp" | "--symbols" | "--index"),
        "Try folio --help"
    );
    let root = Path::new(args.first().ok_or_else(|| anyhow::anyhow!("ROOT"))?).canonicalize()?;
    ensure!(root.is_dir(), "ROOT");
    let start = Instant::now();
    let paths = files(&root);
    let mut index = Index::open(&root)?;
    let updated = index.sync(&paths)?;
    let elapsed = start.elapsed().as_millis();
    match cmd {
        "--symbols" => println!(
            "{}",
            serde_json::to_string(&index.find(
                &args.get(1).map(|a| a.to_string_lossy()).unwrap_or_default(),
                false
            )?)?
        ),
        "--mcp" => mcp(&mut index)?,
        _ => {
            let mut report = json!({"files":paths.len(),"updated":updated,"ms":elapsed});
            if cmd == "--bench" {
                let start = Instant::now();
                let warm = index.sync(&files(&root))?;
                report["warm_ms"] = json!(start.elapsed().as_millis());
                report["warm_updated"] = json!(warm);
                let sample = index.find("", false)?;
                let mut durations = vec![];
                for h in &sample {
                    let start = Instant::now();
                    std::hint::black_box(index.find(&h.label, true)?);
                    durations.push(start.elapsed().as_micros());
                }
                durations.sort_unstable();
                report["lookup_p95_us"] = json!(durations.get(durations.len() * 95 / 100));
                report["samples"] = json!(sample.len());
            }
            println!("{report}")
        }
    }
    Ok(())
}
// stdio only. No path parameter, shell, network, or file-write tools.
fn mcp(idx: &mut Index) -> Result<()> {
    for line in io::stdin().lock().lines() {
        let Ok(v) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let Some(id) = v.get("id") else { continue };
        let mut reply = json!({"jsonrpc":"2.0","id":id});
        let params = &v["params"];
        let result = match v["method"].as_str().unwrap_or_default() {
            "initialize" => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"Folio","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => {
                json!({"tools":[{"name":"symbols","description":"Find declarations by prefix in this workspace","inputSchema":{"type":"object","properties":{"prefix":{"type":"string"}},"required":["prefix"]}}]})
            }
            "tools/call"
                if params["name"] == "symbols" && params["arguments"]["prefix"].is_string() =>
            {
                idx.sync(&files(&idx.root))?;
                let mut hits = idx.find(params["arguments"]["prefix"].as_str().unwrap(), false)?;
                for h in &mut hits {
                    h.path = h.path.strip_prefix(&idx.root)?.into();
                }
                json!({"content":[{"type":"text","text":serde_json::to_string(&hits)?}]})
            }
            _ => {
                reply["error"] = json!({"code":-32601,"message":"Unknown request"});
                Value::Null
            }
        };
        if !result.is_null() {
            reply["result"] = result;
        }
        println!("{reply}");
    }
    Ok(())
}
