use super::*;
use gpui::ScrollStrategy;

fn fuzzy(needle: &str, path: &str) -> Option<usize> {
    let mut tail = path;
    let mut score = 0;
    for c in needle.chars() {
        let i = tail.find(c)?;
        score += i;
        tail = &tail[i + c.len_utf8()..];
    }
    Some(score + tail.len() / 4)
}
pub(super) fn bindings() -> Vec<(Msg, Keystroke, String)> {
    let raw = fs::read(home().join("keys.json")).unwrap_or_default();
    let map: std::collections::BTreeMap<String, String> =
        serde_json::from_slice(&raw).unwrap_or_default();
    let os = if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else if cfg!(windows) {
        OperatingSystem::Windows
    } else {
        OperatingSystem::Linux
    };
    map.into_iter()
        .filter_map(|(name, key)| {
            let cmd = SHORTCUTS.iter().find(|(m, _)| m.get(0) == name)?.0;
            let stroke = Keystroke::parse_with_os(&key, os).ok()?;
            if stroke.key.len() == 1
                && !stroke.modifiers.platform
                && !stroke.modifiers.control
                && !stroke.modifiers.alt
            {
                return None;
            }
            Some((cmd, stroke, key))
        })
        .collect()
}
impl Workspace {
    pub(super) fn shortcut(&self, cmd: Msg, key: &str) -> String {
        self.bindings
            .iter()
            .find(|v| v.0 == cmd)
            .map(|v| v.2.clone())
            .unwrap_or_else(|| key_name(key))
    }

    pub(super) fn cancel_query(&mut self) {
        self.seq += 1;
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.cancelled = Default::default();
        self.busy = false;
    }

