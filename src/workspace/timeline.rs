// A single ordered writer keeps compression and SQLite off the UI thread.
// Saving source files never depends on local history being writable.
use super::*;
use anyhow::{Result, ensure};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use gpui_kit::component::input::Rope;
use rusqlite::{Connection, params};
use std::{
    io::{Read, Write},
    sync::mpsc::{self, SyncSender},
};

use std::sync::atomic::{AtomicUsize, Ordering};
const QUEUE_BYTES: usize = 24 * 1024 * 1024;
struct Reservation(Arc<AtomicUsize>, usize);
impl Reservation {
    fn reserve(total: &Arc<AtomicUsize>, size: usize) -> Option<Self> {
        total
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_add(size).filter(|v| *v <= QUEUE_BYTES)
            })
            .ok()?;
        Some(Self(total.clone(), size))
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::Relaxed);
    }
}
const MAX: usize = 4 * 1024 * 1024;
type Job = Box<dyn FnOnce(&mut Store) -> Result<()> + Send>;
pub(super) struct Journal {
    queued: Arc<AtomicUsize>,
    jobs: Option<Arc<SyncSender<Job>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    errors: mpsc::Receiver<String>,
    report: mpsc::Sender<String>,
}
impl Drop for Journal {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Journal {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Job>(32);
        let (err, errors) = mpsc::channel();
        let report = err.clone();
        let worker = std::thread::spawn(move || {
            let mut store = None;
            for job in rx {
                let db = match store.as_mut() {
                    Some(s) => s,
                    None => match Store::open(&home().join("history.sqlite")) {
                        Ok(s) => store.insert(s),
                        Err(e) => {
                            let _ = err.send(e.to_string());
                            continue;
                        }
                    },
                };
                if let Err(e) = job(db) {
                    let _ = err.send(e.to_string());
                }
            }
        });
        Self {
            queued: Default::default(),
            jobs: Some(Arc::new(tx)),
            worker: Some(worker),
            errors,
            report,
        }
    }
    pub fn drain(&self) {
        let (tx, rx) = mpsc::channel();
        if self
            .jobs
            .as_ref()
            .unwrap()
            .send(Box::new(move |_| {
                let _ = tx.send(());
                Ok(())
            }))
            .is_ok()
        {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
    pub fn error(&self) -> Option<String> {
        self.errors.try_recv().ok()
    }
    fn request<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> async_channel::Receiver<Result<T>> {
        let (tx, rx) = async_channel::bounded(1);
        let _ = self.jobs.as_ref().unwrap().try_send(Box::new(move |db| {
            let _ = tx.try_send(f(db));
            Ok(())
        }));
        rx
    }
    pub fn track(
        &self,
        path: &Path,
        prefs: &actions::Preferences,
        source: Option<Source>,
    ) -> Track {
        if !allowed(path, prefs) {
            return Track::default();
        }
        Track {
            queued: Some(self.queued.clone()),
            report: Some(self.report.clone()),
            writer: self.jobs.as_ref().map(Arc::downgrade),
            current: source,
            days: prefs.history_days,
            mib: prefs.history_mib,
        }
    }
}
#[derive(Clone)]
pub(super) enum Source {
    Open(Rope, Endings),
    Saved(Arc<str>),
}
impl Source {
    pub fn saved(s: &str) -> Option<Self> {
        (s.len() <= MAX).then(|| Self::Saved(s.into()))
    }
    fn text(&self) -> String {
        match self {
            Self::Open(r, e) => e.encode(r.to_string()),
            Self::Saved(s) => s.to_string(),
        }
    }
}
#[derive(Default)]
pub(super) struct Track {
    queued: Option<Arc<AtomicUsize>>,
    report: Option<mpsc::Sender<String>>,
    writer: Option<std::sync::Weak<SyncSender<Job>>>,
    current: Option<Source>,
    days: u32,
    mib: u32,
}
impl Track {
    pub fn change(&mut self, path: &Path, kind: Msg, body: Option<&str>) {
        if self.writer.is_none() {
            return;
        }
        let next = body.and_then(Source::saved);
        let previous = std::mem::replace(&mut self.current, next.clone());
        if body.is_some() && next.is_none() {
            return;
        }
        self.record(path, kind, previous, next)
    }
    pub fn checkpoint(&self, path: &Path, kind: Msg, body: &str) {
        if self.writer.is_some()
            && let Some(before) = Source::saved(body)
        {
            self.record(path, kind, Some(before), None)
        }
    }
    fn record(&self, path: &Path, kind: Msg, before: Option<Source>, after: Option<Source>) {
        let Some(tx) = self.writer.as_ref().and_then(|v| v.upgrade()) else {
            return;
        };
        if before.is_none() && after.is_none() {
            return;
        }
        let size = [&before, &after]
            .into_iter()
            .filter_map(|it| it.as_ref())
            .map(|s| match s {
                Source::Open(r, Endings::Mixed(raw)) => r.len() + raw.len(),
                Source::Open(r, _) => r.len(),
                Source::Saved(v) => v.len(),
            })
            .sum();
        let Some(guard) = self
            .queued
            .as_ref()
            .and_then(|q| Reservation::reserve(q, size))
        else {
            if let Some(report) = &self.report {
                let _ = report.send("History byte budget exceeded".into());
            }
            return;
        };
        let (path, days, mib) = (path.to_owned(), self.days, self.mib);
        if tx
            .try_send(Box::new(move |db| {
                let _reservation = guard;
                let before = before.map(|s| s.text());
                let after = after.map(|s| s.text());
                db.record(&path, kind, before.as_deref(), after.as_deref(), days, mib)
            }))
            .is_err()
        {
            if let Some(report) = &self.report {
                let _ = report.send("Folio history queue full".into());
            }
        }
    }
}
fn allowed(p: &Path, prefs: &actions::Preferences) -> bool {
    if prefs.history_days == 0
        || prefs.history_mib == 0
        || p.starts_with(home())
        || p.is_symlink()
        || p.to_str().is_none()
    {
        return false;
    }
    let name = base(p).to_lowercase();
    if name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        || name.starts_with("id_")
        || [".pem", ".p12", ".pfx", ".key", ".kdbx", ".jks", ".ovpn"]
            .iter()
            .any(|s| name.ends_with(s))
        || [
            "secret",
            "credential",
            "password",
            "token",
            ".netrc",
            ".npmrc",
            ".pypirc",
            "kubeconfig",
        ]
        .iter()
        .any(|s| name.contains(s))
        || p.ancestors()
            .any(|a| matches!(base(a), ".git" | ".ssh" | ".aws" | ".gnupg" | ".kube"))
    {
        return false;
    }
    if prefs.history_exclude.is_empty() {
        return true;
    }
    let mut b = ignore::gitignore::GitignoreBuilder::new("");
    for rule in &prefs.history_exclude {
        if b.add_line(None, rule).is_err() {
            return false;
        }
    }
    b.build().is_ok_and(|f| {
        !f.matched_path_or_any_parents(
            p.strip_prefix(p.ancestors().last().unwrap()).unwrap_or(p),
            false,
        )
        .is_ignore()
    })
}

struct Store(Connection);
fn reason(m: Msg) -> i64 {
    match m {
        External => 1,
        Missing => 2,
        SaveBatch => 3,
        FormatFile => 4,
        ApplyEdits => 5,
        Rename => 6,
        Trash => 7,
        RestoreVersion => 8,
        SortLines => 9,
        UniqueLines => 10,
        TrimLines => 11,
        Uppercase => 12,
        Lowercase => 13,
        _ => 0,
    }
}
fn label(n: i64) -> Msg {
    match n {
        1 => External,
        2 => RemovedFile,
        3 => SaveBatch,
        4 => FormatFile,
        5 => ApplyEdits,
        6 => Rename,
        7 => Trash,
        8 => RestoreVersion,
        9 => SortLines,
        10 => UniqueLines,
        11 => TrimLines,
        12 => Uppercase,
        13 => Lowercase,
        _ => Save,
    }
}
impl Store {
    fn open(p: &Path) -> Result<Self> {
        fs::create_dir_all(p.parent().unwrap())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(p)?;
        }
        let db = Connection::open(p)?;
        db.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; PRAGMA secure_delete=ON; PRAGMA foreign_keys=ON;
          CREATE TABLE IF NOT EXISTS events(id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER DEFAULT(unixepoch()),path TEXT,reason INTEGER,old TEXT,new TEXT);
          CREATE INDEX IF NOT EXISTS by_file ON events(path,id);
          CREATE TABLE IF NOT EXISTS chunks(hash TEXT PRIMARY KEY, data BLOB NOT NULL);
          CREATE TABLE IF NOT EXISTS parts(version TEXT,seq INTEGER,chunk TEXT,PRIMARY KEY(version,seq)) WITHOUT ROWID;")?;
        Ok(Self(db))
    }
    fn clear(&mut self) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute_batch("DELETE FROM events;DELETE FROM parts;DELETE FROM chunks;")?;
        tx.commit()?;
        self.0.execute_batch("PRAGMA incremental_vacuum")?;
        Ok(())
    }
    fn put(db: &Connection, body: &str) -> Result<String> {
        ensure!(body.len() <= MAX, "History file too large");
        let id = disk::hash(body);
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM parts WHERE version=?)",
            [&id],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(id);
        }
        let mut start = 0;
        let mut seq = 0;
        let data = body.as_bytes();
        // Re-align at line boundaries so most chunks survive edits above them.
        for end in 1..=data.len() {
            let n = end - start;
            if end < data.len()
                && n < 65536
                && (n < 4096 || data[end - 1] != b'\n' || data[end - 3] & 7 != 0)
            {
                continue;
            }
            let bytes = &data[start..end];
            let key = blake3::hash(bytes).to_hex().to_string();
            if !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM chunks WHERE hash=?)",
                [&key],
                |r| r.get::<_, bool>(0),
            )? {
                let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
                z.write_all(bytes)?;
                db.execute("INSERT INTO chunks VALUES(?,?)", params![key, z.finish()?])?;
            }
            db.execute("INSERT INTO parts VALUES(?,?,?)", params![id, seq, key])?;
            seq += 1;
            start = end;
        }
        Ok(id)
    }
    fn get(&self, id: &str) -> Result<String> {
        let mut bytes = Vec::new();
        let mut stmt = self.0.prepare(
            "SELECT data FROM parts JOIN chunks ON chunk=hash WHERE version=? ORDER BY seq",
        )?;
        for row in stmt.query_map([id], |r| r.get::<_, Vec<u8>>(0))? {
            ZlibDecoder::new(row?.as_slice())
                .take(65537)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= MAX, "Invalid history size");
        }
        ensure!(
            blake3::hash(&bytes).to_hex().as_str() == id,
            "Incomplete history"
        );
        Ok(String::from_utf8(bytes)?)
    }
    fn record(
        &mut self,
        path: &Path,
        kind: Msg,
        before: Option<&str>,
        after: Option<&str>,
        days: u32,
        mib: u32,
    ) -> Result<()> {
        if before == after
            || [before, after]
                .into_iter()
                .flatten()
                .any(|s| s.contains("PRIVATE KEY-----") || s.len() > MAX)
        {
            return Ok(());
        }
        let db = self.0.transaction()?;
        let old = before.map(|s| Self::put(&db, s)).transpose()?;
        let new = after.map(|s| Self::put(&db, s)).transpose()?;
        db.execute(
            "INSERT INTO events(path,reason,old,new) VALUES(?,?,?,?)",
            params![path.to_string_lossy(), reason(kind), old, new],
        )?;
        let mut removed = db.execute(
            "DELETE FROM events WHERE at < unixepoch()-?1*86400 OR id <= ?2-5000",
            params![days, db.last_insert_rowid()],
        )?;
        loop {
            if removed > 0 {
                db.execute_batch("DELETE FROM parts WHERE version NOT IN (SELECT old FROM events WHERE old IS NOT NULL UNION SELECT new FROM events WHERE new IS NOT NULL);
                DELETE FROM chunks WHERE hash NOT IN (SELECT chunk FROM parts);")?;
            }
            let size: i64 = db.query_row(
                "SELECT COALESCE(sum(length(data)),0) FROM chunks",
                [],
                |r| r.get(0),
            )?;
            if size <= i64::from(mib) * 1024 * 1024 {
                break;
            }
            removed = db.execute(
                "DELETE FROM events WHERE id IN(SELECT id FROM events ORDER BY id LIMIT (SELECT max(1,count(*)/100) FROM events))",
                [],
            )?;
            if removed == 0 {
                break;
            }
        }
        db.commit()?;
        if removed > 0 {
            self.0.execute_batch("PRAGMA incremental_vacuum(128)")?;
        }
        Ok(())
    }
    fn list(
        &self,
        filter: Option<PathBuf>,
        external: bool,
        q: &str,
        lang: usize,
    ) -> Result<Vec<Hit>> {
        let mut stmt=self.0.prepare("SELECT id,path,reason,datetime(at,'unixepoch','localtime') FROM events WHERE (?1 IS NULL OR path=?1) AND (?2=0 OR reason IN(1,2)) AND instr(lower(path),?3)>0 ORDER BY id DESC LIMIT 500")?;
        let rows = stmt.query_map(
            params![
                filter.and_then(|p| p.into_os_string().into_string().ok()),
                external,
                q
            ],
            |r| {
                let path = PathBuf::from(r.get::<_, String>(1)?);
                let reason = label(r.get(2)?);
                Ok(Hit {
                    line: r.get(0)?,
                    label: format!("{} · {}", base(&path), reason.get(lang)),
                    detail: r.get(3)?,
                    path,
                    ..Default::default()
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

pub(super) struct Version {
    pub path: PathBuf,
    pub old: String,
    pub new: Option<String>,
    title: String,
    diff: String,
}
impl Store {
    fn version(&self, id: usize, path: PathBuf, title: String) -> Result<Version> {
        let (old, new, reason): (Option<String>, Option<String>, i64) = self.0.query_row(
            "SELECT old,new,reason FROM events WHERE id=? AND path=?",
            params![id, path.to_string_lossy()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let has_original = old.is_some();
        let old = old
            .as_deref()
            .or(new.as_deref())
            .map(|id| self.get(id))
            .transpose()?
            .unwrap_or_default();
        let new = new.as_deref().map(|id| self.get(id)).transpose()?;
        let diff = match (&new, has_original, label(reason)) {
            (Some(body), false, _) => diff("", body),
            (None, _, RemovedFile | Trash) => diff(&old, ""),
            (None, _, _) => old.clone(),
            (Some(body), true, _) => diff(&old, body),
        };
        Ok(Version {
            path,
            old,
            new: if has_original { new } else { None },
            title,
            diff,
        })
    }
}
fn diff(a: &str, b: &str) -> String {
    similar::TextDiff::configure()
        .timeout(Duration::from_millis(120))
        .diff_lines(a, b)
        .unified_diff()
        .context_radius(3)
        .header("−", "+")
        .to_string()
}
impl Workspace {
    pub(super) fn clear_timeline(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = w.prompt(
            PromptLevel::Warning,
            self.t(ClearHistory),
            Some(&home().join("history.sqlite").display().to_string()),
            &[self.t(Cancel), self.t(ClearHistory)],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            if rx.await != Ok(1) {
                return;
            }
            let Ok(rx) = this.update(cx, |s, _| s.journal.request(|db| db.clear())) else {
                return;
            };
            let result = rx.recv().await.map_err(anyhow::Error::from).and_then(|x| x);
            let _ = this.update_in(cx, |s, w, cx| {
                if matches!(s.mode, AllHistory | External | LocalHistory) {
                    s.action(Explorer, w, cx);
                }
                if let Err(e) = result {
                    s.error(e);
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn versions(&mut self, q: String, cx: &mut Context<Self>) {
        let seq = self.seq;
        self.preview = None;
        self.version = None;
        let lang = self.lang;
        let file = if self.mode == LocalHistory {
            self.current().map(|t| t.path.clone())
        } else {
            None
        };
        let external = self.mode == External;
        let rx = self
            .journal
            .request(move |db| db.list(file, external, &q, lang));
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let result = rx.recv().await.map_err(anyhow::Error::from).and_then(|x| x);
            let _ = this.update(cx, |s, cx| {
                if seq != s.seq {
                    return;
                }
                s.busy = false;
                match result {
                    Ok(h) => s.hits = h,
                    Err(e) => s.error(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn preview_event(
        &mut self,
        i: usize,
        h: Hit,
        compare: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_query();
        self.selected = i;
        self.version = None;
        self.preview = None;
        self.busy = true;
        let seq = self.seq;
        let current = self
            .current()
            .filter(|t| compare && !t.large && t.path == h.path)
            .map(|t| (t.editor().read(cx).text().clone(), t.endings.clone()));
        let title = self.t(CompareCurrent);
        let empty = self.t(Msg::Empty);
        let rx = self.journal.request(move |db| {
            let mut v = db.version(h.line, h.path, format!("{} · {}", h.label, h.detail))?;
            if let Some((r, endings)) = current {
                v.title = format!("{title} · {}", v.title);
                v.diff = diff(&v.old, &endings.encode(r.to_string()));
                if v.diff.is_empty() {
                    v.diff = empty.into();
                }
            }
            Ok(v)
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.recv().await.map_err(anyhow::Error::from).and_then(|x| x);
            let _ = this.update_in(cx, |s, w, cx| {
                if seq != s.seq {
                    return;
                }
                s.busy = false;
                match result {
                    Ok(mut v) => {
                        s.secondary = None;
                        let content = std::mem::take(&mut v.diff);
                        s.preview = Some((
                            v.title.clone(),
                            cx.new(|cx| {
                                EditorState::new(w, cx)
                                    .language("diff")
                                    .soft_wrap(false)
                                    .default_value(content)
                            }),
                        ));
                        s.version = Some(v);
                    }
                    Err(e) => s.error(e),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn recover_version(&mut self, m: Msg, w: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.version else { return };
        let path = v.path.clone();
        let old = v.old.clone();
        let value = if m == OpenAfter {
            v.new.clone().unwrap_or_default()
        } else {
            old
        };
        if matches!(m, OpenBefore | OpenAfter) {
            self.open_copy(path, value, w, cx);
            return;
        }
        let Some(t) = self
            .current()
            .filter(|t| t.path == path && !t.conflict && !t.large && !t.saving)
        else {
            self.error(self.t(Conflict));
            return;
        };
        let editor = t.editor().clone();
        let hash = disk::hash(&t.body(cx));
        let at = editor.read(cx).cursor_position().line as usize;
        let target = value.replace("\r\n", "\n");
        let text = editor.read(cx).value().to_string();
        let edit = if m == RestoreBlock {
            disk::restore_edit(&target, &text, at)
        } else {
            Some((0..text.len(), target))
        };
        let Some(edit) = edit else {
            self.info = self.t(Msg::Empty).into();
            cx.notify();
            return;
        };
        let rx = w.prompt(
            PromptLevel::Warning,
            self.t(m),
            Some(&format!("{}\n{}", path.display(), v.title)),
            &[self.t(Cancel), self.t(m)],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            if rx.await != Ok(1) {
                return;
            }
            let _ = this.update_in(cx, |s, w, cx| {
                s.check_disk(w, cx);
                let Some(i) = s.active else { return };
                let t = &s.tabs[i];
                if t.editor.as_ref() != Some(&editor)
                    || t.saving
                    || t.conflict
                    || disk::hash(&t.body(cx)) != hash
                {
                    s.error(s.t(Conflict));
                    cx.notify();
                    return;
                }
                t.track.checkpoint(&path, RestoreVersion, &t.body(cx));
                if m == RestoreVersion {
                    s.tabs[i].endings = Endings::detect(&value);
                }
                editor.update(cx, |e, cx| {
                    e.replace_ranges([edit], w, cx);
                    e.focus(w, cx)
                });
                s.finish_recovery(i, cx);
            });
        })
        .detach();
    }
    pub(super) fn open_copy(
        &mut self,
        path: PathBuf,
        value: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scratch = match disk::new_scratch(base(&path)) {
            Ok(p) => p,
            Err(e) => {
                self.error(e);
                return;
            }
        };
        self.open(Hit::file(scratch.clone()), false, w, cx);
        let Some(i) = self.active.filter(|&i| self.tabs[i].path == scratch) else {
            return;
        };
        self.tabs[i].endings = Endings::detect(&value);
        self.tabs[i].editor().update(cx, |e, cx| {
            e.replace_ranges([(0..0, value.replace("\r\n", "\n"))], w, cx)
        });
        self.finish_recovery(i, cx);
    }
    pub(super) fn update_preferences(&mut self, prefs: actions::Preferences, cx: &App) {
        for t in self
            .tabs
            .iter_mut()
            .filter(|t| t.editor.is_some() && !t.large)
        {
            let source = t.track.current.take().or_else(|| {
                let r = t.editor().read(cx).text();
                (!t.dirty && r.len() <= MAX).then(|| Source::Open(r.clone(), t.endings.clone()))
            });
            t.track = self.journal.track(&t.path, &prefs, source);
        }
        self.prefs = prefs;
    }
    fn finish_recovery(&mut self, i: usize, cx: &mut Context<Self>) {
        let t = &mut self.tabs[i];
        t.refresh_dirty(cx);
        if let Err(e) = t.backup(cx) {
            self.error(e)
        }
        self.version = None;
        self.preview = None;
        self.mode = Explorer;
        self.persist(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn round_trip_and_prune() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = tmp.path().join("file.rs");
        let file = tmp.path().join("db");
        let mut db = Store::open(&file)?;
        let a = "fn test(){/*中文*/}\r\n".repeat(6400);
        let b = format!("new\n{a}");
        db.record(&p, Save, Some(&a), Some(&b), 14, 64)?;
        db.record(&p, External, Some(&b), Some("external"), 14, 64)?;
        db.record(&p, Missing, Some("external"), None, 14, 64)?;
        drop(db);
        let mut db = Store::open(&file)?;
        let hits = db.list(None, true, "", 0)?;
        assert_eq!(hits.len(), 2);
        assert_eq!(
            db.version(hits[0].line, p.clone(), String::new())?.old,
            "external"
        );
        let v = db.version(1, p.clone(), String::new())?;
        assert_eq!(v.old, a);
        assert_eq!(v.new.as_deref(), Some(b.as_str()));
        db.0.execute("UPDATE events SET at=0", [])?;
        db.record(&p, Save, Some("after"), Some(""), 1, 64)?;
        assert_eq!(db.list(Some(p), false, "", 0)?.len(), 1);
        assert!(db.get(&disk::hash(&a)).is_err());
        db.record(
            &tmp.path().join("big.txt"),
            Save,
            Some("v"),
            Some("xyz"),
            14,
            0,
        )?;
        assert!(db.list(None, false, "", 0)?.is_empty());
        db.record(
            &tmp.path().join("small.txt"),
            Save,
            Some("after"),
            Some("xyz"),
            14,
            64,
        )?;
        db.clear()?;
        assert!(db.list(None, false, "", 0)?.is_empty());
        assert!(db.get(&disk::hash("after")).is_err());
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn queue_releases_rejected_jobs() {
        let n = Arc::new(AtomicUsize::new(0));
        let guard = Reservation::reserve(&n, QUEUE_BYTES).unwrap();
        assert!(Reservation::reserve(&n, 1).is_none());
        drop(guard);
        assert_eq!(n.load(Ordering::Relaxed), 0);
    }
    #[::core::prelude::v1::test]
    fn omit_secrets() {
        let tmp = tempfile::tempdir().unwrap();
        let mut prefs = actions::Preferences::default();
        prefs.history_exclude.push("**/customer/*".into());
        for path in [
            ".env.local",
            "id_rsa",
            "customer/records.txt",
            "private.pem",
        ] {
            assert!(!allowed(&tmp.path().join(path), &prefs));
        }
        assert!(allowed(&tmp.path().join("src/logic.rs"), &prefs));
    }
}
