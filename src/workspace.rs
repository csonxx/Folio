use crate::{
    disk::{self, Draft, Session},
    index::*,
    locale::Msg,
    locale::{LANGS, Msg::*},
};
use gpui::{prelude::*, *};
use gpui_kit::component::{
    Theme as UiTheme, ThemeMode,
    input::{EditorState, InputEvent, InputState, Position, RopeExt},
};
use notify::Watcher;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

mod commands;
mod explorer;
mod navigation;
mod smoke;
mod terminal;
mod view;
const SHORTCUTS: &[(Msg, &str)] = &[
    (Open, "⇧O"),
    (File, "O"),
    (New, "N"),
    (Files, "P"),
    (Symbols, "T"),
    (Outline, "⇧."),
    (Search, "⇧F"),
    (Definition, "F12"),
    (Refs, "⇧F12"),
    (Calls, ""),
    (Imports, ""),
    (Precise, ""),
    (Impl, ""),
    (FindRefs, ""),
    (Back, "["),
    (Forward, "]"),
    (Changes, "⇧G"),
    (Diff, ""),
    (Blame, ""),
    (Restore, ""),
    (Worktrees, ""),
    (Branches, ""),
    (StopShell, ""),
    (Terminal, "`"),
    (Split, "\\"),
    (Explorer, "B"),
    (Save, "S"),
    (SaveAs, "⇧S"),
    (Close, "W"),
    (Language, ""),
    (Theme, ""),
    (Favorites, ""),
    (Compact, ""),
    (Collapse, ""),
    (Remove, ""),
    (Discard, ""),
];

