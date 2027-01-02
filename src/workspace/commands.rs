use super::*;
use gpui::ScrollStrategy;
const SETTINGS: [Msg; 14] = [
    Language,
    Theme,
    Compact,
    WrapLines,
    Numbers,
    Guides,
    FormatSave,
    Retention,
    EditKeys,
    Prefs,
    AllHistory,
    ClearHistory,
    Actions,
    Commands,
];

pub(super) fn intercepted(k: &Keystroke) -> bool {
    let primary = if cfg!(target_os = "macos") {
        k.modifiers.platform
    } else {
        k.modifiers.control
    };
    (primary && k.modifiers.shift && k.key.eq_ignore_ascii_case("f"))
        || matches!(k.key.as_str(), "up" | "down")
}

use disk::file_location;
fn initials(s: &str) -> String {
    let mut boundary = true;
    s.chars()
        .filter_map(|c| {
            let take = c.is_alphanumeric() && (boundary || c.is_uppercase());
            boundary = !c.is_alphanumeric();
            take.then_some(c.to_ascii_lowercase())
        })
        .collect()
}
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
        if cmd == Peek && !self.bindings.iter().any(|b| b.0 == Peek) {
            return "Alt F12".into();
        }
        self.bindings
            .iter()
            .find(|v| v.0 == cmd)
            .map(|v| v.2.clone())
            .unwrap_or_else(|| key_name(key))
    }

    pub(super) fn cancel_query(&mut self) {
        self.park_search();
        self.cancel_results();
    }
    fn cancel_results(&mut self) {
        self.seq += 1;
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.cancelled = Default::default();
        self.busy = false;
    }

    pub(super) fn filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.cancel_results();
        let seq = self.seq;
        let mode = self.mode;
        let cancelled = self.cancelled.clone();
        let query = self.query.read(cx).value().to_string();
        let q = query.to_lowercase();
        self.snippet.clear();
        self.grouped.clear();
        if mode != Search {
            self.skipped.clear();
        }
        let repeat = matches!(mode, Search | Files | Symbols | Refs)
            && self
                .last_query
                .as_ref()
                .is_some_and(|(m, q)| *m == mode && q == &query);
        if repeat {
            if self.anchor.is_none() {
                self.anchor = self.hits.get(self.selected).cloned();
            }
        } else {
            self.anchor = None;
            self.skipped.clear();
            self.scroll = UniformListScrollHandle::new();
            self.collapsed.clear();
        }
        self.last_query = Some((mode, query.clone()));
        self.selected = 0;
        self.hits.clear();
        self.busy = false;
        let roots = self.roots.clone();

        let arg = self.current().map(|t| {
            let e = t.editor().read(cx);
            (t.path.clone(), e.text().clone(), e.cursor())
        });
        let active = self.current_project();
        let tab_filter = if mode == Search {
            TextQuery::parse(&query).tabs
        } else {
            None
        };
        let area = if mode == Search {
            TextQuery::parse(&query).area
        } else {
            None
        };
        let scope = if area == Some("dir") {
            self.current()
                .and_then(|t| t.path.parent().map(Path::to_owned))
        } else if area == Some("checkout") {
            self.current()
                .zip(self.root())
                .map(|(t, r)| checkout(&t.path, &r))
        } else if area == Some("module") {
            active.clone()
        } else if area.is_some() || tab_filter.is_some() {
            None
        } else if matches!(mode, Definition | Precise | Impl | FindRefs) {
            active.clone()
        } else if self.search_options.all {
            None
        } else {
            self.scope.clone()
        };
        if matches!(area, Some("dir" | "module" | "checkout"))
            && !scope
                .as_ref()
                .is_some_and(|p| roots.iter().any(|r| p.starts_with(r)))
        {
            self.info = self.t(Msg::Empty).to_owned();
            cx.notify();
            return;
        }
        let metrics = std::env::var_os("FOLIO_METRICS").is_some();
        let start = std::time::Instant::now();
        let need = match mode {
            Files => true,
            Search | Symbols => !query.is_empty(),
            Refs => self
                .ref_target
                .as_ref()
                .is_some_and(|(name, _, _)| !name.is_empty()),
            _ => false,
        };
        if need && tab_filter.is_none() && !self.prepare_search(scope.clone(), w, cx) {
            self.busy = true;
            cx.notify();
            return;
        }
        if !need || tab_filter.is_some() {
            self.park_search()
        }
        let paths = if let Some(dirty) = tab_filter {
            let mut files = self
                .tabs
                .iter()
                .filter(|t| !dirty || t.dirty)
                .map(|t| t.path.clone())
                .collect::<Vec<_>>();
            files.sort_unstable();
            vec![Arc::new(files)]
        } else {
            self.demand
                .as_ref()
                .map(|d| d.paths.clone())
                .unwrap_or_default()
        };
        let functions = self.functions_only;
        let limit = self.limit;
        let recent = self.recent.clone();
        let opened = self.tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>();
        let mut snapshots = Vec::new();
        if matches!(
            mode,
            Search | Refs | Symbols | Definition | Precise | FindRefs | Impl
        ) {
            for t in self
                .tabs
                .iter()
                .filter(|t| t.dirty && scope.as_ref().is_none_or(|p| t.path.starts_with(p)))
            {
                if matches!(mode, Search | Refs | Symbols)
                    && !paths.iter().any(|ps| ps.binary_search(&t.path).is_ok())
                    && !(mode == Search
                        && self.roots.iter().any(|r| t.path.starts_with(r))
                        && !t.path.exists())
                {
                    continue;
                }
                snapshots.push((
                    t.path.clone(),
                    t.editor.as_ref().map(|e| e.read(cx).text().clone()),
                ));
            }
        }
        // Cloning a rope shares immutable pages. Flatten only on the search worker,
        // after debounce and cancellation, including for deferred recovery tabs.
        let snapshot_buffers = move || {
            snapshots
                .into_iter()
                .filter_map(|(path, rope)| {
                    let text = match rope {
                        Some(r) => r.to_string(),
                        None => disk::recovered(&path).ok()??.body.replace("\r\n", "\n"),
                    };
                    Some((path, text))
                })
                .collect::<HashMap<_, _>>()
        };
        match mode {
            Marks | JumpTrail | EditTrail => {
                let list = match mode {
                    Marks => &self.marks,
                    JumpTrail => &self.back,
                    _ => &self.edit_trail,
                };
                self.hits = list
                    .iter()
                    .filter(|h| h.path.to_string_lossy().to_lowercase().contains(&q))
                    .map(|h| Hit {
                        label: format!("{} · {}", base(&h.path), h.line + 1),
                        detail: if mode == Marks && !h.detail.is_empty() {
                            format!("{} · {}", relative_path(&h.path, &roots), h.detail)
                        } else {
                            relative_path(&h.path, &roots)
                        },
                        ..h.clone()
                    })
                    .collect();
                if mode == JumpTrail {
                    self.hits.reverse();
                }
                self.snippet(cx);
            }
            SaveSet => {
                let name = query.trim();
                if self.current().is_some()
                    && !name.is_empty()
                    && name.len() <= 128
                    && !self
                        .groups
                        .iter()
                        .any(|g| g.name.eq_ignore_ascii_case(name))
                {
                    self.hits.push(Hit {
                        label: name.into(),
                        detail: format!("{}", self.tabs.len()),
                        ..Default::default()
                    })
                }
            }
            LoadSet | DeleteSet => {
                self.hits = self
                    .groups
                    .iter()
                    .filter(|g| g.name.to_lowercase().contains(&q))
                    .map(|g| Hit {
                        label: g.name.clone(),
                        detail: format!("{} · {}", g.tabs.len(), base(&g.current)),
                        ..Default::default()
                    })
                    .collect();
            }
            LocalHistory | External | AllHistory => self.versions(q, cx),
            Recent | Projects => {
                self.hits = if mode == Recent {
                    &self.recent
                } else {
                    &self.projects
                }
                .iter()
                .filter(|p| p.exists() && p.to_string_lossy().to_lowercase().contains(&q))
                .cloned()
                .map(Hit::file)
                .collect()
            }
            History | Actions => {
                self.hits = if mode == History {
                    self.history.clone()
                } else {
                    self.prefs.tools.keys().cloned().collect()
                }
                .into_iter()
                .filter(|s| s.to_lowercase().contains(&q))
                .map(|label| Hit {
                    label,
                    ..Default::default()
                })
                .collect()
            }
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
                self.hits = SETTINGS
                    .into_iter()
                    .enumerate()
                    .map(|(line, m)| Hit {
                        label: self.t(m).into(),
                        line,
                        detail: match m {
                            Language => LANGS[self.lang].1.into(),
                            WrapLines if self.prefs.wrap => "✓".into(),
                            Numbers if self.prefs.line_numbers => "✓".into(),
                            Guides if self.prefs.indent_guides => "✓".into(),
                            Retention => self.prefs.history_days.to_string(),
                            FormatSave if self.prefs.format_on_save => "✓".into(),
                            Compact if self.tree.compact => "✓".into(),
                            _ => String::new(),
                        },
                        ..Default::default()
                    })
                    .collect()
            }
            Commands => {
                let mut choices = Vec::new();
                for (i, (m, k)) in SHORTCUTS.iter().enumerate() {
                    let label = self.t(*m);
                    let score = [label, m.get(0)]
                        .into_iter()
                        .filter_map(|text| {
                            let text = text.to_lowercase();
                            if text == q {
                                Some(0)
                            } else if text.starts_with(&q) {
                                Some(1)
                            } else if text.contains(&q) {
                                Some(2)
                            } else {
                                fuzzy(&q, &text).map(|n| 3 + n)
                            }
                        })
                        .min();
                    if let Some(score) = score {
                        let order = self
                            .recent_commands
                            .iter()
                            .position(|x| x == m)
                            .unwrap_or(usize::MAX);
                        choices.push((
                            (score, order),
                            Hit {
                                label: label.into(),
                                detail: self.shortcut(*m, k),
                                line: i,
                                ..Default::default()
                            },
                        ));
                    }
                }
                choices.sort_by_key(|x| x.0);
                self.hits = choices.into_iter().map(|(_, h)| h).collect()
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
                if let Some(root) = self.current_project() {
                    match disk::git_choices(&root, mode == Worktrees) {
                        Ok(hits) => self.hits = hits,
                        Err(e) => self.error(e),
                    }
                }
            }
            Search | Refs => {
                let misses = self.misses.clone();
                let refs = mode == Refs;
                let receiver = self
                    .ref_target
                    .as_ref()
                    .and_then(|(_, p, r)| Some((p.clone(), r.clone()?)))
                    .filter(|_| refs);
                let (term, origin) = if refs {
                    let Some((term, p, _)) = self.ref_target.clone() else {
                        return;
                    };
                    (term, Some(p))
                } else {
                    (
                        TextQuery::parse(&query).term.to_owned(),
                        self.current().map(|t| t.path.clone()),
                    )
                };
                if term.is_empty() {
                    cx.notify();
                    return;
                }
                let changed_only = area == Some("changed");
                let options = self.search_options;
                let glob = self.pattern.read(cx).value().to_string();
                let indexed = refs
                    && term.chars().all(|c| c.is_alphanumeric() || c == '_')
                    && term.is_ascii();
                self.busy = true;
                self.info.clear();
                cx.spawn_in(w, async move |this, cx| {
                    if !refs && term.len() < 4 {
                        cx.background_executor()
                            .timer(Duration::from_millis(12))
                            .await;
                        if !this.update(cx, |s, _| s.seq == seq).unwrap_or(false) {
                            return;
                        }
                    }
                    let (send, receive) = async_channel::unbounded();
                    let task = cx.background_executor().spawn(async move {
                        let buffers = snapshot_buffers();
                        let mut inputs = paths
                            .iter()
                            .flat_map(|ps| {
                                subtree(ps, scope.as_deref()).iter().map(|p| p.as_path())
                            })
                            .collect::<Vec<_>>();
                        if refs {
                            inputs.retain(|p| {
                                origin.as_ref().is_some_and(|o| language(o) == language(p))
                            });
                            if indexed {
                                for root in roots
                                    .iter()
                                    .filter(|r| scope.as_ref().is_none_or(|p| p.starts_with(r)))
                                {
                                    Index::open(root)?.reference_inputs(
                                        &term,
                                        &mut inputs,
                                        &cancelled,
                                    )?;
                                }
                            }
                        }
                        for p in buffers.keys() {
                            if (!refs
                                || origin.as_ref().is_some_and(|o| language(o) == language(p)))
                                && !inputs.contains(&p.as_path())
                            {
                                inputs.push(p.as_path())
                            }
                        }
                        if !refs {
                            let filter = TextQuery::parse(&query);
                            let changed = if changed_only {
                                let mut changes = HashSet::new();
                                let mut repos = HashSet::new();
                                for root in &roots {
                                    repos.insert(root.clone());
                                    if !root.join(".git").exists() {
                                        repos.extend(
                                            children_at(root, collection(root))
                                                .0
                                                .into_iter()
                                                .filter(|dir| dir.join(".git").exists()),
                                        );
                                    }
                                    if let Some(p) =
                                        origin.as_deref().filter(|p| p.starts_with(root))
                                    {
                                        repos.insert(checkout(p, root));
                                    }
                                }
                                for repo in repos {
                                    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                                        return Ok(());
                                    }
                                    changes
                                        .extend(disk::changes(&repo).into_iter().map(|h| h.path));
                                }
                                Some(changes)
                            } else {
                                None
                            };
                            inputs.retain(|p| {
                                changed.as_ref().is_none_or(|set| set.contains(*p))
                                    && filter.matches(p, &roots)
                            });
                        }
                        if !refs && !glob.trim().is_empty() {
                            let mut builder = ignore::overrides::OverrideBuilder::new("");
                            for g in glob.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                                builder.add(g)?;
                            }
                            let filter = builder.build()?;
                            inputs.retain(|p| {
                                let rel = scope
                                    .as_ref()
                                    .and_then(|r| p.strip_prefix(r).ok())
                                    .or_else(|| roots.iter().find_map(|r| p.strip_prefix(r).ok()))
                                    .unwrap_or(p);
                                !filter.matched(rel, false).is_ignore()
                            });
                        }
                        if roots.len() > 1 {
                            let mut unique = HashSet::new();
                            inputs.retain(|p| unique.insert(*p));
                        }
                        if let Some(origin) = origin {
                            if let Some(i) = inputs
                                .iter()
                                .position(|p| p.as_os_str() == origin.as_os_str())
                            {
                                inputs.swap(0, i);
                            }
                        }
                        options.search_cached(
                            inputs,
                            &term,
                            refs,
                            &cancelled,
                            &buffers,
                            limit,
                            Some(&misses),
                            |mut batch| {
                                if let Some((p, recv)) = &receiver {
                                    annotate_receivers(&mut batch, p, recv, &buffers, &cancelled);
                                }
                                let _ = send.try_send(batch);
                            },
                        )
                    });
                    while let Ok(batch) = receive.recv().await {
                        if !this
                            .update(cx, |s, cx| {
                                if s.seq != seq {
                                    return false;
                                }
                                if metrics && s.hits.is_empty() {
                                    eprintln!("folio.first {mode:?} {:?}", start.elapsed())
                                }
                                s.hits.extend(batch);
                                cx.notify();
                                true
                            })
                            .unwrap_or(false)
                        {
                            return;
                        }
                    }
                    let result = task.await;
                    let _ = this.update(cx, |s, cx| {
                        if s.seq != seq {
                            return;
                        }
                        if metrics {
                            eprintln!(
                                "folio.query {mode:?} hits={} {:?}",
                                s.hits.len(),
                                start.elapsed()
                            )
                        }
                        s.busy = false;
                        if s.mode == Search {
                            // Batches already contain contiguous hits per file. Never move
                            // the selected result when a slower worker finishes.

                            s.grouped = s.hits.clone();
                            if !s.collapsed.is_empty() {
                                let mut seen = HashSet::new();
                                s.hits.retain(|h| {
                                    !s.collapsed.contains(&h.path) || seen.insert(h.path.clone())
                                });
                            }
                        }
                        s.restore_selection();
                        if let Err(e) = result {
                            s.grouped.clear();
                            s.error(e)
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Symbols if query.is_empty() => {}
            Remove => self.hits = roots.into_iter().map(Hit::file).collect(),
            Explorer => {}
            _ => {
                self.busy = true;
                let executable = if matches!(mode, Precise | Impl | FindRefs) {
                    arg.as_ref()
                        .and_then(|(p, _, _)| self.prefs.language_servers.get(language(p)))
                        .cloned()
                } else {
                    None
                };
                cx.spawn_in(w, async move |this, cx| {
                    if matches!(mode, Files | Symbols) {
                        if !this.update(cx, |s, _| s.seq == seq).unwrap_or(false) {
                            return;
                        }
                    }
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let buffers = snapshot_buffers();
                            let mut auto = true;
                            let mut hits = vec![];
                            let indices = || {
                                roots
                                    .iter()
                                    .filter(|r| {
                                        if mode == Definition {
                                            active.as_ref().is_some_and(|p| p.starts_with(r))
                                        } else {
                                            scope.as_ref().is_none_or(|p| p.starts_with(r))
                                        }
                                    })
                                    .map(|r| Index::open(r))
                                    .collect::<anyhow::Result<Vec<_>>>()
                            };
                            if mode == Files {
                                #[cfg(windows)]
                                let q = q.replace('/', "\\");
                                let (q, line) = file_location(&q);
                                let leaf = q.rsplit_once(std::path::MAIN_SEPARATOR).map(|(_, s)| s);
                                let mut ranked = vec![];
                                for p in paths
                                    .iter()
                                    .flat_map(|ps| subtree(ps, scope.as_deref()))
                                    .chain(opened.iter().filter(|p| {
                                        !paths.iter().any(|ps| {
                                            subtree(ps, scope.as_deref()).binary_search(p).is_ok()
                                        })
                                    }))
                                {
                                    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                                        break;
                                    }
                                    let original = base(p);
                                    if let Some(leaf) = leaf
                                        && original.len() < leaf.len()
                                        && original.is_ascii()
                                    {
                                        continue;
                                    }
                                    let name: std::borrow::Cow<'_, str> = if original
                                        .bytes()
                                        .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
                                    {
                                        original.into()
                                    } else {
                                        original.to_lowercase().into()
                                    };
                                    let score = if let Some(leaf) = leaf {
                                        if !name.contains(leaf)
                                            || !relative_path(p, &roots).to_lowercase().contains(q)
                                        {
                                            continue;
                                        }
                                        if name == leaf { 0 } else { 1 }
                                    } else if name == q {
                                        0
                                    } else if name.starts_with(q) {
                                        1
                                    } else if name.contains(q) {
                                        2
                                    } else if initials(original).starts_with(q) {
                                        3
                                    } else if let Some(cost) =
                                        fuzzy(q, &name).filter(|v| *v <= q.len() * 2 + 4)
                                    {
                                        5 + cost
                                    } else {
                                        continue;
                                    };
                                    let local =
                                        active.as_ref().is_some_and(|dir| p.starts_with(dir));
                                    let adjacent = arg
                                        .as_ref()
                                        .is_some_and(|(file, _, _)| file.parent() == p.parent());
                                    ranked.push((
                                        score,
                                        !local,
                                        recent.iter().position(|r| r == p).unwrap_or(usize::MAX),
                                        !adjacent,
                                        p.components().count(),
                                        p,
                                    ));
                                }
                                if ranked.len() > limit && roots.len() == 1 {
                                    ranked.select_nth_unstable(limit);
                                    ranked.truncate(limit);
                                }
                                ranked.sort_unstable();
                                ranked.dedup();
                                hits = ranked
                                    .into_iter()
                                    .take(limit)
                                    .map(|(_, _, _, _, _, p)| Hit {
                                        line: line.map_or(0, |x| x.0),
                                        ..Hit::file(p.clone())
                                    })
                                    .collect();
                            } else if mode == Symbols {
                                let (owner, needle) =
                                    query.rsplit_once(['.', '/']).unwrap_or(("", &query));
                                let owner = owner.to_lowercase();
                                for idx in indices()? {
                                    hits.extend(
                                        idx.lookup_limit(
                                            needle,
                                            false,
                                            scope.as_deref(),
                                            functions,
                                            limit,
                                            &owner,
                                        )?
                                        .into_iter()
                                        .filter(|h| idx.current(&h.path)),
                                    );
                                }
                                hits.retain(|h| {
                                    !buffers.contains_key(&h.path)
                                        && paths.iter().any(|ps| ps.binary_search(&h.path).is_ok())
                                });
                                for (p, body) in &buffers {
                                    hits.extend(
                                        declarations(language(p), p, body)
                                            .into_iter()
                                            .filter(|(h, f)| {
                                                (!functions || *f)
                                                    && h.label
                                                        .to_lowercase()
                                                        .starts_with(&needle.to_lowercase())
                                            })
                                            .map(|(h, _)| h),
                                    );
                                }
                                if !owner.is_empty() {
                                    hits.retain(|h| {
                                        h.detail
                                            .split_once(" · ")
                                            .is_some_and(|(o, _)| o.to_lowercase() == owner)
                                            || h.path
                                                .ancestors()
                                                .skip(1)
                                                .any(|d| base(d).to_lowercase() == owner)
                                    });
                                }
                                hits.sort_by_cached_key(|h| {
                                    (
                                        !h.label.eq_ignore_ascii_case(needle),
                                        active.as_ref().is_some_and(|dir| !h.path.starts_with(dir)),
                                        h.label != query,
                                        h.label.to_lowercase(),
                                        h.path.clone(),
                                        h.line,
                                        h.col,
                                    )
                                });
                                hits.dedup_by(|a, b| {
                                    a.path == b.path && a.line == b.line && a.col == b.col
                                });
                                hits.truncate(limit);
                            } else if let Some((p, rope, at)) = arg {
                                let s = rope.to_string();
                                match mode {
                                    Outline => {
                                        hits = symbols(&p, &s)
                                            .into_iter()
                                            .filter(|h| h.label.to_lowercase().contains(&q))
                                            .collect()
                                    }
                                    Definition => {
                                        let indexes = indices()?;
                                        hits = resolve_definition(
                                            &p,
                                            &s,
                                            at,
                                            &indexes,
                                            Some(&cancelled),
                                        )?;
                                        navigation::overlay(&p, &s, at, &mut hits, &buffers);
                                        auto = hits.len() == 1 && confident(&p, &s, at, &hits[0]);
                                    }
                                    Imports | Calls => hits = related(&p, &s, at, mode == Imports),
                                    Precise | Impl | FindRefs => {
                                        hits = crate::lsp::request(
                                            active.as_deref().or(p.parent()).unwrap(),
                                            &p,
                                            &s,
                                            at,
                                            mode,
                                            &buffers,
                                            cancelled.clone(),
                                            executable.as_deref(),
                                        )?
                                    }
                                    _ => {}
                                }
                            }
                            anyhow::Ok((hits, auto))
                        })
                        .await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        if seq != s.seq {
                            return;
                        }
                        s.busy = false;
                        match result {
                            Ok((hits, auto)) => {
                                if metrics {
                                    eprintln!(
                                        "folio.query {mode:?} hits={} {:?}",
                                        hits.len(),
                                        start.elapsed()
                                    )
                                }
                                s.hits = hits;
                                s.restore_selection();
                                s.snippet(cx);
                                if auto
                                    && !(mode == Definition && s.peek)
                                    && matches!(mode, Definition | Precise | Impl)
                                    && s.hits.len() == 1
                                {
                                    s.choose(0, w, cx)
                                } else if mode == Definition {
                                    s.focus.focus(w, cx)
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
    fn restore_selection(&mut self) {
        if let Some(hit) = self.anchor.take() {
            self.selected = self
                .hits
                .iter()
                .enumerate()
                .filter(|(_, h)| h.path == hit.path)
                .min_by_key(|(_, h)| (h.line.abs_diff(hit.line), h.col.abs_diff(hit.col)))
                .map_or(0, |(i, _)| i);
            if !self.hits.is_empty() {
                self.scroll
                    .scroll_to_item(self.selected, ScrollStrategy::Top);
            }
        }
    }
    pub(super) fn choose(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.anchor = None;
        let Some(h) = self.hits.get(i).cloned() else {
            return;
        };
        let mode = self.mode;
        if matches!(mode, LocalHistory | External | AllHistory) {
            self.preview_event(i, h, false, w, cx);
            return;
        }
        if matches!(mode, SaveSet | LoadSet | DeleteSet) {
            self.mode = Explorer;
            self.cancel_query();
            if mode == SaveSet {
                if let Some(t) = self.current() {
                    self.groups.insert(
                        0,
                        disk::TabGroup {
                            name: h.label,
                            current: t.path.clone(),
                            tabs: self.tabs.iter().map(|t| t.location(cx)).collect(),
                            primary: self.primary.clone(),
                            back: self.back.clone(),
                            forward: self.forward.clone(),
                            secondary: self.secondary.clone(),
                        },
                    );
                }
            } else if mode == DeleteSet {
                self.groups.retain(|g| g.name != h.label);
            } else if let Some(g) = self.groups.iter().find(|g| g.name == h.label).cloned() {
                let mut target = None;
                let saved_pane = if g.secondary.as_ref() == Some(&g.current) {
                    g.primary.as_ref()
                } else {
                    g.secondary.as_ref()
                };
                let pane = saved_pane
                    .and_then(|p| g.tabs.iter().find(|h| h.path == *p))
                    .cloned();
                for h in g.tabs {
                    if !self.tabs.iter().any(|t| t.path == h.path) {
                        if !h.path.is_file() && !disk::draft(&h.path).is_file() {
                            continue;
                        }
                        self.tabs.push(Tab::deferred(h.clone()));
                    }
                    if target.is_none() || h.path == g.current {
                        target = Some(h);
                    }
                }
                self.secondary = None;
                if let Some(h) = target {
                    if let Some(other) = pane
                        .filter(|p| p.path != h.path && self.tabs.iter().any(|t| t.path == p.path))
                    {
                        let p = other.path.clone();
                        self.open(other, true, w, cx);
                        if self.current().is_some_and(|t| t.path == p) {
                            self.secondary = g.secondary;
                        }
                    }
                    self.open(h, true, w, cx);
                    self.back = g.back;
                    self.forward = g.forward;
                } else {
                    self.error(self.t(Msg::Empty));
                }
            }
            self.persist(cx);
            self.refocus(w, cx);
            cx.notify();
            return;
        }
        if mode == Review {
            if let (Some(edit), Some((_, state))) = (self.edits.get(i), self.preview.as_ref()) {
                state.update(cx, |e, cx| {
                    e.set_cursor_position(Position::new(edit.row as u32, 0), w, cx)
                });
                self.selected = i;
                cx.notify();
            }
            return;
        }
        if mode == CompleteWord {
            if let Some(t) = self.current().filter(|t| t.path == h.path && !t.large) {
                let editor = t.editor().clone();
                if editor.read(cx).cursor() == h.line {
                    editor.update(cx, |e, cx| {
                        e.replace_ranges([(h.col..h.line, h.label)], w, cx)
                    });
                }
            }
            self.mode = Explorer;
            self.refocus(w, cx);
            cx.notify();
            return;
        }
        if mode == Actions {
            self.mode = Explorer;
            self.run_tool(Some(h.label), false, w, cx);
            self.refocus(w, cx);
            return;
        }
        if mode == History {
            self.action(Search, w, cx);
            self.query.update(cx, |e, cx| e.set_value(h.label, w, cx));
            self.filter(w, cx);
            return;
        }
        if mode == Settings {
            self.action(SETTINGS[h.line], w, cx);
            if self.mode == Settings {
                self.filter(w, cx);
            }
            return;
        }
        if mode == Commands {
            self.mode = Explorer;
            let cmd = SHORTCUTS[h.line].0;
            self.recent_commands.retain(|m| *m != cmd);
            self.recent_commands.insert(0, cmd);
            self.action(cmd, w, cx);
            return;
        }
        if mode == Language {
            self.lang = h.line;
            gpui_kit::component::set_locale(LANGS[self.lang].0);
        } else if matches!(mode, Worktrees | Projects) {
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
                    let dir = this
                        .update(cx, |s, _| s.root())
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| h.path.clone());
                    let result = cx
                        .background_executor()
                        .spawn(async move { disk::git(&h.path, &["switch", "--", &h.label], None) })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        s.busy = false;
                        if s.mode == Search {
                            // Batches already contain contiguous hits per file. Never move
                            // the selected result when a slower worker finishes.

                            s.grouped = s.hits.clone();
                            if !s.collapsed.is_empty() {
                                let mut seen = HashSet::new();
                                s.hits.retain(|h| {
                                    !s.collapsed.contains(&h.path) || seen.insert(h.path.clone())
                                });
                            }
                        }
                        s.restore_selection();
                        if let Err(e) = result {
                            s.grouped.clear();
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
                if self.back.len() > 128 {
                    self.back.remove(0);
                }
                self.forward.clear();
            }
            let jump = !matches!(mode, Files | Changes | Favorites)
                || (mode == Files && file_location(&self.query.read(cx).value()).1.is_some());
            if mode == Search {
                self.dock_search = true;
            }
            let column = if mode == Files {
                file_location(&self.query.read(cx).value()).1.map(|x| x.1)
            } else {
                None
            };
            self.open_position(h, jump, column, w, cx);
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
        self.cancel_query();
        self.mode = Explorer;
        self.persist(cx);
        self.refocus(w, cx);
        cx.notify();
    }
    pub(super) fn refocus(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.current() {
            t.editor().update(cx, |e, cx| e.focus(w, cx))
        } else {
            self.focus.focus(w, cx)
        }
    }
    pub(super) fn refresh_tab_query(&mut self, cx: &App) {
        if self.mode == Search
            && TextQuery::parse(&self.query.read(cx).value())
                .tabs
                .is_some()
        {
            self.results_changed = true;
        }
    }
    pub(super) fn close(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs[i].saving {
            self.info = self.t(Saving).into();
            cx.notify();
            return;
        }
        if self.tabs[i].dirty {
            self.select(i, w, cx);
            if self.active == Some(i) {
                self.confirm_discard(true, w, cx);
            }
            return;
        }
        if self.secondary.as_ref() == Some(&self.tabs[i].path) {
            self.secondary = None
        }
        let tab = self.tabs.remove(i);
        if !disk::scratch(&tab.path) && tab.path.is_file() {
            self.closed.retain(|h| h.path != tab.path);
            self.closed.insert(0, tab.location(cx));
            self.closed.truncate(40);
        }
        self.refresh_tab_query(cx);
        self.batch.retain(|e| e.path != tab.path);
        if self.transient.as_ref() == Some(&tab.path) {
            self.transient = None;
        }
        self.pins.retain(|p| *p != tab.path);
        if disk::scratch(&tab.path) {
            if fs::metadata(&tab.path).is_ok_and(|m| m.len() == 0) {
                let _ = fs::remove_file(&tab.path);
            }
            self.recent.retain(|p| *p != tab.path);
        }
        if self.tabs.is_empty() {
            self.active = None;
            self.refresh_outline(cx);
            self.preview = None;
            self.focus.focus(w, cx)
        } else {
            let a = self.active.take().unwrap_or(0);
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
    // Stage bytes and sync them off the foreground thread. Only publish for
    // the original tab, with its original disk baseline still intact.
    pub(super) fn save_async(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let t = &mut self.tabs[i];
        if t.saving {
            t.resave = true;
            return;
        }
        if !t.dirty || t.conflict || t.large || disk::scratch(&t.path) {
            return;
        }
        let editor = t.editor().clone();
        let rope = editor.read(cx).text().clone();
        let path = t.path.clone();
        let expected = t.original.clone();
        let endings = t.endings.clone();
        t.saving = true;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let p = path.clone();
            let baseline = expected.clone();
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    let body = endings.encode(rope.to_string());
                    disk::prepare_save(&p, &baseline, &body).map(|tmp| (tmp, body))
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                let Some(i) = s
                    .tabs
                    .iter()
                    .position(|t| t.editor.as_ref() == Some(&editor))
                else {
                    return;
                };
                let t = &mut s.tabs[i];
                t.saving = false;
                let again = std::mem::take(&mut t.resave);
                let result = prepared.and_then(|(tmp, body)| {
                    anyhow::ensure!(
                        t.path == path && !t.conflict && t.original == expected,
                        "File changed"
                    );
                    disk::publish(&path, &expected, tmp)?;
                    t.track.change(&path, Save, Some(&body));
                    t.accept_saved(&body);
                    t.refresh_dirty(cx);
                    t.backup(cx)
                });
                match result {
                    Ok(()) => {
                        s.batch.retain(|e| e.path != path);
                        if path == home().join("keys.json") {
                            s.bindings = bindings();
                        }
                        if path == actions::prefs() {
                            match actions::Preferences::read() {
                                Ok(p) => s.update_preferences(p, cx),
                                Err(e) => s.error(e),
                            }
                        }
                        s.rescan(&path);
                        s.refresh_tab_query(cx);
                        if again {
                            s.save_async(i, w, cx);
                        }
                    }
                    Err(e) => {
                        t.conflict = !disk::unchanged(&path, &t.original);
                        s.error(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn save_current(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.active {
            let t = &mut self.tabs[i];
            if t.dirty && !t.large && !t.conflict {
                match t.write(cx) {
                    Ok(()) => {
                        self.batch.retain(|e| e.path != t.path);
                        let prefs = t.path == actions::prefs();
                        self.refresh_tab_query(cx);
                        if prefs {
                            match actions::Preferences::read() {
                                Ok(p) => self.update_preferences(p, cx),
                                Err(e) => self.error(e),
                            }
                        }
                        if let Some(r) = self.root() {
                            let _ = self.events.try_send(r);
                        }
                    }
                    Err(e) => {
                        t.conflict = !disk::unchanged(&t.path, &t.original);
                        self.error(e);
                    }
                }
            }
        }
    }
    pub(super) fn remember_search(&mut self, cx: &App) {
        let q = self.query.read(cx).value().to_string();
        if self.mode == Search && !q.is_empty() {
            self.history.retain(|s| *s != q);
            self.history.insert(0, q);
            self.history.truncate(50);
        }
    }
    pub(super) fn switch_search(&mut self, m: Msg, w: &mut Window, cx: &mut Context<Self>) {
        self.remember_search(cx);
        self.mode = m;
        self.search_options.all = m == Files || (m == Search && self.text_all);
        self.scope = self.search_scope();
        self.info.clear();
        self.query.update(cx, |e, cx| e.focus(w, cx));
        self.filter(w, cx)
    }
    pub(super) fn action(&mut self, m: Msg, w: &mut Window, cx: &mut Context<Self>) {
        self.peek = m == Peek;
        let m = if self.peek { Definition } else { m };
        if matches!(m, NextMatch | PrevMatch) {
            if !self.hits.is_empty() {
                let n = self.hits.len();
                let i = if m == NextMatch {
                    (self.selected + 1) % n
                } else {
                    (self.selected + n - 1) % n
                };
                self.scroll.scroll_to_item(i, ScrollStrategy::Top);
                self.choose(i, w, cx)
            }
            return;
        }
        if matches!(m, ReplacePanel | DockSearch) {
            if m == ReplacePanel {
                self.show_replace = !self.show_replace;
            } else {
                self.dock_search = !self.dock_search;
            }
            cx.notify();
            return;
        }
        if m == CompareCurrent {
            if let Some(h) = self
                .hits
                .get(self.selected)
                .cloned()
                .filter(|_| self.version.is_some())
            {
                self.preview_event(self.selected, h, true, w, cx);
            }
            return;
        }
        if m == ClearHistory {
            self.clear_timeline(w, cx);
            return;
        }
        if matches!(m, OpenBefore | OpenAfter | RestoreVersion | RestoreBlock) {
            self.recover_version(m, w, cx);
            return;
        }
        if matches!(self.mode, LocalHistory | AllHistory | External) && m != Save {
            self.version = None;
            self.preview = None;
        }
        if m == More {
            self.limit += 500;
            self.filter(w, cx);
            return;
        }
        if m == Review {
            self.review(w, cx);
            return;
        }
        if m == ApplyEdits {
            self.apply_edits(w, cx);
            return;
        }
        if self.mode == Review {
            self.edits.clear();
            self.preview = None;
            if m != Explorer {
                self.mode = Explorer;
            }
        }
        self.remember_search(cx);
        self.cancel_query();
        self.limit = 500;
        self.busy = false;
        self.info.clear();
        self.tree.edit = None;
        match m {
            ToggleMark => {
                if let Some(t) = self.current().filter(|t| !t.large) {
                    let mut h = t.location(cx);
                    h.detail = t
                        .editor()
                        .read(cx)
                        .text()
                        .slice_line(h.line)
                        .chars()
                        .take(160)
                        .collect::<String>()
                        .trim()
                        .to_owned();
                    if let Some(i) = self
                        .marks
                        .iter()
                        .position(|x| h.path == x.path && h.line == x.line)
                    {
                        self.marks.remove(i);
                    } else {
                        self.marks.insert(0, h);
                    }
                    self.info = format!("{} · {}", self.t(Marks), self.marks.len());
                }
            }
            Compact => {
                self.tree.compact = !self.tree.compact;
                self.rebuild();
            }
            Collapse => {
                self.expanded.clear();
                for r in &self.roots {
                    let _ = self.events.try_send(r.clone());
                }
                self.rebuild();
            }
            ImportText => {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    directories: false,
                    files: true,
                    multiple: false,
                    prompt: Some(self.t(ImportText).into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = rx.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let result = cx
                            .background_executor()
                            .spawn(
                                async move { disk::import_text(&path).map(|value| (path, value)) },
                            )
                            .await;
                        let _ = this.update_in(cx, |s, w, cx| {
                            match result {
                                Ok((path, value)) => s.open_copy(path, value, w, cx),
                                Err(e) => s.error(e),
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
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
            New => match disk::new_scratch(self.t(Scratch)) {
                Ok(p) => self.open(Hit::file(p), false, w, cx),
                Err(e) => self.error(e),
            },
            CloseOthers | CloseRight => {
                if let Some(idx) = self.active {
                    for n in (0..self.tabs.len()).rev() {
                        let t = &self.tabs[n];
                        if n != idx
                            && (m == CloseOthers || n > idx)
                            && !t.dirty
                            && !t.conflict
                            && !self.pins.contains(&t.path)
                        {
                            self.close(n, w, cx)
                        }
                    }
                }
            }
            CompareDisk => {
                if let Some(t) = self.current().filter(|t| !t.large) {
                    match disk::read(&t.path) {
                        Ok((other, false)) => {
                            let mine = t.body(cx);
                            let seq = self.seq;
                            cx.spawn_in(w, async move |this, cx| {
                                let diff = cx
                                    .background_executor()
                                    .spawn(async move {
                                        similar::TextDiff::from_lines(&other, &mine)
                                            .unified_diff()
                                            .header("disk", "editor")
                                            .to_string()
                                    })
                                    .await;
                                let _ = this.update_in(cx, |s, w, cx| {
                                    if seq != s.seq {
                                        return;
                                    }
                                    s.secondary = None;
                                    s.preview = Some((
                                        s.t(CompareDisk).into(),
                                        cx.new(|cx| {
                                            EditorState::new(w, cx)
                                                .language("diff")
                                                .default_value(diff)
                                        }),
                                    ));
                                    cx.notify()
                                });
                            })
                            .detach()
                        }
                        Ok(_) => self.error(self.t(Large)),
                        Err(e) => self.error(e),
                    }
                }
            }
            SaveBatch | UndoBatch => self.finish_batch(m == SaveBatch, w, cx),
            SaveAs => self.save_copy(false, w, cx),
            Save if self.current().is_some_and(|t| disk::scratch(&t.path)) => {
                self.save_copy(false, w, cx)
            }
            Save if self.prefs.format_on_save
                && self.current().is_some_and(|t| {
                    t.dirty && self.prefs.formatters.contains_key(language(&t.path))
                }) =>
            {
                self.run_tool(None, true, w, cx)
            }
            Save => {
                if let Some(i) = self.active {
                    self.save_async(i, w, cx)
                }
            }
            SortLines | UniqueLines | TrimLines | Uppercase | Lowercase => {
                self.transform_selection(m, w, cx)
            }
            FormatFile => self.run_tool(None, false, w, cx),
            CompleteWord => self.complete_word(w, cx),
            StageFile | UnstageFile | StageHunk | UnstageHunk => self.git_stage(m, w, cx),
            RunTest | RunFile | Rerun => {
                if let Err(err) = self.confirm_run(m, w, cx) {
                    self.error(err);
                }
            }
            NewShell => {
                if let Some(t) = self.shell.take() {
                    self.shells.push(t)
                }
                self.terminal_visible = false;
                self.action(Terminal, w, cx)
            }
            NextShell => {
                if !self.shells.is_empty() {
                    let next = self.shells.remove(0);
                    if let Some(t) = self.shell.replace(next) {
                        self.shells.push(t)
                    }
                    self.terminal_visible = false;
                    self.action(Terminal, w, cx)
                }
            }
            PinTab => {
                self.transient = None;
                if let Some(i) = self.active {
                    let p = self.tabs[i].path.clone();
                    if self.pins.contains(&p) {
                        self.pins.retain(|v| v != &p)
                    } else {
                        self.pins.push(p.clone());
                        self.reorder(&p, 0, cx)
                    }
                }
            }
            CycleTab => {
                if let Some(i) = self.recent.iter().find_map(|p| {
                    self.tabs
                        .iter()
                        .position(|t| &t.path == p && !self.current().is_some_and(|t| &t.path == p))
                }) {
                    self.select(i, w, cx)
                }
            }
            PrevPage | NextPage => {
                if let Some(i) = self.active.filter(|i| self.tabs[*i].large) {
                    let t = &self.tabs[i];
                    let next = if m == PrevPage {
                        t.offset.saturating_sub(disk::PAGE)
                    } else {
                        t.offset + t.editor().read(cx).value().len() as u64
                    };
                    if fs::metadata(&t.path).is_ok_and(|m| next < m.len()) {
                        self.load_page(i, Some(next), 0, (0, None), w, cx)
                    }
                }
            }
            Reopen => {
                while !self.closed.is_empty() {
                    let h = self.closed.remove(0);
                    if h.path.is_file() {
                        self.open(h, true, w, cx);
                        break;
                    }
                }
            }
            WrapLines | Numbers | Guides | FormatSave | Retention => {
                if let Err(e) = self.toggle_preference(m, w, cx) {
                    self.error(e);
                }
            }
            EditKeys => {
                let p = home().join("keys.json");
                if !p.exists()
                    && let Err(e) = disk::persist(&p, b"{}\n")
                {
                    self.error(e);
                    return;
                }
                self.mode = Explorer;
                self.open(Hit::file(p), false, w, cx)
            }
            Prefs => {
                let p = actions::prefs();
                if !p.exists()
                    && let Err(e) =
                        disk::persist(&p, &serde_json::to_vec_pretty(&self.prefs).unwrap())
                {
                    self.error(e);
                    return;
                }
                self.open(Hit::file(p), false, w, cx)
            }
            Discard => self.confirm_discard(false, w, cx),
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
                self.shell = self.shells.pop();
                self.terminal_visible = self.shell.is_some();
                self.refocus(w, cx);
            }
            Restore => {
                if let Some(tab) = self.current().filter(|t| !t.large && !t.conflict) {
                    let path = tab.path.clone();
                    let editor = tab.editor().clone();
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
                            if s.current()
                                .is_none_or(|t| t.editor() != &editor || t.conflict)
                            {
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
                            match terminal::Shell::start(dir, &[], w, cx) {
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
            Diff | StagedDiff | Blame => {
                if self.preview.take().is_some() {
                    cx.notify();
                    return;
                }
                if let Some(t) = self.current() {
                    let path = t.path.clone();
                    let root = path.parent().unwrap().to_owned();
                    let buffer = (m == Diff && t.dirty && !t.large).then(|| t.body(cx));
                    let seq = self.seq;
                    cx.spawn_in(w, async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                if let Some(text) = buffer {
                                    let old = disk::head_text(&path)?;
                                    return Ok(similar::TextDiff::from_lines(&old, &text)
                                        .unified_diff()
                                        .header("HEAD", base(&path))
                                        .to_string());
                                }
                                disk::git(
                                    &root,
                                    if m == StagedDiff {
                                        &["diff", "--cached", "--no-ext-diff", "--no-textconv"]
                                    } else if m == Diff {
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
                                    let value = if value.is_empty() {
                                        s.t(Msg::Empty).to_owned()
                                    } else {
                                        value
                                    };
                                    s.secondary = None;
                                    s.preview = Some((
                                        s.t(m).into(),
                                        cx.new(|cx| {
                                            EditorState::new(w, cx)
                                                .language(if matches!(m, Diff | StagedDiff) {
                                                    "diff"
                                                } else {
                                                    "text"
                                                })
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
                if matches!(m, Search | Files | Symbols | Refs) {
                    self.search_options.all = m == Files || (m == Search && self.text_all);
                    self.mode = m;
                    self.scope = self.search_scope();
                }
                if m == Changes {
                    for r in self.roots.clone() {
                        self.refresh_git(r, w, cx)
                    }
                }
                if m == Refs {
                    self.ref_target = self.current().map(|t| {
                        let e = t.editor().read(cx);
                        (
                            word(&e.text().to_string(), e.cursor()).0.to_owned(),
                            t.path.clone(),
                            if language(&t.path) == "go" && e.text().len() < 256 * 1024 {
                                reference_receiver(&e.text().to_string(), e.cursor())
                            } else {
                                None
                            },
                        )
                    });
                }
                self.mode = m;
                let seed = if m == Search {
                    self.current()
                        .filter(|t| !t.large)
                        .and_then(|t| {
                            let editor = t.editor().read(cx);
                            let range = editor.selected_range();
                            if range.is_empty() || range.len() > 1024 {
                                return None;
                            }
                            let value = editor.text().slice(range).to_string();
                            if value.contains(['\n', '\r']) {
                                return None;
                            }
                            let term = if self.search_options.regex {
                                regex::escape(&value)
                            } else {
                                value
                            };
                            Some(if term.starts_with("re:") {
                                format!("re:{}", regex::escape(&term))
                            } else if TextQuery::parse(&term).term != term {
                                format!("-- {term}")
                            } else {
                                term
                            })
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                self.query.update(cx, |e, cx| {
                    e.set_value(seed, w, cx);
                    if filterable(m) {
                        e.focus(w, cx)
                    }
                });
                self.filter(w, cx)
            }
        }
        if !matches!(m, Files | Symbols | Search | Refs) {
            self.persist(cx);
        }
        cx.notify();
    }
    pub(super) fn composing(&self, w: &Window, cx: &App) -> bool {
        [&self.query, &self.pattern, &self.replacement]
            .iter()
            .any(|e| e.read(cx).is_composing() && e.read(cx).focus_handle(cx).is_focused(w))
            || self
                .current()
                .and_then(|t| t.editor.as_ref())
                .is_some_and(|e| e.read(cx).is_composing())
    }
    pub(super) fn handle(&mut self, k: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        if self.composing(w, cx) {
            return;
        }
        let key = k.key.as_str();
        let mods = k.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if key == "f12" && mods.alt && !self.bindings.iter().any(|b| b.0 == Peek) {
            self.action(Peek, w, cx)
        } else if key == "f3" && matches!(self.mode, Search | Refs) {
            self.action(if mods.shift { PrevMatch } else { NextMatch }, w, cx)
        } else if matches!(self.mode, CompleteWord | Definition) && matches!(key, "enter" | "tab") {
            self.choose(self.selected, w, cx)
        } else if mods.control && key == "tab" {
            self.action(CycleTab, w, cx)
        } else if mods.control && key == "space" {
            self.action(CompleteWord, w, cx)
        } else if self.tree.edit.is_some() && key == "escape" {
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
            if matches!(self.mode, Review | LocalHistory | AllHistory | External) {
                self.version = None;
                self.preview = None;
                self.edits.clear();
            }
            self.remember_search(cx);
            self.cancel_query();
            self.mode = Explorer;
            self.refocus(w, cx);
            cx.notify()
        } else if self.mode != Explorer
            && (matches!(self.mode, CompleteWord | Definition)
                || self.query.read(cx).focus_handle(cx).is_focused(w)
                || (self.mode == Search && self.pattern.read(cx).focus_handle(cx).is_focused(w)))
            && matches!(key, "up" | "down")
        {
            self.selected = if key == "up" {
                self.selected.saturating_sub(1)
            } else {
                (self.selected + 1).min(self.hits.len().saturating_sub(1))
            };
            self.snippet(cx);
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
        Search
            | Files
            | Symbols
            | Outline
            | Commands
            | Changes
            | Favorites
            | LocalHistory
            | EditTrail
            | JumpTrail
            | Marks
            | SaveSet
            | LoadSet
            | DeleteSet
            | External
            | AllHistory
            | Recent
            | Projects
            | Actions
            | History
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

#[derive(Default)]
pub(super) struct TextQuery<'a> {
    pub term: &'a str,
    pub area: Option<&'a str>,
    pub tabs: Option<bool>, // true limits matches to dirty tabs
    ext: Option<&'a str>,
    path: Option<&'a str>,
    repo: Option<&'a str>,
}
impl<'a> TextQuery<'a> {
    pub fn parse(mut raw: &'a str) -> Self {
        let mut q = Self::default();
        while let Some((token, tail)) = raw.split_once(' ') {
            if token == "--" {
                raw = tail;
                break;
            }
            let Some((k, v)) = token.split_once(':').filter(|(_, v)| !v.is_empty()) else {
                break;
            };
            match k {
                "ext" => q.ext = Some(v),
                "path" => q.path = Some(v),
                "repo" => q.repo = Some(v),
                "scope" if matches!(v, "open" | "dirty") => {
                    q.tabs = Some(v == "dirty");
                    q.area = None;
                }
                "scope" if matches!(v, "changed" | "dir" | "checkout" | "module" | "all") => {
                    q.area = Some(v);
                    q.tabs = None;
                }
                _ => break,
            }
            raw = tail.trim_start();
        }
        q.term = raw;
        q
    }
    fn matches(&self, p: &Path, roots: &[PathBuf]) -> bool {
        if let Some(list) = self.ext
            && !p.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                list.split(',')
                    .any(|ext| s.eq_ignore_ascii_case(ext.trim_start_matches('.')))
            })
        {
            return false;
        }
        if let Some(fragment) = self.path
            && !relative_path(p, roots)
                .replace('\\', "/")
                .contains(fragment)
        {
            return false;
        }
        if let Some(repo) = self.repo
            && !p
                .ancestors()
                .skip(1)
                .any(|dir| base(dir) == repo && dir.join(".git").exists())
        {
            return false;
        }
        true
    }
}

#[core::prelude::v1::test]
fn text_filter_syntax() {
    let raw = "scope:dirty path:pkg/ ext:go,py re:Name A";
    let q = TextQuery::parse(raw);
    assert_eq!(q.term, "re:Name A");
    assert_eq!(q.tabs, Some(true));
    assert!(q.matches(Path::new("src/pkg/a.go"), &[]));
    assert!(!q.matches(Path::new("src/pkg/a.rs"), &[]));
    assert!(!q.matches(Path::new("src/pkg2/a.go"), &[]));
    assert_eq!(TextQuery::parse("-- path:x y").term, "path:x y");
    assert_eq!(TextQuery::parse("http://foo bar").term, "http://foo bar");
}
