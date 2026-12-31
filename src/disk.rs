use crate::index::{Hit, home, key};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub roots: Vec<PathBuf>,
    pub tabs: Vec<Hit>,
    pub current: Option<PathBuf>,
    pub lang: usize,
    pub light: bool,
}
pub fn persist(path: &Path, content: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(content)?;
    if let Ok(m) = fs::metadata(path) {
        temp.as_file().set_permissions(m.permissions())?;
    }
    temp.persist(path)?;
    Ok(())
}
pub fn session() -> PathBuf {
    home().join("workspace.json")
}
pub fn draft(p: &Path) -> PathBuf {
    home().join("drafts").join(key(p))
}
#[derive(Serialize, Deserialize)]
pub struct Draft {
    pub original: String,
    pub body: String,
}

pub fn hash(s: &str) -> String {
    blake3::hash(s.as_bytes()).to_hex().to_string()
}
pub fn save(p: &Path, expected: &str, body: &str) -> Result<()> {
    let old = fs::read_to_string(p)?;
    ensure!(hash(&old) == expected, "File changed");
    ensure!(
        !p.is_symlink() && !fs::metadata(p)?.permissions().readonly(),
        "Read only"
    );
    persist(p, body.as_bytes())?;
    let _ = fs::remove_file(draft(p));
    Ok(())
}
pub fn read(p: &Path) -> Result<(String, bool)> {
    let f = fs::File::open(p)?;
    ensure!(f.metadata()?.is_file(), "Not a file");
    let large = f.metadata()?.len() > 16 * 1024 * 1024;
    let mut data = vec![];
    f.take(if large {
        1024 * 1024
    } else {
        16 * 1024 * 1024 + 1
    })
    .read_to_end(&mut data)?;
    ensure!(!data.contains(&0), "Binary");
    if large {
        while !data.is_empty() && std::str::from_utf8(&data).is_err_and(|e| e.error_len().is_none())
        {
            data.pop();
        }
    }
    Ok((String::from_utf8(data)?, large))
}
pub fn git(root: &Path, args: &[&str], path: Option<&Path>) -> Result<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(root)
        .args([
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args);
    if let Some(p) = path {
        cmd.arg("--").arg(p);
    }
    let result = cmd.output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(String::from_utf8_lossy(&result.stdout).into_owned())
}
pub fn changes(root: &Path) -> Vec<Hit> {
    git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "--no-renames",
            "-z",
            "-uall",
            "--",
            ".",
        ],
        None,
    )
    .unwrap_or_default()
    .split_terminator('\0')
    .filter_map(|item| {
        let rel = item.get(3..)?;
        let path = root.join(rel);
        Some(Hit {
            path,
            label: item.into(),
            ..Default::default()
        })
    })
    .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_edit() -> Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("file");
        fs::write(&p, "before")?;
        save(&p, &hash("before"), "other")?;
        assert!(save(&p, &hash("before"), "mine").is_err());
        assert_eq!(read(&p)?.0, "other");
        Ok(())
    }
}