struct Tab {
    path: PathBuf,
    editor: Entity<EditorState>,
    original: String,
    stamp: Option<(i64, i64)>,
    dirty: bool,
    conflict: bool,
    large: bool,
    crlf: bool,
    _events: Subscription,
}
impl Tab {
    fn body(&self, cx: &App) -> String {
        let text = self.editor.read(cx).value().to_string();
        if self.crlf {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text
        }
    }
    fn location(&self, cx: &App) -> Hit {
        let e = self.editor.read(cx);
        let line = e.cursor_position().line as usize;
        Hit {
            path: self.path.clone(),
            line,
            col: e.cursor().saturating_sub(e.text().line_start_offset(line)),
            ..Default::default()
        }
    }
    fn backup(&self, cx: &App) -> anyhow::Result<()> {
        if self.dirty {
            disk::persist(
                &disk::draft(&self.path),
                &serde_json::to_vec(&Draft {
                    original: self.original.clone(),
                    body: self.body(cx),
                })?,
            )?;
        }
        Ok(())
    }
}
#[derive(Clone)]
struct Row {
    label: String,
    path: PathBuf,
    depth: usize,
    dir: bool,
}
#[derive(Default)]
struct Snapshot {
    folders: Vec<PathBuf>,
    marks: HashMap<PathBuf, char>,
    paths: Arc<Vec<PathBuf>>,
    branches: HashMap<PathBuf, String>,
    progress: Option<(usize, usize)>,
    indexed_project: Option<PathBuf>,
    changes: Vec<Hit>,
}
pub struct Workspace {
    roots: Vec<PathBuf>,
    snapshots: HashMap<PathBuf, Snapshot>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    watchers: HashMap<PathBuf, notify::RecommendedWatcher>,
    events: async_channel::Sender<PathBuf>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    secondary: Option<PathBuf>,
    preview: Option<(String, Entity<EditorState>)>,
    back: Vec<Hit>,
    forward: Vec<Hit>,
    lang: usize,
    light: bool,
    sidebar: bool,
    tree: explorer::Tree,
    mode: Msg,
    query: Entity<InputState>,
    search_options: SearchOptions,
    pattern: Entity<InputState>,
    ref_target: Option<(String, PathBuf)>,
    scope: Option<PathBuf>,
    retry_at: Option<(PathBuf, usize)>,
    hits: Vec<Hit>,
    selected: usize,
    scroll: UniformListScrollHandle,
    seq: u64,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    ready: HashSet<PathBuf>,
    info: String,
    busy: bool,
    focus: FocusHandle,
    icon: Arc<Image>,
    pending: HashSet<PathBuf>,
    shell: Option<Entity<terminal::Shell>>,
    terminal_visible: bool,
    zoom: f32,
    bindings: Vec<(Msg, Keystroke, String)>,
}
pub fn theme(light: bool, cx: &mut App) {
    UiTheme::change(
        if light {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        },
        None,
        cx,
    );
    UiTheme::update(cx, |t| {
        t.mono_font_size = px(14.);
        t.background = rgb(if light { 0xfafafa } else { 0x101113 }).into();
        t.foreground = rgb(if light { 0x202124 } else { 0xe2e3e6 }).into();
        t.primary = rgb(0xff5729).into();
        if !light {
            let theme = Arc::make_mut(&mut t.highlight_theme);
            theme.name = "Folio Graphite".into();
            let syntax = &mut theme.style.syntax;
            let color = |hex| {
                serde_json::from_value(serde_json::json!({"color":Hsla::from(rgb(hex))})).ok()
            };
            syntax.keyword = color(0xff7966);
            syntax.function = color(0xffcb72);
            syntax.type_ = color(0x7dc1ff);
            syntax.string = color(0x96dfb4);
        }
    });
}
impl Workspace {
    fn t(&self, m: Msg) -> &'static str {
        m.get(self.lang)
    }
    fn current(&self) -> Option<&Tab> {
        self.active.and_then(|i| self.tabs.get(i))
    }
    fn root(&self) -> Option<PathBuf> {
        self.current()
            .and_then(|t| {
                self.roots
                    .iter()
                    .filter(|r| t.path.starts_with(r))
                    .max_by_key(|p| p.components().count())
            })
            .or(self.roots.first())
            .cloned()
    }
    fn error(&mut self, e: impl std::fmt::Display) {
        self.info = format!("{} · {e}", self.t(Error));
    }
    fn persist(&self, cx: &App) {
        let session = Session {
            roots: self.roots.clone(),
            tabs: self.tabs.iter().map(|t| t.location(cx)).collect(),
            current: self.current().map(|t| t.path.clone()),
            lang: self.lang,
            light: self.light,
            favorites: self.tree.favorites.clone(),
            sidebar_width: Some(self.tree.width),
            compact: self.tree.compact,
            outline_open: self.tree.outline_open,
        };
        if let Err(e) = disk::persist(&disk::session(), &serde_json::to_vec(&session).unwrap()) {
            eprintln!("{e}");
        }
    }
    fn flush(&mut self, cx: &App) -> bool {
        self.persist(cx);
        for t in &self.tabs {
            if let Err(e) = t.backup(cx) {
                self.error(e);
                return false;
            }
        }
        true
    }
    pub fn new(args: Vec<PathBuf>, smoke: bool, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let session: Session = fs::read(disk::session())
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        let lang = session.lang.min(7);
        gpui_kit::component::set_locale(LANGS[lang].0);
        theme(session.light, cx);
        let query = cx.new(|cx| InputState::new(w, cx));
        let (events, rx) = async_channel::unbounded::<PathBuf>();
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let mut s = Self {
            roots: vec![],
            snapshots: HashMap::new(),
            expanded: HashSet::new(),
            rows: vec![],
            events,
            watchers: HashMap::new(),
            tabs: vec![],
            active: None,
            secondary: None,
            preview: None,
            back: vec![],
            forward: vec![],
            lang,
            light: session.light,
            sidebar: true,
            tree: explorer::Tree::new(&session, w, cx),
            mode: Explorer,
            query: query.clone(),
            search_options: Default::default(),
            pattern: cx.new(|cx| InputState::new(w, cx).placeholder("*.go, *.py, !**/test/**")),
            ref_target: None,
            scope: None,
            retry_at: None,
            hits: vec![],
            selected: 0,
            seq: 0,
            cancelled: Default::default(),
            ready: HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            info: String::new(),
            busy: false,
            focus,
            icon: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../assets/mark.png").to_vec(),
            )),
            pending: HashSet::new(),
            shell: None,
            terminal_visible: false,
            zoom: 14.,
            bindings: commands::bindings(),
        };
        cx.subscribe_in(&s.pattern, w, |this, _, ev: &InputEvent, w, cx| match ev {
            InputEvent::Change if this.mode == Search => this.filter(w, cx),
            InputEvent::PressEnter { .. } => this.choose(this.selected, w, cx),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&query, w, |this, _, ev: &InputEvent, w, cx| match ev {
            InputEvent::Change => this.filter(w, cx),
            InputEvent::PressEnter { .. } => this.choose(this.selected, w, cx),
            _ => {}
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| {
            let mut first = true;
            while let Ok(path) = rx.recv().await {
                if !first {
                    cx.background_executor()
                        .timer(Duration::from_millis(260))
                        .await;
                }
                first = false;
                let mut paths = HashSet::from([path]);
                while let Ok(p) = rx.try_recv() {
                    paths.insert(p);
                }
                let active = this.update(cx, |s, _| s.root()).ok().flatten();
                let mut paths = paths.into_iter().collect::<Vec<_>>();
                paths.sort_by_key(|r| Some(r) != active.as_ref());
                for root in paths {
                    let Ok(Some(start_watch)) = this.update_in(cx, |s, w, cx| {
                        s.check_disk(w, cx);
                        s.roots
                            .contains(&root)
                            .then(|| (!s.watchers.contains_key(&root)).then(|| s.events.clone()))
                    }) else {
                        continue;
                    };
                    let dir = root.clone();
                    let (watcher, paths, folders) = cx
                        .background_executor()
                        .spawn(async move {
                            // Subscribe before scanning so changes during the scan queue a refresh.
                            let watcher = start_watch.map(|tx| Self::watch(&dir, tx));
                            let mut folders = vec![];
                            let paths = scan(&dir, Some(&mut folders));
                            folders.sort_unstable();
                            (watcher, Arc::new(paths), folders)
                        })
                        .await;
                    let Ok(Some(priority)) = this.update_in(cx, |s, w, cx| {
                        if !s.roots.contains(&root) {
                            return None;
                        }
                        match watcher {
                            Some(Ok(watcher)) => {
                                s.watchers.insert(root.clone(), watcher);
                            }
                            Some(Err(e)) => s.error(e),
                            None => {}
                        }
                        if std::env::var_os("FOLIO_METRICS").is_some() {
                            eprintln!("folio.scan files={} dirs={}", paths.len(), folders.len())
                        }
                        let priority = s
                            .current_project()
                            .filter(|p| p != &root && p.starts_with(&root));
                        let snapshot = s.snapshots.entry(root.clone()).or_default();
                        let changed = paths != snapshot.paths || folders != snapshot.folders;
                        snapshot.folders = folders;
                        snapshot.paths = paths.clone();
                        snapshot.indexed_project = None;
                        s.ready.remove(&root);
                        if changed {
                            s.rebuild();
                            s.scroll_active();
                            if matches!(s.mode, Files | Search | Refs) {
                                s.filter(w, cx)
                            }
                        }
                        s.refresh_git(root.clone(), w, cx);
                        cx.notify();
                        Some(priority)
                    }) else {
                        continue;
                    };
                    let dir = root.clone();
                    let (progress, updates) = async_channel::unbounded();
                    let (result, finished) = async_channel::bounded(1);
                    std::thread::spawn(move || {
                        let update = || -> anyhow::Result<usize> {
                            let mut idx = Index::open(&dir)?;
                            if let Some(p) = priority {
                                let subset = subtree(&paths, Some(&p));
                                if !subset.is_empty() {
                                    idx.update(subset, false, |a, b| {
                                        let _ = progress.try_send((Some(p.clone()), a, b));
                                    })?;
                                    let _ = progress.try_send((Some(p), 0, 0));
                                }
                            }
                            idx.update(&paths, true, |a, b| {
                                let _ = progress.try_send((None, a, b));
                            })
                        };
                        let outcome = update();
                        #[cfg(target_os = "macos")]
                        if matches!(outcome,Ok(n) if n>4096) {
                            // After a large parse pass, return idle parser pages to macOS.
                            unsafe extern "C" {
                                fn malloc_zone_pressure_relief(
                                    zone: *mut std::ffi::c_void,
                                    goal: usize,
                                ) -> usize;
                            }
                            // SAFETY: null and zero request reclamation of free pages in all zones.
                            unsafe {
                                malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
                            }
                        }
                        let _ = result.try_send(outcome);
                    });
                    while let Ok((project, done, total)) = updates.recv().await {
                        let _ = this.update_in(cx, |s, w, cx| {
                            let Some(snapshot) = s.snapshots.get_mut(&root) else {
                                return;
                            };
                            if total == 0 {
                                snapshot.indexed_project = project;
                                snapshot.progress = None;
                                if std::env::var_os("FOLIO_METRICS").is_some() {
                                    eprintln!("folio.priority")
                                }
                            } else {
                                snapshot.progress = Some((done, total));
                            }
                            if done == total || (done > 0 && s.hits.is_empty() && !s.busy) {
                                s.refresh_lookup(w, cx)
                            }
                            cx.notify();
                        });
                    }
                    let res = finished.recv().await.unwrap_or_else(|e| Err(e.into()));
                    let _ = this.update_in(cx, |s, w, cx| {
                        let Some(snapshot) = s.snapshots.get_mut(&root) else {
                            return;
                        };
                        snapshot.progress = None;
                        if let Err(e) = res {
                            s.error(e)
                        } else {
                            s.ready.insert(root);
                            if std::env::var_os("FOLIO_METRICS").is_some() {
                                eprintln!("folio.index")
                            }
                            s.refresh_lookup(w, cx);
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        // Input binds Cmd-Shift-F and arrow keys before ordinary key-down handlers.
        let target = cx.weak_entity();
        let window = w.window_handle();
        cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle() != window {
                return;
            }
            let k = &event.keystroke;
            if commands::intercepted(k) {
                let _ = target.update(cx, |s, cx| s.handle(k, w, cx));
            }
        })
        .detach();
        #[cfg(target_os = "macos")]
        cx.bind_keys([KeyBinding::new(
            "cmd-alt-f",
            gpui_kit::component::input::Replace,
            Some("Input"),
        )]);
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |s, cx| s.flush(cx)).unwrap_or(true)
        });
        cx.on_app_quit(|s, cx| {
            s.flush(cx);
            async {}
        })
        .detach();
        for p in session
            .roots
            .into_iter()
            .chain(args.iter().filter(|p| p.is_dir()).cloned())
        {
            s.add(p)
        }
        for h in session.tabs {
            if h.path.exists() || disk::draft(&h.path).exists() {
                s.open(h, true, w, cx)
            }
        }
        if let Some(p) = session.current {
            if let Some(i) = s.tabs.iter().position(|t| t.path == p) {
                s.select(i, w, cx)
            }
        }
        for p in args.into_iter().filter(|p| p.is_file()) {
            s.open(Hit::file(p), false, w, cx)
        }
        cx.observe_window_activation(w, |s, w, cx| {
            if w.is_window_active() {
                s.check_disk(w, cx)
            }
        })
        .detach();
        if smoke {
            smoke::exercise(w, cx);
        }
        s.persist(cx);
        s
    }
    fn current_project(&self) -> Option<PathBuf> {
        let root = self.root()?;
        Some(
            self.current()
                .map(|t| project(&t.path, &root))
                .unwrap_or(root),
        )
    }
    fn refresh_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Symbols
            || (self.mode == Definition
                && self.hits.is_empty()
                && self.retry_at.as_ref().is_some_and(|(path, pos)| {
                    self.current()
                        .is_some_and(|t| &t.path == path && t.editor.read(cx).cursor() == *pos)
                }))
        {
            self.filter(w, cx);
        }
    }
    fn refresh_git(&mut self, root: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        let mut repos = vec![root.clone()];
        if !root.join(".git").exists() {
            repos.extend(
                self.snapshots[&root]
                    .folders
                    .iter()
                    .filter(|p| p.parent() == Some(&root))
                    .cloned(),
            );
        }
        cx.spawn_in(w, async move |this, cx| {
            let dir = root.clone();
            let (branches, changes) = cx
                .background_executor()
                .spawn(async move {
                    let mut branches = HashMap::new();
                    let mut changes = vec![];
                    for repo in repos {
                        if repo != dir && !repo.join(".git").exists() {
                            continue;
                        }
                        let Ok(branch) = disk::git(&repo, &["branch", "--show-current"], None)
                        else {
                            continue;
                        };
                        let branch = if branch.trim().is_empty() {
                            disk::git(&repo, &["rev-parse", "--short", "HEAD"], None)
                                .unwrap_or_default()
                        } else {
                            branch
                        };
                        branches.insert(repo.clone(), branch.trim().to_owned());
                        let mut hits = disk::changes(&repo);
                        if repo != dir {
                            for hit in &mut hits {
                                hit.label.insert_str(3, &format!("{}/", base(&repo)));
                            }
                        }
                        changes.extend(hits)
                    }
                    (branches, changes)
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                let Some(snapshot) = s.snapshots.get_mut(&root) else {
                    return;
                };
                snapshot.branches = branches;
                snapshot.marks = changes
                    .iter()
                    .filter_map(|h| {
                        let code = h
                            .label
                            .chars()
                            .take(2)
                            .filter(|c| !c.is_whitespace())
                            .last()?;
                        Some((h.path.clone(), code))
                    })
                    .collect();
                if std::env::var_os("FOLIO_METRICS").is_some() {
                    eprintln!(
                        "folio.git repos={} changes={}",
                        snapshot.branches.len(),
                        changes.len()
                    )
                }
                snapshot.changes = changes;
                if s.mode == Changes {
                    s.filter(w, cx)
                }
                cx.notify();
            });
        })
        .detach()
    }
    fn watch(
        root: &Path,
        tx: async_channel::Sender<PathBuf>,
    ) -> notify::Result<notify::RecommendedWatcher> {
        let dir = root.to_owned();
        let storage = home();
        let multi = collection(root);
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(e) = event {
                if matches!(e.kind, notify::EventKind::Access(_)) {
                    return;
                }
                if e.paths.iter().any(|p| {
                    p.strip_prefix(&dir).is_ok_and(|r| {
                        !r.ancestors().any(skip)
                            && !(multi
                                && r.iter().next().is_some_and(|n| copy_folder(Path::new(n))))
                    }) && !p.starts_with(&storage)
                }) {
                    let _ = tx.try_send(dir.clone());
                }
            }
        });
        let mut watcher = watcher?;
        watcher.watch(root, notify::RecursiveMode::Recursive)?;
        Ok(watcher)
    }
    fn add(&mut self, root: PathBuf) {
        if !root.is_dir() || self.roots.contains(&root) {
            return;
        }
        self.expanded.insert(root.clone());
        self.roots.push(root.clone());
        let _ = self.events.try_send(root);
        self.rebuild();
    }
    fn select(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.active != Some(i) && !matches!(self.mode, Search | Refs) {
            self.cancel_query();
        }
        self.active = Some(i);
        self.info.clear();
        self.preview = None;
        self.follow_file();
        self.refresh_outline(cx);
        let t = &self.tabs[i];
        t.editor.update(cx, |e, cx| e.focus(w, cx));
        w.set_window_title(&format!("{} — Folio", base(&t.path)));
        cx.notify()
    }
    fn open(&mut self, h: Hit, jump: bool, w: &mut Window, cx: &mut Context<Self>) {
        let p = h.path;
        let i = if let Some(i) = self.tabs.iter().position(|t| t.path == p) {
            i
        } else {
            let draft = fs::read(disk::draft(&p))
                .ok()
                .and_then(|b| serde_json::from_slice::<Draft>(&b).ok());
            let (content, large) = match disk::read(&p) {
                Ok(v) => v,
                Err(_) if draft.is_some() => (String::new(), false),
                Err(e) => {
                    self.error(e);
                    return;
                }
            };
            let original = disk::hash(&content);
            let crlf = content.contains("\r\n");
            let dirty = draft.is_some();
            let conflict = draft.as_ref().is_some_and(|d| d.original != original);
            let value = draft.map(|d| d.body).unwrap_or(content);
            let lang = if value.len() > 2 * 1024 * 1024 {
                "text"
            } else {
                language(&p)
            };
            let weak = cx.weak_entity();
            let editor = cx.new(|cx| {
                let mut editor = EditorState::new(w, cx)
                    .language(lang)
                    .line_number(true)
                    .match_brackets(true)
                    .folding(true)
                    .indent_guides(true)
                    .soft_wrap(false)
                    .default_value(value);
                if lang != "text" {
                    navigation::attach(&mut editor, weak, p.clone());
                }
                editor
            });
            let events = cx.subscribe_in(&editor, w, |s, editor, event: &InputEvent, _, cx| {
                let Some(i) = s.tabs.iter().position(|t| &t.editor == editor) else {
                    return;
                };
                if matches!(event, InputEvent::Focus) {
                    if s.active != Some(i) {
                        s.active = Some(i);
                        s.follow_file();
                        s.refresh_outline(cx);
                    }
                }
                if matches!(event, InputEvent::Change) {
                    if s.active == Some(i) {
                        s.refresh_outline(cx);
                    }
                    let t = &mut s.tabs[i];
                    t.dirty = true;
                    let p = t.path.clone();
                    if s.pending.insert(p.clone()) {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(500))
                                .await;
                            let _ = this.update(cx, |s, cx| {
                                s.pending.remove(&p);
                                if let Some(t) = s.tabs.iter().find(|t| t.path == p) {
                                    if let Err(e) = t.backup(cx) {
                                        s.error(e);
                                    }
                                }
                            });
                        })
                        .detach();
                    }
                }
                cx.notify();
            });
            self.tabs.push(Tab {
                editor,
                stamp: stamp(&p),
                path: p,
                dirty,
                conflict,
                original,
                large,
                crlf,
                _events: events,
            });
            self.tabs.len() - 1
        };
        self.select(i, w, cx);
        if jump {
            self.tabs[i].editor.update(cx, |e, cx| {
                let line = h.line.min(e.text().lines_len().saturating_sub(1));
                let row = e.text().slice_line(line).to_string();
                let count = row[..row.floor_char_boundary(h.col.min(row.len()))]
                    .chars()
                    .count();
                e.set_cursor_position(Position::new(line as u32, count as u32), w, cx);
            })
        }
    }
    fn check_disk(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for tab in &mut self.tabs {
            let now = stamp(&tab.path);
            if now == tab.stamp {
                continue;
            }
            tab.stamp = now;
            if let Ok((text, large)) = disk::read(&tab.path) {
                if disk::hash(&text) == tab.original {
                    continue;
                }
                if !tab.dirty {
                    tab.original = disk::hash(&text);
                    tab.large = large;
                    tab.crlf = text.contains("\r\n");
                    tab.conflict = false;
                    tab.editor.update(cx, |e, cx| {
                        let pos = e.cursor_position();
                        e.set_value(text, w, cx);
                        if (pos.line as usize) < e.text().lines_len() {
                            e.set_cursor_position(pos, w, cx)
                        }
                    });
                    continue;
                }
            }
            tab.conflict = true;
        }
        cx.notify();
    }
}