    pub(super) fn filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.cancel_query();
        let seq = self.seq;
        self.selected = 0;
        self.scroll = UniformListScrollHandle::new();
        let mode = self.mode;
        let cancelled = self.cancelled.clone();
        let query = self.query.read(cx).value().to_string();
        let q = query.to_lowercase();
        self.hits.clear();
        self.busy = false;
        let roots = self.roots.clone();
        let paths: Vec<_> = self.snapshots.values().map(|s| s.paths.clone()).collect();
        let arg = self.current().map(|t| {
            let e = t.editor.read(cx);
            (t.path.clone(), e.text().clone(), e.cursor())
        });
        let active = self.root();
        match mode {
            Favorites => {
                self.hits = self
                    .tree
                    .favorites
                    .iter()
                    .filter(|p| p.to_string_lossy().to_lowercase().contains(&q))
                    .cloned()
                    .map(Hit::file)
                    .collect();
            }
            Settings => {
                self.hits = [Language, Theme, Compact, Commands]
                    .into_iter()
                    .enumerate()
                    .map(|(line, m)| Hit {
                        label: self.t(m).into(),
                        line,
                        detail: match m {
                            Language => LANGS[self.lang].1.into(),
                            Compact if self.tree.compact => "✓".into(),
                            _ => String::new(),
                        },
                        ..Default::default()
                    })
                    .collect()
            }
            Commands => {
                self.hits = SHORTCUTS
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (m, k))| {
                        let label = self.t(*m);
                        (label.to_lowercase().contains(&q) || m.get(0).to_lowercase().contains(&q))
                            .then(|| Hit {
                                label: label.into(),
                                detail: self.shortcut(*m, k),
                                line: i,
                                ..Default::default()
                            })
                    })
                    .collect()
            }
            Language => {
                self.hits = LANGS
                    .iter()
                    .enumerate()
                    .map(|(i, (id, name))| Hit {
                        label: name.to_string(),
                        line: i,
                        detail: if i == self.lang {
                            "✓".into()
                        } else {
                            id.to_string()
                        },
                        ..Default::default()
                    })
                    .collect()
            }
            Changes => {
                self.hits = self
                    .snapshots
                    .values()
                    .flat_map(|s| s.changes.iter())
                    .filter(|h| h.label.to_lowercase().contains(&q))
                    .cloned()
                    .collect()
            }
            Worktrees | Branches => {
                if let Some(root) = self.root() {
                    match disk::git_choices(&root, mode == Worktrees) {
                        Ok(hits) => self.hits = hits,
                        Err(e) => self.error(e),
                    }
                }
            }
            Remove => self.hits = roots.into_iter().map(Hit::file).collect(),
            Explorer => {}
            _ => {
                self.busy = true;
                cx.spawn_in(w, async move |this, cx| {
                    if matches!(mode, Search | Files | Symbols) {
                        cx.background_executor()
                            .timer(Duration::from_millis(if mode == Search { 210 } else { 40 }))
                            .await;
                        if !this.update(cx, |s, _| s.seq == seq).unwrap_or(false) {
                            return;
                        }
                    }
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let mut hits = vec![];
                            let indices = || {
                                roots
                                    .iter()
                                    .map(|r| Index::open(r))
                                    .collect::<anyhow::Result<Vec<_>>>()
                            };
                            if mode == Files {
                                let mut ranked = vec![];
                                for p in paths.iter().flat_map(|ps| ps.iter()) {
                                    let rel = relative_path(p, &roots);
                                    if let Some(score) = fuzzy(&q, &rel.to_lowercase()) {
                                        ranked.push((
                                            score
                                                + if base(p).to_lowercase().starts_with(&q) {
                                                    0
                                                } else {
                                                    50
                                                },
                                            p,
                                        ));
                                    }
                                }
                                ranked.sort_unstable();
                                hits = ranked
                                    .into_iter()
                                    .take(500)
                                    .map(|(_, p)| Hit::file(p.clone()))
                                    .collect();
                            } else if mode == Symbols {
                                for idx in indices()? {
                                    hits.extend(idx.find(&query, false)?);
                                }
                            } else if mode == Search {
                                for ps in paths {
                                    hits.extend(search(&ps, &query, false, &cancelled)?);
                                }
                            } else if let Some((p, rope, at)) = arg {
                                let s = rope.to_string();
                                match mode {
                                    Outline => {
                                        hits = symbols(&p, &s)
                                            .into_iter()
                                            .filter(|h| h.label.to_lowercase().contains(&q))
                                            .collect()
                                    }
                                    Definition => hits = definitions(&p, &s, at, &indices()?)?,
                                    Imports | Calls => hits = related(&p, &s, at, mode == Imports),
                                    Refs => {
                                        let name = word(&s, at).0;
                                        for ps in paths {
                                            hits.extend(search(&ps, name, true, &cancelled)?);
                                        }
                                    }
                                    Precise | Impl | FindRefs => {
                                        hits = crate::lsp::lookup(
                                            active.as_deref().or(p.parent()).unwrap(),
                                            &p,
                                            &s,
                                            at,
                                            mode,
                                        )?
                                    }
                                    _ => {}
                                }
                            }
                            anyhow::Ok(hits)
                        })
                        .await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        if seq != s.seq {
                            return;
                        }
                        s.busy = false;
                        match result {
                            Ok(hits) => {
                                s.hits = hits;
                                if matches!(mode, Definition | Precise | Impl) && s.hits.len() == 1
                                {
                                    s.choose(0, w, cx)
                                }
                            }
                            Err(e) => s.error(e),
                        }
                        cx.notify()
                    });
                })
                .detach();
            }
        }
        cx.notify()
    }
    pub(super) fn choose(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.hits.get(i).cloned() else {
            return;
        };
        let mode = self.mode;
        if mode == Settings {
            self.action([Language, Theme, Compact, Commands][h.line], w, cx);
            if self.mode == Settings {
                self.filter(w, cx);
            }
            return;
        }
        if mode == Commands {
            self.mode = Explorer;
            self.action(SHORTCUTS[h.line].0, w, cx);
            return;
        }
        if mode == Language {
            self.lang = h.line;
            gpui_kit::component::set_locale(LANGS[self.lang].0);
        } else if mode == Worktrees {
            self.add(h.path);
        } else if mode == Branches {
            if self
                .tabs
                .iter()
                .any(|t| t.dirty && t.path.starts_with(&h.path))
            {
                self.info = self.t(Unsaved).into();
            } else {
                self.busy = true;
                cx.spawn_in(w, async move |this, cx| {
                    let dir = h.path.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { disk::git(&h.path, &["switch", "--", &h.label], None) })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        s.busy = false;
                        if let Err(e) = result {
                            s.error(e)
                        }
                        let _ = s.events.try_send(dir);
                        cx.notify()
                    });
                })
                .detach();
            }
        } else if mode == Remove {
            self.remove_root(&h.path);
        } else if mode == Favorites && h.path.is_dir() {
            self.reveal_folder(&h.path);
            if !self.roots.iter().any(|r| h.path.starts_with(r)) {
                self.add(h.path.clone());
            }
            self.rebuild();
        } else {
            if let Some(t) = self.current() {
                self.back.push(t.location(cx));
                self.forward.clear();
            }
            self.open(h, !matches!(mode, Files | Changes | Favorites), w, cx);
            if matches!(
                mode,
                Search | Refs | Outline | Changes | FindRefs | Calls | Imports
            ) {
                self.selected = i;
                self.persist(cx);
                cx.notify();
                return;
            }
        }
        self.mode = Explorer;
        self.persist(cx);
        self.refocus(w, cx);
        cx.notify();
    }
    pub(super) fn refocus(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.current() {
            t.editor.update(cx, |e, cx| e.focus(w, cx))
        } else {
            self.focus.focus(w, cx)
        }
    }
    pub(super) fn close(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs[i].dirty {
            self.select(i, w, cx);
            self.info = self.t(Unsaved).into();
            return;
        }
        if self.secondary.as_ref() == Some(&self.tabs[i].path) {
            self.secondary = None
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.active = None;
            self.refresh_outline(cx);
            self.preview = None;
            self.focus.focus(w, cx)
        } else {
            let a = self.active.unwrap_or(0);
            self.select(
                if a > i {
                    a - 1
                } else {
                    a.min(self.tabs.len() - 1)
                },
                w,
                cx,
            )
        }
        self.persist(cx);
        cx.notify()
    }
    pub(super) fn action(&mut self, m: Msg, w: &mut Window, cx: &mut Context<Self>) {
        self.cancel_query();
        self.busy = false;
        self.info.clear();
        self.tree.edit = None;
        match m {
            Compact => {
                self.tree.compact = !self.tree.compact;
                self.rebuild();
            }
            Collapse => {
                self.expanded.clear();
                self.rebuild();
            }
            Open | File => {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    directories: m == Open,
                    files: m == File,
                    multiple: true,
                    prompt: Some(self.t(m).into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = rx.await {
                        let _ = this.update_in(cx, |s, w, cx| {
                            for p in paths {
                                let Ok(p) = p.canonicalize() else { continue };
                                if p.is_dir() {
                                    s.add(p)
                                } else {
                                    s.open(Hit::file(p), false, w, cx)
                                }
                            }
                            s.mode = Explorer;
                            s.sidebar = true;
                            s.persist(cx);
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            New | SaveAs => {
                let Some(dir) = self
                    .root()
                    .or_else(|| self.current()?.path.parent().map(PathBuf::from))
                    .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().into()))
                else {
                    return;
                };
                let body = if m == SaveAs {
                    let Some(t) = self.current() else { return };
                    t.body(cx)
                } else {
                    String::new()
                };
                let rx = cx.prompt_for_new_path(&dir, None);
                cx.spawn_in(w, async move |this, cx| {
                    if let Ok(Ok(Some(p))) = rx.await {
                        let _ = this.update_in(cx, |s, w, cx| {
                            use std::io::Write;
                            match fs::File::create_new(&p)
                                .and_then(|mut f| f.write_all(body.as_bytes()))
                            {
                                Ok(()) => s.open(Hit::file(p), false, w, cx),
                                Err(e) => s.error(e),
                            }
                            s.persist(cx);
                            cx.notify()
                        });
                    }
                })
                .detach();
            }
            Save => {
                if let Some(i) = self.active {
                    let t = &mut self.tabs[i];
                    if t.dirty && !t.large && !t.conflict {
                        let body = t.body(cx);
                        match disk::save(&t.path, &t.original, &body) {
                            Ok(()) => {
                                t.original = disk::hash(&body);
                                t.stamp = stamp(&t.path);
                                t.dirty = false;
                                if let Some(r) = self.root() {
                                    let _ = self.events.try_send(r);
                                }
                            }
                            Err(e) => {
                                t.conflict = true;
                                self.error(e);
                            }
                        }
                    }
                }
            }
            Discard => {
                if let Some(i) = self.active {
                    let tab = &self.tabs[i];
                    let h = tab.location(cx);
                    match disk::read(&tab.path) {
                        Ok(_) => {
                            let _ = fs::remove_file(disk::draft(&tab.path));
                            self.tabs.remove(i);
                            self.active = None;
                            self.open(h, true, w, cx);
                        }
                        Err(e) => self.error(e),
                    }
                }
            }
            Close => {
                if let Some(i) = self.active {
                    self.close(i, w, cx)
                }
            }
            Explorer => {
                self.sidebar = self.mode != Explorer || !self.sidebar;
                self.mode = Explorer;
                self.refocus(w, cx);
            }
            Back | Forward => {
                let prev = if m == Back {
                    self.back.pop()
                } else {
                    self.forward.pop()
                };
                if let Some(h) = prev {
                    if let Some(t) = self.current() {
                        let cur = t.location(cx);
                        if m == Back {
                            self.forward.push(cur)
                        } else {
                            self.back.push(cur)
                        }
                    }
                    self.open(h, true, w, cx)
                }
            }
            Split => {
                if self.preview.take().is_some() || self.secondary.take().is_some() {
                } else if let Some(t) = self.current() {
                    self.secondary = Some(t.path.clone());
                    if self.tabs.len() > 1 {
                        self.select((self.active.unwrap() + 1) % self.tabs.len(), w, cx)
                    }
                }
            }
            Theme => {
                self.light = !self.light;
                theme(self.light, cx);
            }
            StopShell => {
                self.terminal_visible = false;
                self.shell = None;
                self.refocus(w, cx);
            }
            Restore => {
                if let Some(tab) = self.current().filter(|t| !t.large && !t.conflict) {
                    let path = tab.path.clone();
                    let editor = tab.editor.clone();
                    let loc = tab.location(cx);
                    let text = editor.read(cx).text().clone();
                    cx.spawn_in(w, async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                let new = text.to_string();
                                let previous = disk::head_text(&path)?.replace("\r\n", "\n");
                                anyhow::Ok((
                                    disk::hash(&new),
                                    disk::restore_edit(&previous, &new, loc.line),
                                ))
                            })
                            .await;
                        let _ = this.update_in(cx, |s, w, cx| {
                            if s.current().is_none_or(|t| t.editor != editor || t.conflict) {
                                return;
                            }
                            match result {
                                Ok((hash, Some(edit)))
                                    if disk::hash(&editor.read(cx).value()) == hash =>
                                {
                                    editor.update(cx, |e, cx| e.replace_ranges([edit], w, cx))
                                }
                                Ok(_) => s.info = s.t(Msg::Empty).into(),
                                Err(e) => s.error(e),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            Terminal => {
                if self.terminal_visible {
                    self.terminal_visible = false;
                    self.refocus(w, cx);
                } else {
                    if self.shell.is_none() {
                        let dir = self
                            .root()
                            .or_else(|| self.current()?.path.parent().map(PathBuf::from))
                            .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().into()));
                        if let Some(dir) = dir {
                            match terminal::Shell::start(dir, w, cx) {
                                Ok(t) => self.shell = Some(t),
                                Err(e) => self.error(e),
                            }
                        }
                    }
                    if let Some(t) = &self.shell {
                        t.read(cx).focus.clone().focus(w, cx);
                        self.terminal_visible = true;
                    }
                }
            }
            Diff | Blame => {
                if self.preview.take().is_some() {
                    cx.notify();
                    return;
                }
                if let Some(t) = self.current() {
                    let path = t.path.clone();
                    let root = path.parent().unwrap().to_owned();
                    let seq = self.seq;
                    cx.spawn_in(w, async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                disk::git(
                                    &root,
                                    if m == Diff {
                                        &["diff", "--no-ext-diff", "--no-textconv", "HEAD"]
                                    } else {
                                        &["blame", "--date=short"]
                                    },
                                    Some(&path),
                                )
                            })
                            .await;
                        let _ = this.update_in(cx, |s, w, cx| {
                            if seq != s.seq {
                                return;
                            }
                            match result {
                                Ok(value) => {
                                    s.secondary = None;
                                    s.preview = Some((
                                        s.t(m).into(),
                                        cx.new(|cx| {
                                            EditorState::new(w, cx)
                                                .language(if m == Diff { "diff" } else { "text" })
                                                .default_value(value)
                                                .soft_wrap(false)
                                        }),
                                    ));
                                }
                                Err(e) => s.error(e),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            _ => {
                self.sidebar = true;
                self.mode = m;
                self.query.update(cx, |e, cx| {
                    e.set_value("", w, cx);
                    if filterable(m) {
                        e.focus(w, cx)
                    }
                });
                self.filter(w, cx)
            }
        }
        self.persist(cx);
        cx.notify();
    }
    pub(super) fn handle(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let key = k.key.as_str();
        let mods = k.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if self.tree.edit.is_some() && key == "escape" {
            self.tree.edit = None;
            self.refocus(w, cx);
            cx.notify();
        } else if primary && key == "q" {
            if self.flush(cx) {
                cx.quit()
            }
        } else if let Some((command, _, _)) = self
            .bindings
            .iter()
            .find(|(_, stroke, _)| stroke.key.eq_ignore_ascii_case(key) && stroke.modifiers == mods)
        {
            self.action(*command, w, cx);
        } else if primary && matches!(key, "=" | "-" | "+" | "0") {
            self.zoom = if key == "0" {
                14.
            } else {
                (self.zoom + if key == "-" { -1. } else { 1. }).clamp(10., 30.)
            };
            cx.notify()
        } else if primary && mods.shift && key == "p" {
            self.action(Commands, w, cx)
        } else if let Some((cmd, _)) = SHORTCUTS.iter().find(|(m, k)| {
            !self.bindings.iter().any(|b| b.0 == *m)
                && !k.is_empty()
                && (*k == "F12" || *k == "⇧F12" || primary)
                && k.starts_with('⇧') == mods.shift
                && k.trim_start_matches('⇧').eq_ignore_ascii_case(key)
        }) {
            self.action(*cmd, w, cx)
        } else if key == "escape" && self.mode != Explorer {
            self.cancel_query();
            self.mode = Explorer;
            self.refocus(w, cx);
            cx.notify()
        } else if self.mode != Explorer
            && self.query.read(cx).focus_handle(cx).is_focused(w)
            && matches!(key, "up" | "down")
        {
            self.selected = if key == "up" {
                self.selected.saturating_sub(1)
            } else {
                (self.selected + 1).min(self.hits.len().saturating_sub(1))
            };
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Top);
            cx.notify()
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}
pub(super) fn filterable(m: Msg) -> bool {
    matches!(
        m,
        Search | Files | Symbols | Outline | Commands | Changes | Favorites
    )
}
pub(super) fn relative_path(p: &Path, roots: &[PathBuf]) -> String {
    roots
        .iter()
        .find_map(|r| {
            p.strip_prefix(if roots.len() > 1 {
                r.parent().unwrap_or(r)
            } else {
                r
            })
            .ok()
        })
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}
pub(super) fn key_name(k: &str) -> String {
    if k.is_empty() {
        return String::new();
    }
    let prefix = if k.ends_with("F12") {
        ""
    } else if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    format!("{prefix}{k}")
}
