use super::*;
pub(super) struct Edit {
    pub(super) path: PathBuf,
    pub(super) enabled: bool,
    before: String,
    after: String,
    pub(super) row: usize,
}
fn replace(
    body: &str,
    re: &regex::Regex,
    value: &str,
    mut positions: HashMap<(usize, usize), bool>,
) -> anyhow::Result<String> {
    // Text search is line-based. Preserve original line boundaries.
    let mut result = String::new();
    for (line, row) in body.split_inclusive('\n').enumerate() {
        let text = row.trim_end_matches(['\r', '\n']);
        let mut from = 0;
        for m in re.find_iter(text) {
            match positions.remove(&(line, m.start())) {
                Some(true) => {}
                Some(false) => continue,
                None => anyhow::bail!("Matches changed. Search again."),
            }
            anyhow::ensure!(
                result.len() + m.start() - from + value.len() <= 16 * 1024 * 1024,
                "Replacement exceeds 16 MiB"
            );
            result.push_str(&text[from..m.start()]);
            result.push_str(value);
            from = m.end();
        }
        result.push_str(&text[from..]);
        result.push_str(&row[text.len()..]);
    }
    anyhow::ensure!(
        result.len() <= 16 * 1024 * 1024,
        "Replacement exceeds 16 MiB"
    );
    anyhow::ensure!(positions.is_empty(), "Matches changed. Search again.");
    Ok(result)
}
impl Workspace {
    pub(super) fn show_interrupted(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let title = self.t(InterruptedBatch);
        let legend = self.t(BatchStates);
        cx.spawn_in(w, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async { disk::interrupted_report() })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                match report {
                    Ok(body) => {
                        s.secondary = None;
                        s.preview = Some((
                            title.into(),
                            cx.new(|cx| {
                                EditorState::new(w, cx).default_value(format!("{legend}\n\n{body}"))
                            }),
                        ));
                    }
                    Err(e) => s.error(e),
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.mode != Search || self.hits.is_empty() {
            return;
        }
        if self.grouped.len().max(self.hits.len()) >= self.limit {
            self.error(self.t(More));
            cx.notify();
            return;
        }
        let query = self.query.read(cx).value();
        let filter = commands::TextQuery::parse(&query);
        let Ok(re) = self.search_options.pattern(filter.term, false) else {
            return;
        };
        let value = self.replacement.read(cx).value().to_string();
        let paths = self
            .grouped
            .iter()
            .filter(|h| {
                if let Some(dirty) = filter.tabs {
                    return self
                        .tabs
                        .iter()
                        .any(|t| t.path == h.path && (!dirty || t.dirty));
                }
                self.demand
                    .as_ref()
                    .is_some_and(|d| d.paths.iter().any(|v| v.binary_search(&h.path).is_ok()))
            })
            .map(|h| h.path.clone())
            .collect::<std::collections::BTreeSet<_>>();
        if paths.is_empty() {
            self.error(self.t(Msg::Empty));
            cx.notify();
            return;
        }
        let open = self
            .tabs
            .iter()
            .filter(|t| paths.contains(&t.path) && t.dirty)
            .filter_map(|t| Some((t.path.clone(), t.snapshot(cx)?)))
            .collect::<HashMap<_, _>>();
        let mut positions: HashMap<PathBuf, HashMap<(usize, usize), bool>> = HashMap::new();
        for h in &self.grouped {
            positions.entry(h.path.clone()).or_default().insert(
                (h.line, h.col),
                !self.skipped.contains(&(h.path.clone(), h.line, h.col)),
            );
        }
        self.remember_search(cx);
        self.cancel_query();
        let seq = self.seq;
        self.busy = true;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let changes = cx
                .background_executor()
                .spawn(async move {
                    let mut edits = vec![];
                    let mut diff = String::new();
                    let mut total = 0;
                    let mut row = 0;
                    for path in paths {
                        anyhow::ensure!(
                            fs::metadata(&path)?.len() <= 16 * 1024 * 1024,
                            "{} > 16 MiB",
                            path.display()
                        );
                        let old = if let Some(s) = open.get(&path) {
                            s.clone()
                        } else {
                            fs::read_to_string(&path)?.replace("\r\n", "\n")
                        };
                        let new = replace(
                            &old,
                            &re,
                            &value,
                            positions.remove(&path).unwrap_or_default(),
                        )?;
                        if old == new {
                            continue;
                        }
                        total += old.len() + new.len();
                        anyhow::ensure!(
                            total <= 64 * 1024 * 1024,
                            "Replacement preview exceeds 64 MiB"
                        );
                        let file = path.display().to_string();
                        let start = diff.len();
                        diff.push_str(
                            &similar::TextDiff::from_lines(&old, &new)
                                .unified_diff()
                                .context_radius(2)
                                .header(&file, &file)
                                .to_string(),
                        );
                        edits.push(Edit {
                            enabled: true,
                            path,
                            before: disk::hash(&old),
                            after: new,
                            row,
                        });
                        row += diff[start..].lines().count();
                    }
                    anyhow::Ok((edits, diff))
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if seq != s.seq {
                    return;
                }
                s.busy = false;
                match changes {
                    Ok((edits, diff)) if !edits.is_empty() => {
                        s.edits = edits;
                        s.secondary = None;
                        s.mode = Review;
                        s.preview = Some((
                            format!("{} · {}", s.t(Review), s.edits.len()),
                            cx.new(|cx| {
                                EditorState::new(w, cx)
                                    .language("diff")
                                    .default_value(diff)
                                    .soft_wrap(false)
                            }),
                        ));
                        s.hits = s.edits.iter().map(|e| Hit::file(e.path.clone())).collect();
                        s.selected = 0;
                    }
                    Ok(_) => s.info = s.t(Msg::Empty).into(),
                    Err(e) => s.error(e),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn apply_edits(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Review || self.edits.is_empty() {
            return;
        }
        if !self.edits.iter().any(|e| e.enabled) {
            return;
        }
        self.check_disk(w, cx);
        let edits = std::mem::take(&mut self.edits)
            .into_iter()
            .filter(|e| e.enabled)
            .collect::<Vec<_>>();
        self.preview = None;
        let mut targets = vec![];
        // Validate the entire preview before changing any buffer.
        for edit in &edits {
            self.open(Hit::file(edit.path.clone()), false, w, cx);
            let Some(t) = self.current().filter(|t| {
                t.path == edit.path
                    && !t.saving
                    && !t.conflict
                    && !t.large
                    && disk::hash(&t.editor().read(cx).value()) == edit.before
            }) else {
                self.mode = Explorer;
                self.error(self.t(Conflict));
                cx.notify();
                return;
            };
            targets.push(t.editor().clone());
        }
        self.mode = Explorer;
        self.batch.clear();
        for (e, mut edit) in targets.into_iter().zip(edits) {
            let before = e.read(cx).value().to_string();
            if let Some(t) = self
                .tabs
                .iter()
                .find(|t| t.editor.as_ref() == Some(&e) && t.dirty)
            {
                t.track.checkpoint(&t.path, ApplyEdits, &t.body(cx));
            }
            edit.before = disk::hash(&edit.after);
            let replacement = std::mem::replace(&mut edit.after, before);
            self.batch.push(edit);
            e.update(cx, |e, cx| {
                e.replace_ranges([(0..e.value().len(), replacement)], w, cx)
            });
            if let Some(t) = self.tabs.iter_mut().find(|t| t.editor.as_ref() == Some(&e)) {
                t.refresh_dirty(cx);
                if let Err(err) = t.backup(cx) {
                    self.error(err)
                }
            }
        }
        self.persist(cx);
        cx.notify()
    }
    // One undo group per review. Refuse the whole operation after a manual edit.
    pub(super) fn finish_batch(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.check_disk(w, cx);
        let mut indices = vec![];
        for e in &self.batch {
            let Some(i) = self.tabs.iter().position(|t| {
                t.path == e.path
                    && t.dirty
                    && !t.saving
                    && !t.conflict
                    && t.editor.is_some()
                    && disk::hash(&t.editor().read(cx).value()) == e.before
                    && (!save || (!disk::scratch(&t.path) && disk::unchanged(&t.path, &t.original)))
            }) else {
                self.error(format!("{} · {}", self.t(Unsaved), e.path.display()));
                cx.notify();
                return;
            };
            indices.push(i);
        }
        if !save {
            for (i, e) in indices.into_iter().zip(std::mem::take(&mut self.batch)) {
                let tab = &mut self.tabs[i];
                tab.editor().update(cx, |state, cx| {
                    state.replace_ranges([(0..state.value().len(), e.after)], w, cx)
                });
                tab.refresh_dirty(cx);
                if let Err(err) = tab.backup(cx) {
                    self.error(err)
                }
            }
            self.persist(cx);
            cx.notify();
            return;
        }
        let mut inputs = Vec::new();
        let mut editors = Vec::new();
        for i in indices {
            let t = &mut self.tabs[i];
            t.saving = true;
            editors.push(t.editor().clone());
            inputs.push((
                t.path.clone(),
                t.original.clone(),
                t.endings.clone(),
                t.editor().read(cx).text().clone(),
            ));
        }
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let stage = cx
                .background_executor()
                .spawn(async move {
                    inputs
                        .into_iter()
                        .map(|(p, h, e, r)| disk::BatchFile::prepare(p, h, e.encode(r.to_string())))
                        .collect::<anyhow::Result<Vec<_>>>()
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                let mut indices = Vec::new();
                for editor in &editors {
                    if let Some(i) = s
                        .tabs
                        .iter()
                        .position(|t| t.editor.as_ref() == Some(editor))
                    {
                        s.tabs[i].saving = false;
                        s.tabs[i].resave = false;
                        indices.push(i);
                    }
                }
                let result = stage.and_then(|files| {
                    anyhow::ensure!(
                        indices.len() == editors.len()
                            && indices.len() == s.batch.len()
                            && indices.iter().zip(&s.batch).all(|(&i, e)| {
                                let t = &s.tabs[i];
                                !t.conflict
                                    && t.path == e.path
                                    && disk::hash(&t.editor().read(cx).value()) == e.before
                            }),
                        "Batch changed"
                    );
                    disk::publish_batch(files)
                });
                match result {
                    Ok(bodies) => {
                        for (i, body) in indices.into_iter().zip(bodies) {
                            let tab = &mut s.tabs[i];
                            tab.track.change(&tab.path, SaveBatch, Some(&body));
                            s.tabs[i].accept_saved(&body);
                            s.rescan(&s.tabs[i].path);
                        }
                        s.batch.clear();
                    }
                    Err(e) => {
                        s.check_disk(w, cx);
                        if disk::batch_receipt().is_file() {
                            s.show_interrupted(w, cx);
                        }
                        s.error(e);
                    }
                }
                s.persist(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn snippet(&mut self, cx: &mut Context<Self>) {
        self.snippet.clear();
        if !matches!(
            self.mode,
            Symbols | Definition | Files | Marks | JumpTrail | EditTrail
        ) {
            return;
        }
        let Some(hit) = self.hits.get(self.selected).cloned() else {
            return;
        };
        let seq = self.seq;
        let selected = self.selected;
        let peek = self.peek && self.mode == Definition;
        let body = self
            .tabs
            .iter()
            .find(|t| t.path == hit.path && t.editor.is_some())
            .map(|t| t.editor().read(cx).text().clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(55))
                .await;
            if !this
                .update(cx, |s, _| s.seq == seq && s.selected == selected)
                .unwrap_or(false)
            {
                return;
            }
            let snippet = cx
                .background_executor()
                .spawn(async move {
                    let body = if let Some(v) = body {
                        v.to_string()
                    } else if let Ok(Some(d)) = disk::recovered(&hit.path) {
                        d.body
                    } else if fs::metadata(&hit.path).is_ok_and(|m| m.len() < 4 * 1024 * 1024) {
                        fs::read_to_string(&hit.path).unwrap_or_default()
                    } else {
                        return String::new();
                    };
                    body.lines()
                        .enumerate()
                        .skip(hit.line.saturating_sub(2))
                        .take(if peek { 13 } else { 5 })
                        .map(|(i, line)| {
                            format!(
                                "{} {:>5}   {}",
                                if i == hit.line { "›" } else { " " },
                                i + 1,
                                line.chars().take(110).collect::<String>()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.seq == seq && s.selected == selected {
                    s.snippet = snippet;
                    cx.notify()
                }
            });
        })
        .detach()
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn preserves_line_endings_and_literal_dollars() {
    assert_eq!(
        replace(
            "a\r\na",
            &regex::Regex::new("^a").unwrap(),
            "$1",
            HashMap::from([((0, 0), true), ((1, 0), true)])
        )
        .unwrap(),
        "$1\r\n$1"
    );
}

#[core::prelude::v1::test]
fn select_second_only() {
    let re = regex::Regex::new("abc").unwrap();
    let selected = HashMap::from([((0, 4), false), ((0, 8), true), ((0, 12), false)]);
    assert_eq!(
        replace("中 abc abc abc\r\n", &re, "Z", selected.clone()).unwrap(),
        "中 abc Z abc\r\n"
    );
    assert!(replace("abc", &re, "Z", selected).is_err());
}
