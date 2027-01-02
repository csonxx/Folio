use super::*;

pub(super) struct Tree {
    pub width: f32,
    pub compact: bool,
    pub favorites: Vec<PathBuf>,
    pub scroll: UniformListScrollHandle,
    pub outline_open: bool,
    pub outline: Vec<Hit>,
    revision: u64,
    pub edit: Option<(Msg, PathBuf)>,
    pub name: Entity<InputState>,
    pub target: Option<PathBuf>,
}

impl Tree {
    pub fn new(session: &Session, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let name = cx.new(|cx| InputState::new(w, cx));
        cx.subscribe_in(&name, w, |s, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                s.finish_name(w, cx);
            }
        })
        .detach();
        Self {
            name,
            edit: None,
            target: None,
            scroll: UniformListScrollHandle::new(),
            width: session.sidebar_width.unwrap_or(250.).clamp(180., 650.),
            compact: session.compact,
            favorites: session.favorites.clone(),
            outline_open: session.outline_open,
            outline: vec![],
            revision: 0,
        }
    }
}

fn children(
    root: &Path,
    snap: &Snapshot,
    expanded: &HashSet<PathBuf>,
    compact: bool,
    out: &mut Vec<Row>,
) {
    // Only visit expanded directories. Jump past each collapsed subtree in the
    // sorted snapshot instead of rebuilding a workspace-wide map on every click.
    let entries = |parent: &Path| {
        let mut out = Vec::new();
        for (items, dir) in [(&snap.folders, true), (snap.paths.as_ref(), false)] {
            let mut paths = subtree(items, Some(parent));
            while let Some((path, rest)) = paths.split_first() {
                paths = rest;
                let Ok(rel) = path.strip_prefix(parent) else {
                    continue;
                };
                let Some(first) = rel.iter().next() else {
                    continue;
                };
                if path.parent() == Some(parent) {
                    out.push((path.as_path(), dir));
                    if dir {
                        paths = &rest[rest.partition_point(|p| p.starts_with(path))..];
                    }
                } else {
                    let child = parent.join(first);
                    paths = &rest[rest.partition_point(|p| p.starts_with(&child))..];
                }
            }
        }
        out
    };
    let mut stack = vec![(root, 0, true)];
    while let Some((start, depth, dir)) = stack.pop() {
        let mut path = start;
        if depth > 0 {
            if compact && dir {
                while let [(only, true)] = entries(path).as_slice() {
                    path = only;
                }
            }
            let label = path
                .strip_prefix(start.parent().unwrap())
                .unwrap()
                .to_string_lossy()
                .into_owned();
            out.push(Row {
                path: path.to_owned(),
                label,
                depth,
                dir,
            });
            if !dir || !expanded.contains(path) {
                continue;
            }
        }
        for (p, is_dir) in entries(path).into_iter().rev() {
            stack.push((p, depth + 1, is_dir));
        }
    }
}
impl Workspace {
    pub(super) fn rebuild(&mut self) {
        self.rows.clear();
        for root in &self.roots {
            self.rows.push(Row {
                path: root.clone(),
                depth: 0,
                dir: true,
                label: base(root).into(),
            });
            if self.expanded.contains(root) {
                if let Some(s) = self.snapshots.get(root) {
                    children(root, s, &self.expanded, self.tree.compact, &mut self.rows);
                }
            }
        }
    }
    pub(super) fn scroll_active(&self) {
        if let Some(p) = self.current().map(|t| &t.path) {
            if let Some(i) = self.rows.iter().position(|r| &r.path == p) {
                self.tree.scroll.scroll_to_item(i, ScrollStrategy::Center);
            }
        }
    }
    pub(super) fn reveal_folder(&mut self, dir: &Path) -> bool {
        let mut changed = false;
        for p in dir.ancestors() {
            changed |= self.expanded.insert(p.to_owned());
            if self.roots.iter().any(|r| p == r) {
                break;
            }
        }
        if changed {
            self.rescan(dir)
        }
        self.tree.target = Some(dir.to_owned());
        changed
    }
    pub(super) fn follow_file(&mut self) {
        let Some(dir) = self
            .current()
            .and_then(|t| t.path.parent())
            .map(Path::to_owned)
        else {
            return;
        };
        if !self.roots.iter().any(|r| dir.starts_with(r)) {
            self.tree.target = None;
            return;
        }
        if self.reveal_folder(&dir) {
            self.rebuild();
        }
        self.scroll_active();
    }
    pub(super) fn remove_root(&mut self, path: &Path) {
        self.roots.retain(|p| p != path);
        self.snapshots.remove(path);
        self.inventories.clear();
        self.demand = None;
        self.watchers.remove(path);
        self.tree.target = None;
        self.rebuild();
    }
    pub(super) fn refresh_outline(&mut self, cx: &mut Context<Self>) {
        self.tree.revision += 1;
        let rev = self.tree.revision;
        if self
            .tree
            .outline
            .first()
            .is_some_and(|h| self.current().is_none_or(|t| t.path != h.path))
        {
            self.tree.outline.clear();
        }
        if !self.tree.outline_open {
            self.tree.outline.clear();
            return;
        }
        let Some(t) = self
            .current()
            .filter(|t| !t.large && grammar(language(&t.path)).is_some())
        else {
            return;
        };
        let text = t.editor().read(cx).text().clone();
        let path = t.path.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            if !this
                .update(cx, |s, _| s.tree.revision == rev)
                .unwrap_or(false)
            {
                return;
            }
            let hits = cx
                .background_executor()
                .spawn(async move { symbols(&path, &text.to_string()) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.tree.revision == rev {
                    s.tree.outline = hits;
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn toggle_panel(&mut self, mode: Msg, w: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar
            && (self.mode == mode || (mode == Search && matches!(self.mode, Files | Symbols)))
        {
            self.cancel_query();
            self.tree.edit = None;
            self.sidebar = false;
            self.mode = Explorer;
            self.refocus(w, cx);
            cx.notify();
        } else {
            self.action(mode, w, cx);
        }
    }
    pub(super) fn tree_action(
        &mut self,
        m: Msg,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.info.clear();
        match m {
            File => self.open(Hit::file(path.to_owned()), false, w, cx),
            New | NewFolder | Rename => {
                self.tree.edit = Some((m, path.to_owned()));
                self.tree.name.update(cx, |e, cx| {
                    e.set_value(
                        if m == Rename {
                            base(path).to_owned()
                        } else {
                            String::new()
                        },
                        w,
                        cx,
                    );
                    e.focus(w, cx);
                    e.select_all(w, cx);
                });
            }
            CopyPath | CopyRelative => {
                let p = if m == CopyRelative {
                    self.roots
                        .iter()
                        .filter(|r| path.starts_with(r))
                        .max_by_key(|r| r.components().count())
                        .and_then(|r| path.strip_prefix(r).ok())
                        .unwrap_or(path)
                } else {
                    path
                };
                let value = if p.as_os_str().is_empty() {
                    ".".into()
                } else {
                    p.to_string_lossy().into_owned()
                };
                cx.write_to_clipboard(ClipboardItem::new_string(value));
            }
            Reveal => cx.reveal_path(path),
            Remove => self.remove_root(path),
            Star | Unstar => {
                self.tree.favorites.retain(|p| p != path);
                if m == Star {
                    self.tree.favorites.push(path.to_owned());
                }
                if self.mode == Favorites {
                    self.filter(w, cx);
                }
            }
            Trash => {
                let p = path.to_owned();
                let rx = w.prompt(
                    PromptLevel::Warning,
                    self.t(Trash),
                    Some(&path.display().to_string()),
                    &[self.t(Cancel), self.t(Trash)],
                    cx,
                );
                cx.spawn_in(w, async move |this, cx| {
                    if let Ok(1) = rx.await {
                        let _ = this.update_in(cx, |s, w, cx| s.relocate(&p, None, w, cx));
                    }
                })
                .detach();
            }
            _ => self.action(m, w, cx),
        }
        self.persist(cx);
        cx.notify();
    }
    pub(super) fn finish_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((m, p)) = self.tree.edit.clone() else {
            return;
        };
        let value = self.tree.name.read(cx).value().to_string();
        if value.trim().is_empty()
            || value.contains(['/', '\\', '\0'])
            || Path::new(&value).file_name() != Some(value.as_ref())
        {
            self.error(self.t(InvalidName));
            cx.notify();
            return;
        }
        if m == Rename {
            self.relocate(&p, Some(p.with_file_name(value)), w, cx);
            return;
        }
        let dest = p.join(value);
        let result = if m == NewFolder {
            fs::create_dir(&dest)
        } else {
            fs::File::create_new(&dest).map(drop)
        };
        match result {
            Ok(()) => {
                self.tree.edit = None;
                self.info.clear();
                if m == New {
                    self.open(Hit::file(dest), false, w, cx);
                } else {
                    self.reveal_folder(&dest);
                    self.refocus(w, cx);
                }
                self.rescan(&p);
                self.persist(cx);
            }
            Err(e) => self.error(e),
        }
        cx.notify()
    }
    pub(super) fn rescan(&self, path: &Path) {
        for r in self.roots.iter().filter(|r| path.starts_with(r)) {
            let _ = self.events.try_send(r.clone());
        }
    }
    pub(super) fn relocate(
        &mut self,
        from: &Path,
        to: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if to.as_deref() == Some(from) {
            self.tree.edit = None;
            self.refocus(w, cx);
            cx.notify();
            return;
        }
        if self.roots.iter().any(|r| r.starts_with(from))
            || self.tabs.iter().any(|t| {
                (t.path.starts_with(from) && (t.dirty || t.conflict))
                    || to.as_ref().is_some_and(|dest| t.path.starts_with(dest))
            })
        {
            self.error(self.t(Unsaved));
            cx.notify();
            return;
        }
        let res = match &to {
            Some(dst) => disk::move_exclusive(from, dst),
            None => trash::delete(from).map_err(Into::into),
        };
        if let Err(e) = res {
            self.error(e);
            cx.notify();
            return;
        }
        for tab in &self.tabs {
            if tab.path.starts_with(from) && tab.editor.is_some() && !tab.large {
                tab.track.checkpoint(
                    &tab.path,
                    if to.is_some() { Rename } else { Trash },
                    &tab.body(cx),
                );
            }
        }
        self.relocated(from, to, w, cx);
    }
    pub(super) fn relocated(
        &mut self,
        from: &Path,
        to: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tree.edit = None;
        self.tree.target = None;
        self.info.clear();
        let remap = |p: &Path| -> Option<PathBuf> {
            if let Ok(rel) = p.strip_prefix(from) {
                to.as_ref().map(|dst| {
                    if rel.as_os_str().is_empty() {
                        dst.clone()
                    } else {
                        dst.join(rel)
                    }
                })
            } else {
                Some(p.to_owned())
            }
        };
        self.tree.favorites = self
            .tree
            .favorites
            .iter()
            .filter_map(|p| remap(p))
            .collect();
        self.expanded = self.expanded.iter().filter_map(|p| remap(p)).collect();
        for g in &mut self.groups {
            g.tabs.retain_mut(|h| {
                if let Some(p) = remap(&h.path) {
                    h.path = p;
                    true
                } else {
                    false
                }
            });
            g.current = remap(&g.current).unwrap_or_default();
            for history in [&mut g.back, &mut g.forward] {
                history.retain_mut(|h| {
                    if let Some(p) = remap(&h.path) {
                        h.path = p;
                        true
                    } else {
                        false
                    }
                });
            }
            g.primary = g.primary.as_deref().and_then(remap);
            g.secondary = g.secondary.as_deref().and_then(remap);
        }
        self.groups.retain(|g| !g.tabs.is_empty());
        for history in [
            &mut self.back,
            &mut self.forward,
            &mut self.marks,
            &mut self.edit_trail,
        ] {
            history.retain_mut(|h| {
                if let Some(path) = remap(&h.path) {
                    h.path = path;
                    true
                } else {
                    false
                }
            });
        }
        self.pins = self.pins.iter().filter_map(|p| remap(p)).collect();
        self.recent = self.recent.iter().filter_map(|p| remap(p)).collect();
        self.transient = self.transient.as_ref().and_then(|p| remap(p));
        self.primary = self.primary.as_ref().and_then(|p| remap(p));
        let mut active = self.current().and_then(|t| remap(&t.path));
        let secondary = self.secondary.as_ref().and_then(|p| remap(p));
        for tab in &mut self.tabs {
            if tab.path.starts_with(from)
                && let Some(saved) = &mut tab.saved
                && let Some(path) = remap(&tab.path)
            {
                saved.path = path.clone();
                tab.path = path;
            }
        }
        let reopen = self
            .tabs
            .iter()
            .filter(|t| t.path.starts_with(from))
            .filter_map(|t| {
                Some(Hit {
                    path: remap(&t.path)?,
                    ..t.location(cx)
                })
            })
            .collect::<Vec<_>>();
        self.tabs.retain(|t| !t.path.starts_with(from));
        self.active = None;
        self.preview = None;
        for h in reopen {
            self.open(h, true, w, cx);
        }
        if active.is_none() {
            active = self.tabs.last().map(|t| t.path.clone());
        }
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| Some(&t.path) == active.as_ref())
        {
            self.select(i, w, cx);
        } else {
            self.refresh_outline(cx);
            self.refocus(w, cx);
        }
        self.secondary = secondary.filter(|p| self.tabs.iter().any(|t| &t.path == p));
        if let Some(dst) = to {
            if let Some(dir) = dst.parent() {
                self.reveal_folder(dir);
            }
            self.rescan(&dst);
        }
        self.rescan(from);
        self.persist(cx);
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::{Snapshot, children, scan};
    use std::{collections::HashSet, fs, path::Path, sync::Arc};
    #[test]
    fn ordered_compact_tree_preserves_empty_dirs() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let empty = root.join("empty");
        let inner = root.join("src").join("lib");
        fs::create_dir(&empty)?;
        fs::create_dir_all(&inner)?;
        fs::write(inner.join("apple.dart"), "")?;
        fs::write(root.join("a.go"), "")?;
        let mut folders = vec![];
        let paths = scan(root, Some(&mut folders));
        folders.sort_unstable();
        assert_eq!(paths.len(), 2);
        let snap = Snapshot {
            folders,
            paths: Arc::new(paths),
            marks: Default::default(),
            changes: vec![],
            ..Default::default()
        };
        let mut rows = vec![];
        let expanded = HashSet::from([root.to_owned(), inner.clone()]);
        children(root, &snap, &expanded, true, &mut rows);
        assert_eq!(rows.len(), 4);
        assert!(rows[0].dir && rows[0].path == empty);
        assert_eq!(rows[1].path, inner);
        assert_eq!(
            rows[1].label,
            Path::new("src").join("lib").display().to_string()
        );
        assert_eq!(rows[2].depth, 2);
        assert_eq!(rows[3].label, "a.go");
        rows.clear();
        children(root, &snap, &expanded, false, &mut rows);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].label, "src");
        Ok(())
    }
}
