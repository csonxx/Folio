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
    pub favorites: Vec<PathBuf>,
    pub sidebar_width: Option<f32>,
    pub compact: bool,
    pub outline_open: bool,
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
    let Ok(top) = git(root, &["rev-parse", "--show-toplevel"], None) else {
        return Vec::new();
    };
    let top = Path::new(top.trim_end_matches(['\n', '\r']));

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
        let path = top.join(rel);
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

pub fn git_choices(root: &Path, worktrees: bool) -> Result<Vec<Hit>> {
    if worktrees {
        Ok(git(root, &["worktree", "list", "--porcelain", "-z"], None)?
            .split('\0')
            .filter_map(|v| v.strip_prefix("worktree "))
            .map(|p| Hit::file(p.into()))
            .collect())
    } else {
        Ok(git(
            root,
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
            None,
        )?
        .lines()
        .map(|label| Hit {
            path: root.into(),
            label: label.to_owned(),
            ..Default::default()
        })
        .collect())
    }
}
pub fn head_text(path: &Path) -> Result<String> {
    let spec = format!("HEAD:./{}", crate::index::base(path));
    git(
        path.parent().unwrap(),
        &["show", "--no-textconv", &spec],
        None,
    )
}
pub fn restore_edit(old: &str, new: &str, line: usize) -> Option<(std::ops::Range<usize>, String)> {
    let diff = similar::TextDiff::from_lines(old, new);
    let bytes = |body: &str, i: usize| {
        body.split_inclusive('\n')
            .take(i)
            .map(str::len)
            .sum::<usize>()
    };
    for op in diff.ops() {
        if op.tag() == similar::DiffTag::Equal {
            continue;
        }
        let range = op.new_range();
        if range.contains(&line)
            || range.is_empty()
                && (line == range.start
                    || range.start == new.lines().count() && line + 1 == range.start)
        {
            let src = op.old_range();
            return Some((
                bytes(new, range.start)..bytes(new, range.end),
                old[bytes(old, src.start)..bytes(old, src.end)].to_owned(),
            ));
        }
    }
    None
}
#[test]
fn reverse_one_hunk() {
    let mut s = "one\n中文\nthree\nfour\n".to_owned();
    let (range, text) = restore_edit("one\ntwo\nthree\n", &s, 1).unwrap();
    s.replace_range(range, &text);
    assert_eq!(s, "one\ntwo\nthree\nfour\n");
}
#[test]
fn first_last_and_missing_newline() {
    for (old, new, line) in [
        ("α\nβ", "β", 0),
        ("z\n", "z\nx", 1),
        ("z\nx", "z\n", 1),
        ("q", "", 0),
        ("a\nс", "a\nс\n", 1),
    ] {
        let (range, text) = restore_edit(old, new, line).unwrap();
        let mut output = new.to_owned();
        output.replace_range(range, &text);
        assert_eq!(output, old);
    }
}
#[test]
fn git_with_spaces() -> Result<()> {
    let d = tempfile::tempdir()?;
    let canonical = d.path().canonicalize()?;
    let root = canonical.as_path();
    git(root, &["init", "-q"], None)?;
    let dir = root.join("sub dir");
    fs::create_dir(&dir)?;
    let p = dir.join("file a.txt");
    fs::write(&p, "hi\n")?;
    git(root, &["add", "."], None)?;
    git(
        root,
        &[
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=Test",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "test",
        ],
        None,
    )?;
    fs::write(&p, "changed\n")?;
    assert_eq!(head_text(&p)?, "hi\n");
    assert_eq!(changes(root)[0].path.canonicalize()?, p);
    assert_eq!(changes(&dir)[0].path.canonicalize()?, p);
    assert_eq!(git_choices(root, false)?.len(), 1);
    assert_eq!(git_choices(root, true)?.len(), 1);
    Ok(())
}

pub fn move_exclusive(from: &Path, to: &Path) -> Result<()> {
    ensure!(!to.starts_with(from), "Invalid destination");
    #[cfg(unix)]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let (src, dst) = (wide(from), wide(to));
        // SAFETY: both paths are NUL-terminated and live for the entire call.
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(src.as_ptr(), dst.as_ptr()) }
            == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}
#[test]
fn move_preserves_existing_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let a = tmp.path().join("旧.go");
    let b = tmp.path().join("new.go");
    fs::write(&a, "one")?;
    fs::write(&b, "two")?;
    assert!(move_exclusive(&a, &b).is_err());
    assert_eq!(fs::read_to_string(&b)?, "two");
    let dir = tmp.path().join("sub");
    fs::create_dir(&dir)?;
    move_exclusive(&a, &dir.join("one.go"))?;
    assert_eq!(fs::read_to_string(dir.join("one.go"))?, "one");
    assert!(move_exclusive(&dir, &dir.join("inner")).is_err());
    Ok(())
}
