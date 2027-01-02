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

mod actions;
mod commands;
mod demand;
mod editing;
mod endings;
mod explorer;
use endings::Endings;
mod navigation;
mod review;
mod smoke;
mod terminal;
mod timeline;
mod view;
const SHORTCUTS: &[(Msg, &str)] = &[
    (RunTest, ""),
    (RunFile, ""),
    (Rerun, ""),
    (Reopen, "⇧T"),
    (WrapLines, ""),
    (Numbers, ""),
    (Guides, ""),
    (FormatSave, ""),
    (Retention, ""),
    (EditKeys, ""),
    (UnstageHunk, ""),
    (ToggleMark, "⇧B"),
    (Marks, "⇧J"),
    (EditTrail, ""),
    (JumpTrail, ""),
    (Peek, ""),
    (SaveSet, ""),
    (LoadSet, ""),
    (DeleteSet, ""),
    (ImportText, ""),
    (LocalHistory, ""),
    (AllHistory, ""),
    (External, ""),
    (CompareDisk, ""),
    (SaveBatch, ""),
    (UndoBatch, ""),
    (CloseOthers, ""),
    (CloseRight, ""),
    (Recent, ""),
    (Projects, ""),
    (CycleTab, ""),
    (PinTab, ""),
    (History, ""),
    (FormatFile, ""),
    (SortLines, ""),
    (UniqueLines, ""),
    (TrimLines, ""),
    (Uppercase, ""),
    (Lowercase, ""),
    (CompleteWord, ""),
    (StageFile, ""),
    (StageHunk, ""),
    (ClearHistory, ""),
    (UnstageFile, ""),
    (StagedDiff, ""),
    (NewShell, ""),
    (NextShell, ""),
    (Prefs, ""),
    (Actions, ""),
    (PrevPage, ""),
    (NextPage, ""),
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

#[derive(Default)]
struct Tab {
    track: timeline::Track,
    path: PathBuf,
    editor: Option<Entity<EditorState>>,
    offset: u64,
    saved: Option<Hit>,
    original: String,
    clean_len: usize,
    stamp: Option<(i64, i64)>,
    #[cfg(unix)]
    identity: Option<(u64, u64)>,
    dirty: bool,
    conflict: bool,
    large: bool,
    endings: Endings,
    edited: bool,
    parked: bool,
    revision: u64,
    backed: std::cell::Cell<Option<u64>>,
    saving: bool,
    resave: bool,
    _events: Option<Subscription>,
}
impl Tab {
    fn editor(&self) -> &Entity<EditorState> {
        self.editor
            .as_ref()
            .expect("only loaded tabs can be focused or edited")
    }
    fn deferred(h: Hit) -> Self {
        Self {
            path: h.path.clone(),
            dirty: disk::draft(&h.path).is_file(),
            saved: Some(h),
            ..Default::default()
        }
    }
    fn body(&self, cx: &App) -> String {
        self.endings
            .encode(self.editor().read(cx).value().to_string())
    }
    fn location(&self, cx: &App) -> Hit {
        if let Some(saved) = &self.saved {
            return saved.clone();
        }
        let e = self.editor().read(cx);
        let line = e.cursor_position().line as usize;
        Hit {
            path: self.path.clone(),
            line: if self.large { 0 } else { line },
            col: if self.large {
                self.offset as usize + e.cursor()
            } else {
                e.cursor().saturating_sub(e.text().line_start_offset(line))
            },
            ..Default::default()
        }
    }
    fn snapshot(&self, cx: &App) -> Option<String> {
        if let Some(e) = &self.editor {
            return Some(e.read(cx).value().to_string());
        }
        disk::recovered(&self.path)
            .ok()
            .flatten()
            .map(|d| d.body.replace("\r\n", "\n"))
    }
    fn refresh_dirty(&mut self, cx: &App) {
        self.revision += 1;
        let was_dirty = self.dirty;
        self.dirty = self.editor().read(cx).text().len() != self.clean_len
            || disk::hash(&self.body(cx)) != self.original;
        if self.dirty {
            self.edited = true;
        }
        if self.conflict
            && !self.large
            && !self.path.is_symlink()
            && let Ok((disk_text, false)) = disk::read(&self.path)
            && disk_text.replace("\r\n", "\n") == self.editor().read(cx).value().as_ref()
        {
            self.accept_saved(&disk_text);
            let _ = fs::remove_file(disk::draft(&self.path));
        }
        if !self.dirty && was_dirty {
            let _ = fs::remove_file(disk::draft(&self.path));
        }
    }
    fn write(&mut self, cx: &App) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.conflict && !self.large && !disk::scratch(&self.path),
            "Cannot overwrite"
        );
        let body = self.body(cx);
        disk::save(&self.path, &self.original, &body)?;
        self.track.change(&self.path, Save, Some(&body));
        self.accept_saved(&body);
        Ok(())
    }
    fn accept_saved(&mut self, body: &str) {
        self.revision += 1;
        self.original = disk::hash(body);
        self.clean_len = body.len() - body.matches("\r\n").count();
        self.endings = Endings::detect(body);
        self.stamp = stamp(&self.path);
        #[cfg(unix)]
        {
            self.identity = disk::identity(&self.path);
        }
        self.dirty = false;
        self.conflict = false;
    }
    fn backup(&self, cx: &App) -> anyhow::Result<()> {
        if (self.dirty || (self.conflict && !self.large && self.stamp.is_none()))
            && self.saved.is_none()
        {
            if self.backed.get() == Some(self.revision) && disk::draft(&self.path).is_file() {
                return Ok(());
            }
            disk::persist(
                &disk::draft(&self.path),
                &serde_json::to_vec(&Draft {
                    original: self.original.clone(),
                    body: self.body(cx),
                })?,
            )?;
            self.backed.set(Some(self.revision));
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
    visible: HashSet<PathBuf>,
    changes: Vec<Hit>,
}
pub struct Workspace {
    journal: timeline::Journal,
    version: Option<timeline::Version>,
    dock_search: bool,
    show_replace: bool,
    batch: Vec<review::Edit>,
    edits: Vec<review::Edit>,
    snippet: String,
    collapsed: HashSet<PathBuf>,
    misses: MissCache,
    grouped: Vec<Hit>,
    skipped: HashSet<(PathBuf, usize, usize)>,
    prefs: actions::Preferences,
    recent: Vec<PathBuf>,
    projects: Vec<PathBuf>,
    pins: Vec<PathBuf>,
    transient: Option<PathBuf>,
    history: Vec<String>,
    recent_commands: Vec<Msg>,
    limit: usize,
    replacement: Entity<InputState>,
    last_run: Option<terminal::Run>,
    shells: Vec<Entity<terminal::Shell>>,
    roots: Vec<PathBuf>,
    snapshots: HashMap<PathBuf, Snapshot>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    watchers: HashMap<PathBuf, notify::RecommendedWatcher>,
    events: async_channel::Sender<PathBuf>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    primary: Option<PathBuf>,
    secondary: Option<PathBuf>,
    preview: Option<(String, Entity<EditorState>)>,
    peek: bool,
    marks: Vec<Hit>,
    closed: Vec<Hit>,
    edit_trail: Vec<Hit>,
    groups: Vec<disk::TabGroup>,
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
    ref_target: Option<(String, PathBuf, Option<String>)>,
    scope: Option<PathBuf>,
    demand: Option<demand::Demand>,
    inventories: Vec<demand::Demand>,
    functions_only: bool,
    hits: Vec<Hit>,
    last_query: Option<(Msg, String)>,
    anchor: Option<Hit>,
    selected: usize,
    scroll: UniformListScrollHandle,
    seq: u64,
    page_seq: u64,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    info: String,
    busy: bool,
    focus: FocusHandle,
    icon: Arc<Image>,
    text_all: bool,
    results_changed: bool,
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
        self.active
            .and_then(|i| self.tabs.get(i))
            .filter(|t| t.saved.is_none())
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
    fn persist(&self, cx: &App) -> bool {
        let session = Session {
            marks: self.marks.clone(),
            edits: self.edit_trail.clone(),
            groups: self.groups.clone(),
            back: self.back.clone(),
            forward: self.forward.clone(),
            text_all: self.text_all,
            recent: self.recent.clone(),
            projects: self.projects.clone(),
            pins: self.pins.clone(),
            zoom: Some(self.zoom),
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
            return false;
        }
        true
    }
    fn flush(&mut self, cx: &App) -> bool {
        let mut errors = Vec::new();
        for t in &self.tabs {
            if let Err(e) = t.backup(cx) {
                errors.push(format!("{} · {e}", t.path.display()));
            }
        }
        if !self.persist(cx) {
            errors.push(self.t(Unsaved).into());
        }
        if !errors.is_empty() {
            self.error(errors.join(" · "));
            return false;
        }
        if self.tabs.iter().any(|t| t.saving) {
            self.info = self.t(Saving).into();
            return false;
        }
        true
    }
    pub fn new(
        args: Vec<PathBuf>,
        location: Option<(usize, usize)>,
        smoke: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            primary: None,
            secondary: None,
            preview: None,
            tree: explorer::Tree::new(&session, w, cx),
            peek: false,
            marks: session.marks,
            closed: vec![],
            edit_trail: session.edits,
            groups: session.groups,
            back: session.back,
            forward: session.forward,
            lang,
            light: session.light,
            sidebar: true,

            mode: Explorer,
            query: query.clone(),
            search_options: Default::default(),
            pattern: cx.new(|cx| InputState::new(w, cx).placeholder("*.go, *.py, !**/test/**")),
            ref_target: None,
            scope: None,
            demand: None,
            inventories: Vec::new(),
            functions_only: false,
            hits: vec![],
            last_query: None,
            anchor: None,
            selected: 0,
            seq: 0,
            page_seq: 0,
            cancelled: Default::default(),
            scroll: UniformListScrollHandle::new(),
            info: String::new(),
            busy: false,
            focus,
            icon: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../assets/mark.png").to_vec(),
            )),
            text_all: session.text_all,
            results_changed: false,
            pending: HashSet::new(),
            shell: None,
            terminal_visible: false,
            zoom: session.zoom.unwrap_or(14.).clamp(10., 30.),
            journal: timeline::Journal::new(),
            version: None,
            dock_search: false,
            show_replace: false,
            batch: vec![],
            edits: vec![],
            snippet: String::new(),
            collapsed: HashSet::new(),
            misses: Default::default(),
            grouped: vec![],
            skipped: HashSet::new(),
            prefs: actions::Preferences::read().unwrap_or_default(),
            recent: session.recent,
            projects: session.projects,
            pins: session.pins,
            transient: None,
            history: vec![],
            recent_commands: vec![],
            limit: 500,
            last_run: None,
            shells: vec![],
            replacement: cx.new(|cx| InputState::new(w, cx).placeholder(Replacement.get(lang))),
            bindings: commands::bindings(),
        };
        cx.subscribe_in(&s.pattern, w, |this, _, ev: &InputEvent, w, cx| match ev {
            InputEvent::Change if this.mode == Search => this.filter(w, cx),
            InputEvent::PressEnter { .. } if !this.composing(w, cx) => {
                this.choose(this.selected, w, cx)
            }
            _ => {}
        })
        .detach();
        cx.subscribe_in(&query, w, |this, _, ev: &InputEvent, w, cx| match ev {
            InputEvent::Change if commands::filterable(this.mode) => this.filter(w, cx),
            InputEvent::PressEnter { .. } if !this.composing(w, cx) => {
                this.choose(this.selected, w, cx)
            }
            _ => {}
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| {
            let mut first = true;
            while let Ok(path) = rx.recv().await {
                if !first {
                    cx.background_executor()
                        .timer(Duration::from_millis(70))
                        .await;
                }
                first = false;
                let mut paths = HashSet::from([path]);
                while let Ok(p) = rx.try_recv() {
                    paths.insert(p);
                }
                for root in paths {
                    let Ok(Some((visible, watch))) = this.update_in(cx, |s, w, cx| {
                        if !s.roots.contains(&root) {
                            return None;
                        }
                        s.check_disk(w, cx);
                        let visible = s
                            .expanded
                            .iter()
                            .filter(|p| {
                                p.starts_with(&root)
                                    && p.ancestors()
                                        .take_while(|parent| *parent != root)
                                        .all(|parent| s.expanded.contains(parent))
                                    && s.expanded.contains(&root)
                            })
                            .cloned()
                            .collect::<HashSet<_>>();
                        let watch = (!s.watchers.contains_key(&root)
                            || (!cfg!(any(target_os = "macos", windows))
                                && s.snapshots.get(&root).is_none_or(|v| v.visible != visible)))
                        .then(|| s.events.clone());
                        Some((visible, watch))
                    }) else {
                        continue;
                    };
                    let dir = root.clone();
                    let (watcher, files, folders, visible) = cx
                        .background_executor()
                        .spawn(async move {
                            let watcher = watch.map(|tx| Self::watch(&dir, &visible, tx));
                            let mut files = vec![];
                            let mut folders = vec![];
                            let multi = collection(&dir);
                            for path in &visible {
                                let (dirs, items) = children_at(path, path == &dir && multi);
                                folders.extend(dirs);
                                files.extend(items);
                            }
                            files.sort_unstable();
                            folders.sort_unstable();
                            (watcher, files, folders, visible)
                        })
                        .await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        if !s.roots.contains(&root) {
                            return;
                        }
                        match watcher {
                            Some(Ok(watcher)) => {
                                s.watchers.insert(root.clone(), watcher);
                            }
                            Some(Err(e)) => s.error(e),
                            None => {}
                        }
                        let snapshot = s.snapshots.entry(root.clone()).or_default();
                        if std::env::var_os("FOLIO_METRICS").is_some() {
                            eprintln!(
                                "folio.tree expanded={} files={} folders={}",
                                visible.len(),
                                files.len(),
                                folders.len()
                            );
                        }
                        let expansion = snapshot.visible != visible;
                        snapshot.visible = visible;
                        let changed = *snapshot.paths != files || snapshot.folders != folders;
                        if changed {
                            snapshot.folders = folders;
                            snapshot.paths = Arc::new(files);
                            s.rebuild();
                            s.scroll_active();
                        }
                        if !expansion || changed {
                            s.inventories.clear();
                            s.misses = Default::default();
                        }
                        if (!expansion || changed)
                            && s.demand.as_ref().is_some_and(|d| {
                                d.scope.as_ref().is_none_or(|dir| dir.starts_with(&root))
                            })
                        {
                            s.demand = None;
                            if matches!(s.mode, Files | Search | Symbols | Refs) {
                                s.filter(w, cx)
                            }
                        }
                        if s.mode == Changes {
                            s.refresh_git(root, w, cx)
                        }
                        cx.notify()
                    });
                }
            }
        })
        .detach();
        // Watchers only cover visible folders. Also check standalone and collapsed open files.
        cx.spawn_in(w, async move |this, cx| {
            let mut tick = 0u32;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                tick = tick.wrapping_add(1);
                if this
                    .update_in(cx, |s, w, cx| {
                        if let Some(e) = s.journal.error() {
                            s.error(e);
                            cx.notify();
                        }
                        if tick % 4 == 0 {
                            s.expire_inventories(cx);
                            s.check_disk(w, cx);
                        }
                        if std::mem::take(&mut s.results_changed)
                            && matches!(s.mode, Search | Refs | Symbols)
                        {
                            s.filter(w, cx)
                        }
                    })
                    .is_err()
                {
                    break;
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
        use gpui_kit::component::input::{
            CopyLineDown, CopyLineUp, DeleteLine, MoveLineDown, MoveLineUp, ToggleComments,
        };
        cx.bind_keys([
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-/"
                } else {
                    "ctrl-/"
                },
                ToggleComments,
                Some("Input"),
            ),
            KeyBinding::new("alt-up", MoveLineUp, Some("Input")),
            KeyBinding::new("alt-down", MoveLineDown, Some("Input")),
            KeyBinding::new("alt-shift-up", CopyLineUp, Some("Input")),
            KeyBinding::new("alt-shift-down", CopyLineDown, Some("Input")),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-shift-k"
                } else {
                    "ctrl-shift-k"
                },
                DeleteLine,
                Some("Input"),
            ),
        ]);
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |s, cx| s.flush(cx)).unwrap_or(true)
        });
        cx.on_app_quit(|s, cx| {
            s.journal.drain();
            if !s.flush(cx) {
                eprintln!("Folio recovery: {}", s.info);
            }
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
        let mut target = session.current;
        for h in session.tabs {
            if h.path.exists() || disk::draft(&h.path).exists() {
                s.tabs.push(Tab::deferred(h));
            }
        }
        for p in args.into_iter().filter(|p| p.is_file()) {
            if !s.tabs.iter().any(|t| t.path == p) {
                s.tabs.push(Tab::deferred(Hit::file(p.clone())));
            }
            target = Some(p);
        }
        if !s.tabs.is_empty() {
            let i = s
                .tabs
                .iter()
                .position(|t| Some(&t.path) == target.as_ref())
                .unwrap_or(0);
            if let Some((line, col)) = location {
                s.open_position(
                    Hit {
                        path: s.tabs[i].path.clone(),
                        line,
                        ..Default::default()
                    },
                    true,
                    Some(col),
                    w,
                    cx,
                );
            } else {
                s.select(i, w, cx);
            }
        }
        cx.observe_window_activation(w, |s, w, cx| {
            if w.is_window_active() {
                s.check_disk(w, cx)
            }
        })
        .detach();
        if disk::batch_receipt().is_file() {
            s.show_interrupted(w, cx);
        }
        if crate::recovery_probe() {
            smoke::recovery(w, cx);
        } else if std::env::args_os()
            .nth(1)
            .is_some_and(|v| v == "--read-probe")
        {
            smoke::read_probe(w, cx);
        } else if smoke {
            if let Ok(mode) = std::env::var("FOLIO_TAB_PROBE") {
                smoke::many_tabs(mode, w, cx);
            } else if std::env::var_os("FOLIO_AUDIT").is_some() {
                smoke::audit(w, cx);
            } else if std::env::var_os("FOLIO_EDIT_TEST").is_some() {
                smoke::edit_test(w, cx);
            } else {
                smoke::exercise(w, cx);
            }
        }
        s.persist(cx);
        s
    }
    fn search_scope(&self) -> Option<PathBuf> {
        let t = self.current()?;
        let r = self.root()?;
        t.path.starts_with(&r).then(|| {
            if self.mode == Search {
                project(&t.path, &r)
            } else {
                checkout(&t.path, &r)
            }
        })
    }
    fn current_project(&self) -> Option<PathBuf> {
        let root = self.root()?;
        Some(
            self.current()
                .map(|t| project(&t.path, &root))
                .unwrap_or(root),
        )
    }
    fn refresh_git(&mut self, root: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(w, async move |this, cx| {
            let dir = root.clone();
            let (branches, changes) = cx
                .background_executor()
                .spawn(async move {
                    let mut repos = vec![dir.clone()];
                    if !dir.join(".git").exists() {
                        repos.extend(children_at(&dir, collection(&dir)).0);
                    }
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
        visible: &HashSet<PathBuf>,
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
        // FSEvents and ReadDirectoryChangesW watch descendants at constant
        // handle cost. Linux uses visible directories plus active search paths.
        if cfg!(any(target_os = "macos", windows)) {
            watcher.watch(root, notify::RecursiveMode::Recursive)?;
            return Ok(watcher);
        }
        for dir in visible {
            if dir.is_dir() {
                watcher.watch(dir, notify::RecursiveMode::NonRecursive)?
            }
        }
        Ok(watcher)
    }
    fn add(&mut self, root: PathBuf) {
        if !root.is_dir() || self.roots.contains(&root) {
            return;
        }
        self.expanded.insert(root.clone());
        self.projects.retain(|p| p != &root);
        self.projects.insert(0, root.clone());
        self.projects.truncate(30);
        self.inventories.clear();
        self.demand = None;
        self.roots.push(root.clone());
        let _ = self.events.try_send(root);
        self.rebuild();
    }
    fn follow_search_scope(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // Reference results stay bound to the symbol that was requested.
        if self.sidebar && matches!(self.mode, Search | Files | Symbols) {
            let scope = self.search_scope();
            if self.scope != scope {
                self.scope = scope;
                if !self.search_options.all {
                    self.filter(w, cx);
                }
            }
        }
    }
    fn select(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if i >= self.tabs.len() {
            return;
        }
        if let Some(h) = self.tabs[i].saved.clone() {
            self.open(h, true, w, cx);
            return;
        }
        if self.active != Some(i) && !matches!(self.mode, Search | Files | Symbols | Refs) {
            self.cancel_query();
        }
        if self.secondary.as_ref() != Some(&self.tabs[i].path) {
            self.primary = Some(self.tabs[i].path.clone());
        }
        self.active = Some(i);
        self.touch(i, cx);
        self.follow_search_scope(w, cx);
        self.info.clear();
        self.preview = None;
        self.version = None;
        self.follow_file();
        self.refresh_outline(cx);
        let t = &self.tabs[i];
        t.editor().update(cx, |e, cx| e.focus(w, cx));
        w.set_window_title(&format!("{} — Folio", base(&t.path)));
        cx.notify()
    }
    fn open(&mut self, h: Hit, jump: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.open_position(h, jump, None, w, cx)
    }
    fn open_position(
        &mut self,
        h: Hit,
        jump: bool,
        column: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut h = h;
        let mut jump = jump;
        let existing = self.tabs.iter().position(|t| t.path == h.path);
        if !jump && let Some(saved) = existing.and_then(|i| self.tabs[i].saved.as_ref()) {
            h = saved.clone();
            jump = true;
        }
        let p = h.path;
        let i = if let Some(i) = existing.filter(|i| self.tabs[*i].saved.is_none()) {
            i
        } else {
            let draft = match disk::recovered(&p) {
                Ok(d) => d,
                Err(e) => {
                    self.error(e);
                    return;
                }
            };
            let (content, large) = match disk::read(&p) {
                Ok(v) => v,
                Err(_) if draft.is_some() => (String::new(), false),
                Err(e) => {
                    self.error(e);
                    return;
                }
            };
            let current_hash = disk::hash(&content);
            let clean_len = content.replace("\r\n", "\n").len();
            let original = draft
                .as_ref()
                .map(|d| d.original.clone())
                .unwrap_or_else(|| current_hash.clone());
            let endings = Endings::detect(draft.as_ref().map_or(&content, |d| &d.body));
            let dirty = draft.is_some();
            let conflict =
                dirty && (original != current_hash || !p.is_file() || large || p.is_symlink());
            let large = large && !dirty;
            let recovered_disk = if dirty && p.is_file() {
                timeline::Source::saved(&content)
            } else {
                None
            };
            let value = draft.map(|d| d.body).unwrap_or(content);
            let value = if !matches!(endings, Endings::Lf) {
                value.replace("\r\n", "\n")
            } else {
                value
            };
            let lang = if large || value.len() > 2 * 1024 * 1024 {
                "text"
            } else {
                language(&p)
            };
            let weak = cx.weak_entity();
            let prefs = &self.prefs;
            let editor = cx.new(|cx| {
                let mut editor = EditorState::new(w, cx)
                    .language(lang)
                    .tab_size(editing::indentation(&p, lang))
                    .line_number(prefs.line_numbers)
                    .match_brackets(true)
                    .folding(true)
                    .indent_guides(prefs.indent_guides)
                    .soft_wrap(prefs.wrap && !large)
                    .default_value(value);
                if lang != "text" {
                    navigation::attach(&mut editor, weak, p.clone());
                }
                editor
            });
            let mut previous_lines = editor.read(cx).text().lines_len();
            let events =
                cx.subscribe_in(&editor, w, move |s, editor, event: &InputEvent, w, cx| {
                    let Some(i) = s
                        .tabs
                        .iter()
                        .position(|t| t.editor.as_ref() == Some(editor))
                    else {
                        return;
                    };
                    if matches!(event, InputEvent::Focus) {
                        if s.active != Some(i) {
                            if s.secondary.as_ref() != Some(&s.tabs[i].path) {
                                s.primary = Some(s.tabs[i].path.clone());
                            }
                            s.active = Some(i);
                            s.follow_search_scope(w, cx);
                            s.follow_file();
                            s.refresh_outline(cx);
                        }
                    }
                    if matches!(event, InputEvent::Change) && !s.tabs[i].large {
                        if s.active == Some(i) {
                            s.refresh_outline(cx);
                        }
                        let t = &mut s.tabs[i];
                        if s.transient.as_ref() == Some(&t.path) {
                            s.transient = None;
                        }
                        let text = editor.read(cx).text();
                        let lines = text.lines_len();
                        if previous_lines != lines {
                            editing::move_marks(&mut s.marks, &t.path, text, previous_lines);
                            previous_lines = lines;
                        }
                        let first_change = !t.dirty;
                        t.refresh_dirty(cx);
                        if t.dirty {
                            let hit = t.location(cx);
                            if s.edit_trail
                                .first()
                                .is_some_and(|h| h.path == hit.path && h.line == hit.line)
                            {
                                s.edit_trail[0].col = hit.col;
                            } else {
                                s.edit_trail
                                    .retain(|h| h.path != hit.path || h.line != hit.line);
                                s.edit_trail.insert(0, hit);
                                s.edit_trail.truncate(128);
                            }
                        }
                        if matches!(s.mode, Search | Symbols | Refs) {
                            s.results_changed = true;
                        }
                        // A first short edit is easy to lose when the process exits before
                        // the executor runs. Publish one small local draft inline. Continue
                        // to coalesce subsequent snapshots and never block on a large buffer.
                        if first_change
                            && text.len() <= 16 * 1024
                            && !editor.read(cx).is_composing()
                            && t.backup(cx).is_ok()
                        {
                            cx.notify();
                            return;
                        }
                        let p = t.path.clone();
                        let interval = if t.editor().read(cx).text().len() <= 256 * 1024 {
                            if first_change { 0 } else { 65 }
                        } else {
                            180
                        };
                        if s.pending.insert(p.clone()) {
                            cx.spawn(async move |this, cx| {
                                if interval != 0 {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(interval))
                                        .await;
                                }
                                let Ok(Some((editor, rev, baseline, endings, rope))) =
                                    this.update(cx, |s, cx| {
                                        s.pending.remove(&p);
                                        let t = s.tabs.iter().find(|t| {
                                            t.path == p && t.dirty && t.editor.is_some()
                                        })?;
                                        Some((
                                            t.editor().clone(),
                                            t.revision,
                                            t.original.clone(),
                                            t.endings.clone(),
                                            t.editor().read(cx).text().clone(),
                                        ))
                                    })
                                else {
                                    return;
                                };
                                let dst = disk::draft(&p);
                                let target = dst.clone();
                                let result = cx
                                    .background_executor()
                                    .spawn(async move {
                                        let data = serde_json::to_vec(&Draft {
                                            original: baseline,
                                            body: endings.encode(rope.to_string()),
                                        })?;
                                        disk::prepare_profile(&target, &data)
                                    })
                                    .await;
                                let _ = this.update(cx, |s, cx| {
                                    if let Some(t) = s.tabs.iter().find(|t| {
                                        t.editor.as_ref() == Some(&editor)
                                            && t.path == p
                                            && t.dirty
                                            && t.revision == rev
                                    }) {
                                        match result.and_then(|f| Ok(f.persist(&dst)?)) {
                                            Ok(_) => {
                                                t.backed.set(Some(rev));
                                                cx.notify()
                                            }
                                            Err(e) => {
                                                s.error(e);
                                                cx.notify();
                                            }
                                        }
                                    }
                                });
                            })
                            .detach();
                        }
                    }
                    cx.notify();
                });
            let source = if dirty {
                recovered_disk
            } else if !large && editor.read(cx).text().len() <= 4 * 1024 * 1024 {
                Some(timeline::Source::Open(
                    editor.read(cx).text().clone(),
                    endings.clone(),
                ))
            } else {
                None
            };
            let tab = Tab {
                track: self.journal.track(&p, &self.prefs, source),
                editor: Some(editor),
                offset: 0,
                saved: None,
                stamp: stamp(&p),
                #[cfg(unix)]
                identity: disk::identity(&p),
                path: p,
                dirty,
                conflict,
                original,
                clean_len,
                large,
                endings,
                edited: dirty,
                parked: false,
                revision: 0,
                backed: Default::default(),
                saving: false,
                resave: false,
                _events: Some(events),
            };
            if !large {
                self.warm_file(&tab.path, cx);
            }
            if std::env::var_os("FOLIO_METRICS").is_some() {
                eprintln!("folio.buffer")
            }
            if let Some(i) = existing {
                self.tabs[i] = tab;
                i
            } else {
                self.tabs.push(tab);
                self.refresh_tab_query(cx);
                self.tabs.len() - 1
            }
        };
        self.select(i, w, cx);
        if jump && self.tabs[i].large {
            self.load_page(i, None, h.line, (h.col, column), w, cx);
            return;
        }
        if jump {
            self.tabs[i].editor().update(cx, |e, cx| {
                let line = h.line.min(e.text().lines_len().saturating_sub(1));
                let row = e.text().slice_line(line).to_string();
                let count = if let Some(column) = column {
                    column.min(row.chars().count())
                } else {
                    row[..row.floor_char_boundary(h.col.min(row.len()))]
                        .chars()
                        .count()
                };
                e.set_cursor_position(Position::new(line as u32, count as u32), w, cx);
                if line == h.line
                    && let Some(span) = h.matched
                    && span.len > 0
                    && let Some(clip) = h.label.get(span.visible(&h.label))
                    && row.get(h.col..h.col + span.len).is_some_and(|s| s == clip)
                {
                    let start = e.text().line_start_offset(line) + h.col;
                    e.set_selected_range(start..start + span.len, cx);
                }
            })
        }
    }
    fn check_disk(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        for tab in self.tabs.iter_mut().filter(|t| t.saved.is_none()) {
            let now = stamp(&tab.path);
            if now == tab.stamp {
                continue;
            }
            changed = true;
            tab.stamp = now;
            #[cfg(unix)]
            if let Some(id) = tab.identity
                && now.is_none()
                && !tab.dirty
                && !tab.saving
                && !tab.large
                && !tab.edited
            {
                let old = tab.path.clone();
                let hash = tab.original.clone();
                cx.spawn_in(w, async move |this, cx| {
                    let from = old.clone();
                    let found = cx
                        .background_executor()
                        .spawn(async move {
                            let renamed = fs::read_dir(from.parent()?)
                                .ok()?
                                .flatten()
                                .map(|e| e.path())
                                .find(|p| {
                                    disk::identity(p) == Some(id) && disk::unchanged(p, &hash)
                                })?;
                            Some(renamed)
                        })
                        .await;
                    let Some(new) = found else { return };
                    let _ = this.update_in(cx, |s, w, cx| {
                        if !old.exists()
                            && disk::identity(&new) == Some(id)
                            && !disk::draft(&new).exists()
                            && !s.tabs.iter().any(|t| t.path == new)
                            && s.tabs.iter().any(|t| {
                                t.path == old
                                    && t.identity == Some(id)
                                    && !t.dirty
                                    && !t.edited
                                    && disk::unchanged(&new, &t.original)
                            })
                        {
                            s.relocated(&old, Some(new), w, cx);
                        }
                    });
                })
                .detach();
            }
            #[cfg(unix)]
            if now.is_some() {
                tab.identity = disk::identity(&tab.path);
            }
            if !tab.path.is_symlink()
                && let Ok((text, large)) = disk::read(&tab.path)
            {
                let unchanged = !large && !tab.large && disk::hash(&text) == tab.original;
                if !large && (!unchanged || tab.conflict) {
                    tab.track.change(&tab.path, External, Some(&text));
                }
                if unchanged {
                    tab.conflict = false;
                    if !tab.dirty {
                        let _ = fs::remove_file(disk::draft(&tab.path));
                    }
                    continue;
                }
                if tab.dirty
                    && !large
                    && text.replace("\r\n", "\n") == tab.editor().read(cx).value().as_ref()
                {
                    tab.accept_saved(&text);
                    let _ = fs::remove_file(disk::draft(&tab.path));
                    continue;
                }
                if !tab.dirty {
                    let _ = fs::remove_file(disk::draft(&tab.path));
                    tab.clean_len = text.replace("\r\n", "\n").len();
                    tab.offset = 0;
                    tab.original = disk::hash(&text);
                    tab.large = large;
                    tab.endings = Endings::detect(&text);
                    tab.edited = false;
                    tab.conflict = false;
                    tab.editor().update(cx, |e, cx| {
                        let pos = e.cursor_position();
                        e.set_value(
                            if !matches!(tab.endings, Endings::Lf) {
                                text.replace("\r\n", "\n")
                            } else {
                                text
                            },
                            w,
                            cx,
                        );
                        if (pos.line as usize) < e.text().lines_len() {
                            e.set_cursor_position(pos, w, cx)
                        }
                    });
                    continue;
                }
            }
            if now.is_none() {
                tab.track.change(&tab.path, Missing, None);
            }
            tab.conflict = true;
        }
        if changed {
            self.refresh_outline(cx);
            self.results_changed = true;
            cx.notify();
        }
    }
}
