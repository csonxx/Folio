use crate::index::{Hit, home, key};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct TabGroup {
    pub name: String,
    pub tabs: Vec<Hit>,
    pub current: PathBuf,
    pub secondary: Option<PathBuf>,
    #[serde(default)]
    pub primary: Option<PathBuf>,
    #[serde(default)]
    pub back: Vec<Hit>,
    #[serde(default)]
    pub forward: Vec<Hit>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub marks: Vec<Hit>,
    pub back: Vec<Hit>,
    pub forward: Vec<Hit>,
    pub edits: Vec<Hit>,
    pub groups: Vec<TabGroup>,
    pub text_all: bool,
    pub recent: Vec<PathBuf>,
    pub projects: Vec<PathBuf>,
    pub pins: Vec<PathBuf>,
    pub zoom: Option<f32>,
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
    prepare_profile(path, content)?.persist(path)?;
    Ok(())
}
pub fn prepare_profile(path: &Path, content: &[u8]) -> Result<tempfile::NamedTempFile> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(content)?;
    if let Ok(m) = fs::metadata(path) {
        temp.as_file().set_permissions(m.permissions())?;
    }
    Ok(temp)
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
pub fn recovered(p: &Path) -> Result<Option<Draft>> {
    match fs::read(draft(p)) {
        Ok(data) => Ok(Some(serde_json::from_slice(&data)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub fn unchanged(p: &Path, expected: &str) -> bool {
    !p.is_symlink() && read(p).is_ok_and(|(text, large)| !large && hash(&text) == expected)
}
pub fn save(p: &Path, expected: &str, body: &str) -> Result<()> {
    let temp = prepare_save(p, expected, body)?;
    publish(p, expected, temp)
}
pub fn prepare_save(p: &Path, expected: &str, body: &str) -> Result<tempfile::NamedTempFile> {
    ensure!(unchanged(p, expected), "File changed");
    ensure!(
        !p.is_symlink() && !fs::metadata(p)?.permissions().readonly(),
        "Read only"
    );
    // Stage the complete file first. Recheck the destination just before replacement.
    let mut tmp = tempfile::NamedTempFile::new_in(p.parent().unwrap())?;
    tmp.write_all(body.as_bytes())?;
    tmp.as_file()
        .set_permissions(fs::metadata(p)?.permissions())?;
    #[cfg(unix)]
    rustix::fs::fsync(tmp.as_file())?;
    #[cfg(not(unix))]
    tmp.as_file().sync_data()?;
    Ok(tmp)
}
pub fn publish(p: &Path, expected: &str, tmp: tempfile::NamedTempFile) -> Result<()> {
    ensure!(!fs::metadata(p)?.permissions().readonly(), "Read only");
    ensure!(unchanged(p, expected), "File changed");
    tmp.persist(p)?;
    let _ = fs::remove_file(draft(p));
    Ok(())
}
pub fn read(p: &Path) -> Result<(String, bool)> {
    let f = fs::File::open(p)?;
    ensure!(f.metadata()?.is_file(), "Not a file");
    let large = f.metadata()?.len() > 16 * 1024 * 1024;
    let mut data = vec![];
    f.take(if large { PAGE } else { 16 * 1024 * 1024 + 1 })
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
pub fn scratch(p: &Path) -> bool {
    p.parent() == Some(home().join("scratch").as_path())
}
pub fn new_scratch(name: &str) -> Result<PathBuf> {
    let dir = home().join("scratch");
    fs::create_dir_all(&dir)?;
    for n in 1.. {
        let p = dir.join(format!("{name}-{n}"));
        match fs::File::create_new(&p) {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}
pub fn save_copy(src: &Path, dst: &Path, body: Option<&str>) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(dst.parent().unwrap())?;
    if let Some(text) = body {
        tmp.write_all(text.as_bytes())?
    } else {
        let mut f = fs::File::open(src)?;
        let before = f.metadata()?;
        let n = std::io::copy(&mut f, &mut tmp)?;
        ensure!(
            n == before.len() && f.metadata()?.modified()? == before.modified()?,
            "Source changed during copy"
        );
    }
    tmp.persist_noclobber(dst)?;
    Ok(())
}
pub const PAGE: u64 = 128 * 1024;
pub fn page(path: &Path, at: u64) -> Result<(u64, String)> {
    use std::io::{Seek, SeekFrom};
    let mut f = fs::File::open(path)?;
    let at = at.min(f.metadata()?.len().saturating_sub(1));
    f.seek(SeekFrom::Start(at))?;
    let mut b = vec![];
    f.take(PAGE).read_to_end(&mut b)?;
    let skip = b.iter().take(3).take_while(|c| **c & 0xc0 == 0x80).count();
    let mut b = b.split_off(skip);
    ensure!(!b.contains(&0), "Binary");
    if let Err(e) = std::str::from_utf8(&b)
        && e.error_len().is_none()
    {
        b.truncate(e.valid_up_to());
    }
    Ok((at + skip as u64, String::from_utf8(b)?))
}
pub fn offset(path: &Path, line: usize, col: usize) -> Result<u64> {
    use std::io::{BufRead, BufReader};
    let mut f = BufReader::new(fs::File::open(path)?);
    let mut pos = 0;
    for _ in 0..line {
        let n = f.skip_until(b'\n')?;
        if n == 0 {
            break;
        }
        pos += n;
    }
    Ok((pos + col) as u64)
}
#[test]
fn paged_copy_and_navigation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("large");
    let b = dir.path().join("copy");
    let data = "汉字\n".repeat(2500000);
    fs::write(&a, &data)?;
    assert!(read(&a)?.1);
    assert!(page(&a, PAGE - 1)?.1.contains("汉字"));
    assert_eq!(offset(&a, 2000000, 3)?, 14000003);
    save_copy(&a, &b, None)?;
    assert_eq!(fs::read(&b)?, data.as_bytes());
    assert!(save_copy(&a, &b, Some("no")).is_err());
    Ok(())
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
    git(&dir, &["--literal-pathspecs", "add"], Some(&p))?;
    assert!(git(&dir, &["diff", "--cached"], Some(&p))?.contains("+changed"));
    git(
        &dir,
        &["--literal-pathspecs", "restore", "--staged"],
        Some(&p),
    )?;
    assert!(git(&dir, &["diff", "--cached"], Some(&p))?.is_empty());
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

#[test]
fn never_recreate_or_truncate_on_save() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("deleted");
    assert!(save(&p, &hash("before"), "mine").is_err());
    assert!(!p.exists());
    fs::write(&p, "after!")?;
    assert!(save(&p, &hash("before"), "mine").is_err());
    assert_eq!(fs::read(&p)?, b"after!");
    fs::File::create(&p)?.set_len(17 * 1024 * 1024)?;
    assert!(save(&p, &hash("before"), "mine").is_err());
    assert_eq!(fs::metadata(p)?.len(), 17 * 1024 * 1024);
    Ok(())
}

// Stage only the verified buffer version. A subsequent edit must stay unstaged.
// Use Git's path-aware clean filters, without reopening the worktree as input.
pub fn stage_checked(p: &Path, expected: &str) -> Result<String> {
    let top = git(p.parent().unwrap(), &["rev-parse", "--show-toplevel"], None)?;
    let dir = PathBuf::from(top.trim_end_matches(['\n', '\r'])).canonicalize()?;
    let root = dir.as_path();
    let path = p.canonicalize()?;
    let rel = path.strip_prefix(root)?;
    #[cfg(windows)]
    let rel = rel
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Invalid path"))?
        .replace('\\', "/");
    let (body, large) = read(p)?;
    ensure!(
        !large && !p.is_symlink() && hash(&body) == expected,
        "File changed"
    );
    let entry = git(
        root,
        &["--literal-pathspecs", "ls-files", "--stage"],
        Some(rel.as_ref()),
    )?;
    ensure!(entry.lines().count() <= 1, "Resolve the Git conflict first");
    if entry.is_empty() {
        let status = std::process::Command::new("git")
            .current_dir(root)
            .args(["check-ignore", "-q", "--"])
            .arg(&rel)
            .status()?;
        ensure!(status.code() == Some(1), "File ignored by Git");
    }

    let mut input = tempfile::tempfile()?;
    input.write_all(body.as_bytes())?;
    std::io::Seek::rewind(&mut input)?;
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(["hash-object", "-w", "--stdin", "--path"])
        .arg(&rel)
        .stdin(input)
        .output()?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let id = std::str::from_utf8(&out.stdout)?.trim();
    let mode = if entry.starts_with("100755 ") {
        "100755"
    } else {
        "100644"
    };
    #[cfg(unix)]
    let mode = if git(root, &["config", "--bool", "core.filemode"], None)
        .is_ok_and(|v| v.trim() == "true")
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(p)?.permissions().mode() & 0o100 != 0 {
            "100755"
        } else {
            "100644"
        }
    } else {
        mode
    };
    ensure!(unchanged(p, expected), "File changed");
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(["update-index", "--add", "--cacheinfo", mode, id])
        .arg(&rel)
        .output()?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::new())
}

// One writer per profile. Additional application processes get a recoverable
// profile of their own, including a stable namespace for drafts and sessions.
#[cfg(feature = "desktop")]
pub fn lock_profile() -> Result<fs::File> {
    let base = home();
    for n in 0..128 {
        let dir = if n == 0 {
            base.clone()
        } else {
            base.join(format!("instance-{n}"))
        };
        fs::create_dir_all(&dir)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("instance.lock"))?;
        match lock.try_lock() {
            Ok(()) => {
                if n > 0 {
                    crate::index::DATA_OVERRIDE
                        .set(dir)
                        .map_err(|_| anyhow::anyhow!("Profile busy"))?;
                }
                return Ok(lock);
            }
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    anyhow::bail!("All profiles are busy")
}

// A multi-file rename cannot be atomic. Prepare all writes first, retain the
// original bytes, and only roll back a file if it still contains our write.
pub struct BatchFile {
    path: PathBuf,
    expected: String,
    before: String,
    after: String,
    tmp: tempfile::NamedTempFile,
}
impl BatchFile {
    pub fn prepare(path: PathBuf, expected: String, after: String) -> Result<Self> {
        let (before, large) = read(&path)?;
        ensure!(
            !large && hash(&before) == expected,
            "Changed: {}",
            path.display()
        );
        let tmp = prepare_save(&path, &expected, &after)?;
        Ok(Self {
            path,
            expected,
            before,
            after,
            tmp,
        })
    }
}
pub fn batch_receipt() -> PathBuf {
    home().join("pending-batch.json")
}
#[derive(Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    before: String,
    after: String,
}
fn batch_report(receipt: &Path) -> Result<String> {
    let entries: Vec<Entry> = serde_json::from_slice(&fs::read(receipt)?)?;
    let mut lines = vec![];
    for entry in entries {
        let state = match read(&entry.path) {
            Ok((s, false)) if hash(&s) == entry.after => "✓",
            Ok((s, false)) if hash(&s) == entry.before => "−",
            _ => "?",
        };
        lines.push(format!("{state}  {}", entry.path.display()));
    }
    Ok(lines.join("\n"))
}
pub fn interrupted_report() -> Result<String> {
    let path = batch_receipt();
    let report = batch_report(&path)?;
    // Keep evidence in the profile, never replay writes against a changed checkout.
    let archive = home().join(format!(
        "interrupted-{}.json",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::rename(&path, &archive)?;
    Ok(format!("{}\n\n{report}", archive.display()))
}
#[test]
fn partial_batch_report_is_read_only() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut entries = vec![];
    for value in ["old", "new", "third"] {
        let path = d.path().join(value);
        fs::write(&path, value)?;
        entries.push(Entry {
            path,
            before: hash("old"),
            after: hash("new"),
        });
    }
    let p = d.path().join("receipt");
    fs::write(&p, serde_json::to_vec(&entries)?)?;
    let report = batch_report(&p)?;
    assert_eq!(
        report
            .lines()
            .map(|s| s.chars().next().unwrap())
            .collect::<String>(),
        "−✓?"
    );
    assert_eq!(fs::read_to_string(d.path().join("third"))?, "third");
    Ok(())
}
pub fn publish_batch(files: Vec<BatchFile>) -> Result<Vec<String>> {
    for f in &files {
        ensure!(
            unchanged(&f.path, &f.expected),
            "Changed: {}",
            f.path.display()
        );
    }
    let receipt = batch_receipt();
    let entries = files
        .iter()
        .map(|f| Entry {
            path: f.path.clone(),
            before: f.expected.clone(),
            after: hash(&f.after),
        })
        .collect::<Vec<_>>();
    let marker = prepare_profile(&receipt, &serde_json::to_vec(&entries)?)?;
    marker.as_file().sync_all()?;
    marker.persist_noclobber(&receipt)?;
    let mut done = Vec::<(PathBuf, String, String)>::new();
    for f in files {
        let result = (|| -> Result<()> {
            ensure!(
                unchanged(&f.path, &f.expected) && !fs::metadata(&f.path)?.permissions().readonly(),
                "File changed"
            );
            f.tmp.persist(&f.path)?;
            Ok(())
        })();
        if let Err(e) = result {
            let mut errors = vec![format!("{} · {e}", f.path.display())];
            for (path, before, after) in done.into_iter().rev() {
                let expected = hash(&after);
                let restore = prepare_save(&path, &expected, &before).and_then(|tmp| {
                    ensure!(unchanged(&path, &expected), "File changed");
                    tmp.persist(&path)?;
                    Ok(())
                });
                if let Err(e) = restore {
                    errors.push(format!("Rollback {} · {e}", path.display()));
                }
            }
            anyhow::bail!("{}", errors.join(" · "));
        }
        done.push((f.path, f.before, f.after));
    }
    if let Err(e) = fs::remove_file(receipt) {
        eprintln!("Folio batch receipt: {e}");
    }
    Ok(done
        .into_iter()
        .map(|(p, _, after)| {
            let _ = fs::remove_file(draft(&p));
            after
        })
        .collect())
}

#[test]
fn batch_preflight_detects_external_change() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut files = Vec::new();
    for name in ["first", "second"] {
        let path = temp.path().join(name);
        fs::write(&path, "before")?;
        files.push(BatchFile::prepare(path, hash("before"), "after".into())?);
    }
    fs::write(temp.path().join("second"), "external")?;
    assert!(publish_batch(files).is_err());
    assert_eq!(fs::read_to_string(temp.path().join("first"))?, "before");
    assert_eq!(fs::read_to_string(temp.path().join("second"))?, "external");
    Ok(())
}

#[cfg(unix)]
pub fn identity(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::symlink_metadata(p).ok()?;
    (m.is_file() && m.nlink() == 1).then(|| (m.dev(), m.ino()))
}

#[test]
fn exact_stage_honors_filters_and_ignored_files() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path().canonicalize()?;
    git(&root, &["init", "-q"], None)?;
    fs::write(root.join(".gitattributes"), "*.txt text eol=lf\n")?;
    fs::write(root.join(".gitignore"), "secret.txt\n")?;
    let sub = root.join("sub dir");
    fs::create_dir(&sub)?;
    fs::write(root.join("demo 1.txt"), "other\n")?;
    let p = sub.join("demo 1.txt");
    fs::write(&p, "expected\r\n")?;
    stage_checked(&p, &hash("expected\r\n"))?;
    fs::write(&p, "external\r\n")?;
    assert!(stage_checked(&p, &hash("expected\r\n")).is_err());
    assert_eq!(
        git(&root, &["show", ":sub dir/demo 1.txt"], None)?,
        "expected\n"
    );
    assert_eq!(
        git(&root, &["ls-files", "-z"], None)?,
        "sub dir/demo 1.txt\0"
    );
    let ignored = sub.join("secret.txt");
    fs::write(&ignored, "private")?;
    assert!(stage_checked(&ignored, &hash("private")).is_err());
    Ok(())
}

pub fn file_location(input: &str) -> (&str, Option<(usize, usize)>) {
    fn point(s: &str) -> Option<(&str, usize)> {
        let (prefix, n) = s.rsplit_once(':')?;
        Some((prefix, n.parse::<usize>().ok()?.checked_sub(1)?))
    }
    match point(input) {
        Some((q, n)) => match point(q) {
            Some((file, line)) => (file, Some((line, n))),
            None => (q, Some((n, 0))),
        },
        None => (input, None),
    }
}
pub fn import_text(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    let file = fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Not a file");
    file.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 4 * 1024 * 1024, "File exceeds 4 MiB");
    let (encoding, n) = encoding_rs::Encoding::for_bom(&bytes).unwrap_or_else(|| {
        (
            if std::str::from_utf8(&bytes).is_ok() {
                encoding_rs::UTF_8
            } else {
                encoding_rs::GBK
            },
            0,
        )
    });
    let text = encoding
        .decode_without_bom_handling_and_without_replacement(&bytes[n..])
        .ok_or_else(|| anyhow::anyhow!("Invalid {}", encoding.name()))?;
    ensure!(!text.contains('\0'), "Binary");
    Ok(text.into_owned())
}
#[test]
fn import_is_strict_and_source_is_untouched() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a");
    for bytes in [&[255, 254, 45, 78][..], &[254, 255, 78, 45], &[0xd6, 0xd0]] {
        fs::write(&p, bytes).unwrap();
        assert_eq!(import_text(&p).unwrap(), "中");
        assert_eq!(fs::read(&p).unwrap(), bytes);
    }
    fs::write(&p, [255, 254, 1]).unwrap();
    assert!(import_text(&p).is_err());
    fs::write(&p, [0, 0, 0]).unwrap();
    assert!(import_text(&p).is_err());
    assert_eq!(file_location(r"C:\a.go:12:3"), (r"C:\a.go", Some((11, 2))));
    assert_eq!(file_location("x:9"), ("x", Some((8, 0))));
    assert_eq!(file_location("x:0"), ("x:0", None));
}

