use super::*;
pub(super) struct Edit {
    path: PathBuf,
    before: String,
    after: String,
    pub(super) row: usize,
}
fn replace(body: &str, re: &regex::Regex, value: &str) -> anyhow::Result<String> {
    // Text search is line-based. Preserve original line boundaries.
    let mut result = String::new();
    for row in body.split_inclusive('\n') {
        let text = row.trim_end_matches(['\r', '\n']);
        let mut from = 0;
        for m in re.find_iter(text) {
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
    Ok(result)
}
impl Workspace {
    pub(super) fn review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.mode != Search || self.hits.is_empty() {
            return;
        }
        if self.grouped.len().max(self.hits.len()) >= self.limit {
            self.error(self.t(More));
            cx.notify();
            return;
        }
        let Ok(re) = self
            .search_options
            .pattern(&self.query.read(cx).value(), false)
        else {
            return;
        };
        let value = self.replacement.read(cx).value().to_string();
        let paths = self
            .grouped
            .iter()
            .map(|h| h.path.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let open = self
            .tabs
            .iter()
            .filter(|t| paths.contains(&t.path) && t.editor.is_some())
            .map(|t| (t.path.clone(), t.editor().read(cx).value().to_string()))
            .collect::<HashMap<_, _>>();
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
                        let new = replace(&old, &re, &value)?;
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
        let edits = std::mem::take(&mut self.edits);
        self.preview = None;
        let mut targets = vec![];
        // Validate the entire preview before changing any buffer.
        for edit in &edits {
            self.open(Hit::file(edit.path.clone()), false, w, cx);
            let Some(t) = self.current().filter(|t| {
                t.path == edit.path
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
        for (e, edit) in targets.into_iter().zip(edits) {
            e.update(cx, |e, cx| {
                e.replace_ranges([(0..e.value().len(), edit.after)], w, cx)
            });
            if let Some(t) = self.tabs.iter_mut().find(|t| t.editor.as_ref() == Some(&e)) {
                t.dirty = true;
                if let Err(err) = t.backup(cx) {
                    self.error(err)
                }
            }
        }
        self.persist(cx);
        cx.notify()
    }
    pub(super) fn snippet(&mut self, cx: &mut Context<Self>) {
        self.snippet.clear();
        if !matches!(self.mode, Symbols | Definition | Files) {
            return;
        }
        let Some(hit) = self.hits.get(self.selected).cloned() else {
            return;
        };
        let seq = self.seq;
        let selected = self.selected;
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
                    } else if fs::metadata(&hit.path).is_ok_and(|m| m.len() < 4 * 1024 * 1024) {
                        fs::read_to_string(&hit.path).unwrap_or_default()
                    } else {
                        return String::new();
                    };
                    body.lines()
                        .enumerate()
                        .skip(hit.line.saturating_sub(2))
                        .take(5)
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
        replace("a\r\na", &regex::Regex::new("^a").unwrap(), "$1").unwrap(),
        "$1\r\n$1"
    );
}