// Only unchanged lines have an unambiguous correspondence in the index.
fn index_line(diff: &str, line: usize) -> Result<usize> {
    fn span(field: Option<&str>, sign: char) -> Result<(usize, usize)> {
        let raw = field
            .and_then(|v| v.strip_prefix(sign))
            .ok_or_else(|| anyhow::anyhow!("Invalid diff"))?;
        let (start, len) = raw.split_once(',').unwrap_or((raw, "1"));
        let len = len.parse::<usize>()?;
        Ok((
            start
                .parse::<usize>()?
                .saturating_sub(usize::from(len != 0)),
            len,
        ))
    }
    let mut mapped = line;
    for header in diff.lines().filter_map(|s| s.strip_prefix("@@ ")) {
        let mut parts = header.split_whitespace();
        let (a, old) = span(parts.next(), '-')?;
        let (b, new) = span(parts.next(), '+')?;
        if line < b {
            break;
        }
        ensure!(line >= b + new, "Cursor is in an unstaged edit");
        mapped = a + old + (line - b - new);
    }
    Ok(mapped)
}
#[test]
fn map_unstaged_lines() -> Result<()> {
    let d = "@@ -2,0 +3,2 @@\n@@ -8,2 +9,0 @@\n";
    assert!(index_line(d, 2).is_err());
    assert_eq!(index_line(d, 5)?, 3);
    assert_eq!(index_line(d, 10)?, 10);
    Ok(())
}
// Apply one Git-generated patch to the index. Keep file modes and other hunks intact.
pub fn stage_hunk(path: &Path, expected: &str, line: usize, reverse: bool) -> Result<String> {
    use std::process::Command;
    ensure!(
        !path.is_symlink() && unchanged(path, expected),
        "File changed"
    );
    let top = git(
        path.parent().unwrap(),
        &["rev-parse", "--show-toplevel"],
        None,
    )?;
    let root = PathBuf::from(top.trim_end_matches(['\n', '\r'])).canonicalize()?;
    let absolute = path.canonicalize()?;
    let rel = absolute.strip_prefix(&root)?;
    let index_id = || -> Result<Vec<u8>> {
        let v = Command::new("git")
            .current_dir(&root)
            .args(["--literal-pathspecs", "ls-files", "--stage", "-z", "--"])
            .arg(rel)
            .output()?;
        ensure!(
            v.status.success()
                && v.stdout
                    .split(|b| *b == 0)
                    .filter(|v| !v.is_empty())
                    .count()
                    == 1,
            "No single index entry"
        );
        Ok(v.stdout)
    };
    let baseline = index_id()?;
    let line = if reverse {
        let patch = Command::new("git")
            .current_dir(&root)
            .args([
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--unified=0",
                "--",
            ])
            .arg(rel)
            .output()?;
        ensure!(patch.status.success(), "Cannot read unstaged changes");
        index_line(std::str::from_utf8(&patch.stdout)?, line)?
    } else {
        line
    };
    let diff = Command::new("git")
        .current_dir(&root)
        .args(["--literal-pathspecs", "diff"])
        .args(reverse.then_some("--cached"))
        .args([
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--unified=3",
            "--",
        ])
        .arg(rel)
        .output()?;
    ensure!(
        diff.status.success(),
        "{}",
        String::from_utf8_lossy(&diff.stderr)
    );
    let body = std::str::from_utf8(&diff.stdout)?;
    ensure!(
        body.starts_with("diff --git ") && !body.contains("\ndiff --git "),
        "No tracked text change"
    );
    let mut blocks = body.split("\n@@ ");
    let header = blocks.next().unwrap();
    let (_, paths) = header
        .split_once("\n--- ")
        .ok_or_else(|| anyhow::anyhow!("No text hunk"))?;
    ensure!(
        !paths.starts_with("/dev/null") && !paths.contains("\n+++ /dev/null"),
        "Use Stage file"
    );
    for block in blocks {
        let at = block
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.strip_prefix('+'))
            .ok_or_else(|| anyhow::anyhow!("Invalid hunk"))?;
        let (start, len) = at.split_once(',').unwrap_or((at, "1"));
        let start = start.parse::<usize>()?.saturating_sub(1);
        if !(start..start + len.parse::<usize>()?.max(1)).contains(&line) {
            continue;
        }
        let mut input = tempfile::tempfile()?;
        writeln!(
            input,
            "--- {paths}\n@@ {}",
            block.strip_suffix('\n').unwrap_or(block)
        )?;
        std::io::Seek::rewind(&mut input)?;
        ensure!(unchanged(path, expected), "File changed");
        ensure!(index_id()? == baseline, "Index changed");
        let result = Command::new("git")
            .current_dir(&root)
            .args(["apply", "--cached", "--whitespace=nowarn"])
            .args(reverse.then_some("--reverse"))
            .arg("-")
            .stdin(input)
            .output()?;
        ensure!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return Ok(String::new());
    }
    anyhow::bail!("No hunk at cursor")
}
#[test]
fn stage_only_selected_hunk() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    git(&root, &["init", "-q"], None)?;
    git(&root, &["config", "core.autocrlf", "false"], None)?;
    let path = root.join("two changes.txt");
    let original = (0..30).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(&path, &original)?;
    git(&root, &["add"], Some(&path))?;
    git(
        &root,
        &[
            "-c",
            "user.name=Folio",
            "-c",
            "user.email=qa@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=disabled",
            "commit",
            "-qm",
            "fixture",
        ],
        None,
    )?;
    let one = original.replace("line 1\n", "中文\n");
    let both = one.replace("line 27\n", "modified\n");
    fs::write(&path, &both)?;
    assert!(stage_hunk(&path, &hash(&original), 1, false).is_err());
    assert!(stage_hunk(&path, &hash(&both), 15, false).is_err());
    stage_hunk(&path, &hash(&both), 1, false)?;
    assert_eq!(git(&root, &["show", ":two changes.txt"], None)?, one);
    assert_eq!(fs::read_to_string(&path)?, both);
    stage_hunk(&path, &hash(&both), 27, false)?;
    assert_eq!(git(&root, &["show", ":two changes.txt"], None)?, both);
    stage_hunk(&path, &hash(&both), 27, true)?;
    assert_eq!(git(&root, &["show", ":two changes.txt"], None)?, one);
    assert!(stage_hunk(&path, &hash(&both), 27, true).is_err());
    stage_hunk(&path, &hash(&both), 1, true)?;
    assert_eq!(git(&root, &["show", ":two changes.txt"], None)?, original);
    assert_eq!(fs::read_to_string(&path)?, both);
    Ok(())
}

pub fn char_offset(path: &Path, line: usize, column: usize) -> Result<u64> {
    use std::io::{Seek, SeekFrom};
    let mut pos = offset(path, line, 0)?;
    let mut f = fs::File::open(path)?;
    f.seek(SeekFrom::Start(pos))?;
    let mut chars = 0;
    let mut buf = [0; 8192];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(pos);
        }
        for &c in &buf[..n] {
            if c == b'\n' || c == b'\r' {
                return Ok(pos);
            }
            if c & 0xc0 != 0x80 {
                if chars == column {
                    return Ok(pos);
                }
                chars += 1;
            }
            pos += 1;
        }
    }
}
#[test]
fn paged_unicode_column() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("column.txt");
    fs::write(&p, "a\r\n中文a\n")?;
    assert_eq!(char_offset(&p, 1, 2)?, 9);
    assert_eq!(char_offset(&p, 1, 100)?, 10);
    Ok(())
}
