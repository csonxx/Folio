use super::*;

impl Workspace {
    pub(super) fn touch(&mut self, i: usize, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tabs[i].parked) {
            let lang = language(&self.tabs[i].path);
            self.tabs[i]
                .editor()
                .update(cx, |e, cx| e.set_highlighter(lang, cx));
        }
        let path = self.tabs[i].path.clone();
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(128);
        // Only evict clean buffers. Keep both panes and pinned tabs live.
        let mut loaded = self
            .tabs
            .iter()
            .filter(|t| t.editor.is_some() && !t.parked)
            .count();
        if self.mode == Review || loaded <= self.prefs.live_tabs.clamp(2, 128) {
            return;
        }
        let mut cold = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(n, t)| {
                *n != i
                    && t.editor.is_some()
                    && !t.dirty
                    && !t.saving
                    && !t.parked
                    && !(self.secondary.is_some() && self.primary.as_ref() == Some(&t.path))
                    && !t.conflict
                    && self.secondary.as_ref() != Some(&t.path)
                    && !self.pins.contains(&t.path)
            })
            .map(|(n, t)| {
                (
                    self.recent
                        .iter()
                        .position(|p| p == &t.path)
                        .unwrap_or(usize::MAX),
                    n,
                )
            })
            .collect::<Vec<_>>();
        cold.sort_unstable();
        for (_, n) in cold.into_iter().rev() {
            if loaded <= self.prefs.live_tabs.clamp(2, 128) {
                break;
            }
            let t = &mut self.tabs[n];
            if t.edited {
                // GPUI owns undo groups. Drop only the reconstructible language cache.
                if t.editor().read(cx).text().len() > 2 * 1024 * 1024 || language(&t.path) == "text"
                {
                    continue;
                }
                t.editor().update(cx, |e, cx| e.set_highlighter("text", cx));
                t.parked = true;
            } else {
                *t = Tab::deferred(t.location(cx));
            }
            loaded -= 1;
        }
    }
    pub(super) fn confirm_discard(&mut self, close: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current() else { return };
        let editor = tab.editor().clone();
        let path = tab.path.clone();
        let hash = disk::hash(&tab.body(cx));
        let mut buttons = vec![
            self.t(Cancel),
            self.t(if close { DiscardClose } else { Discard }),
        ];
        if close {
            buttons.push(self.t(Save));
        }
        let rx = w.prompt(
            PromptLevel::Warning,
            self.t(if close { Unsaved } else { Discard }),
            Some(&if disk::scratch(&path) {
                base(&path).into()
            } else {
                path.display().to_string()
            }),
            &buttons,
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let Ok(choice) = rx.await else { return };
            let _ = this.update_in(cx, |s, w, cx| {
                let Some(i) = s.active else { return };
                if s.tabs[i].editor() != &editor || disk::hash(&s.tabs[i].body(cx)) != hash {
                    return;
                }
                if choice == 1 {
                    s.discard(i, close, w, cx)
                }
                if choice == 2 {
                    if disk::scratch(&path) || s.tabs[i].conflict {
                        s.save_copy(true, w, cx)
                    } else {
                        s.save_current(w, cx);
                        if !s.tabs[i].dirty {
                            s.close(i, w, cx)
                        }
                    }
                }
            });
        })
        .detach()
    }
    pub(super) fn discard(
        &mut self,
        i: usize,
        close: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let h = self.tabs[i].location(cx);
        if !close && let Err(e) = disk::read(&h.path) {
            self.error(e);
            return;
        }
        if let Err(e) = fs::remove_file(disk::draft(&h.path))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.error(e);
            return;
        }
        self.tabs[i].dirty = false;
        if close {
            self.close(i, w, cx)
        } else {
            self.tabs[i] = Tab::deferred(h);
            self.active = None;
            self.select(i, w, cx);
        }
        cx.notify()
    }
    pub(super) fn save_copy(&mut self, close: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.current() else { return };
        let src = t.path.clone();
        let scratch = disk::scratch(&src);
        let editor = t.editor().clone();
        let Some(dir) = self
            .root()
            .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().to_owned()))
            .or_else(|| src.parent().map(PathBuf::from))
        else {
            return;
        };
        let body = (!t.large).then(|| t.body(cx));
        let hash = body.as_deref().map(disk::hash);
        let rx = cx.prompt_for_new_path(&dir, None);
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(dst))) = rx.await else { return };
            let a = src.clone();
            let b = dst.clone();
            let result = cx
                .background_executor()
                .spawn(async move { disk::save_copy(&a, &b, body.as_deref()) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if let Err(e) = result {
                    s.error(e);
                    cx.notify();
                    return;
                }
                if (scratch || close)
                    && let Some(i) = s
                        .tabs
                        .iter()
                        .position(|t| t.editor.as_ref() == Some(&editor))
                    && hash
                        .as_ref()
                        .is_some_and(|h| *h == disk::hash(&s.tabs[i].body(cx)))
                {
                    s.discard(i, true, w, cx);
                }
                if !close {
                    s.open(Hit::file(dst), false, w, cx);
                }
                s.persist(cx);
                cx.notify();
            });
        })
        .detach()
    }
    pub(super) fn load_page(
        &mut self,
        i: usize,
        at: Option<u64>,
        line: usize,
        col: (usize, Option<usize>),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = &self.tabs[i];
        let p = tab.path.clone();
        let editor = tab.editor().clone();
        self.page_seq += 1;
        let seq = self.page_seq;
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let target = match at {
                        Some(a) => a,
                        None => match col.1 {
                            Some(chars) => disk::char_offset(&p, line, chars)?,
                            None => disk::offset(&p, line, col.0)?,
                        },
                    };
                    let (start, body) = disk::page(
                        &p,
                        if at.is_none() {
                            target.saturating_sub(16384)
                        } else {
                            target
                        },
                    )?;
                    let pos = body.floor_char_boundary(
                        (target.saturating_sub(start) as usize).min(body.len()),
                    );
                    let before = &body[..pos];
                    let row = before.bytes().filter(|b| *b == b'\n').count();
                    let column = before.rsplit('\n').next().unwrap_or("").chars().count();
                    anyhow::Ok((start, body, Position::new(row as u32, column as u32)))
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if seq != s.page_seq
                    || s.tabs.get(i).and_then(|t| t.editor.as_ref()) != Some(&editor)
                    || !s.tabs[i].large
                {
                    return;
                }
                match result {
                    Ok((offset, body, pos)) => {
                        s.tabs[i].offset = offset;
                        editor.update(cx, |e, cx| {
                            e.set_value(body, w, cx);
                            e.set_cursor_position(pos, w, cx)
                        });
                    }
                    Err(e) => s.error(e),
                }
                cx.notify()
            });
        })
        .detach()
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub history_days: u32,
    pub history_mib: u32,
    pub history_exclude: Vec<String>,
    pub wrap: bool,
    pub indent_guides: bool,
    pub line_numbers: bool,
    pub live_tabs: usize,
    pub format_on_save: bool,
    pub tools: std::collections::BTreeMap<String, Vec<String>>,
    pub language_servers: HashMap<String, PathBuf>,
    pub formatters: HashMap<String, Vec<String>>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            history_days: 14,
            history_mib: 64,
            history_exclude: vec![],
            wrap: false,
            indent_guides: true,
            line_numbers: true,
            live_tabs: 16,
            format_on_save: false,
            tools: Default::default(),
            language_servers: Default::default(),
            formatters: HashMap::from([
                ("go".into(), vec!["gofmt".into()]),
                (
                    "rust".into(),
                    vec!["rustfmt".into(), "--edition".into(), "2024".into()],
                ),
                (
                    "python".into(),
                    vec!["ruff".into(), "format".into(), "-".into()],
                ),
                (
                    "dart".into(),
                    vec!["dart".into(), "format".into(), "-".into()],
                ),
            ]),
        }
    }
}
pub(super) fn prefs() -> PathBuf {
    home().join("preferences.json")
}
impl Preferences {
    pub fn read() -> anyhow::Result<Self> {
        if !prefs().exists() {
            return Ok(Self::default());
        }
        Ok(serde_json::from_slice(&fs::read(prefs())?)?)
    }
}
// Only explicit user-profile commands run. Workspace files cannot register commands.
fn pipe(cmd: &[String], path: &Path, body: &str) -> anyhow::Result<String> {
    use std::{
        io::{Read, Write},
        process::Command,
    };
    let (program, args) = cmd
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("Empty command"))?;
    let mut input = tempfile::tempfile()?;
    input.write_all(body.as_bytes())?;
    use std::io::Seek;
    input.rewind()?;
    let mut out = tempfile::tempfile()?;
    let mut err = tempfile::tempfile()?;
    let mut proc = Command::new(program)
        .args(args)
        .env("FOLIO_FILE", path)
        .current_dir(path.parent().unwrap())
        .stdin(input)
        .stdout(out.try_clone()?)
        .stderr(err.try_clone()?)
        .spawn()?;
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(s) = proc.try_wait()? {
            break s;
        }
        if start.elapsed() > Duration::from_secs(15) {
            let _ = proc.kill();
            let _ = proc.wait();
            anyhow::bail!("{} timed out", program)
        }
        std::thread::sleep(Duration::from_millis(15))
    };
    let mut text = String::new();
    if !status.success() {
        err.rewind()?;
        err.take(2048).read_to_string(&mut text)?;
        anyhow::bail!("{program} {status} {text}")
    }
    anyhow::ensure!(
        out.metadata()?.len() <= 16 * 1024 * 1024,
        "Output exceeds 16 MiB"
    );
    out.rewind()?;
    out.read_to_string(&mut text)?;
    Ok(text)
}
impl Workspace {
    pub(super) fn run_tool(
        &mut self,
        tool: Option<String>,
        save: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.current().filter(|t| !t.large && !t.conflict) else {
            return;
        };
        let path = tab.path.clone();
        let editor = tab.editor().clone();
        let before = editor.read(cx).value().to_string();
        let args = match &tool {
            Some(name) => self.prefs.tools.get(name),
            None => self.prefs.formatters.get(language(&path)),
        }
        .cloned();
        let hash = disk::hash(&before);
        cx.spawn_in(w, async move |this, cx| {
            let json = tool.is_none() && path.extension().is_some_and(|e| e == "json");
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(cmd) = args {
                        pipe(&cmd, &path, &before)
                    } else if json {
                        Ok(serde_json::to_string_pretty(
                            &serde_json::from_str::<serde_json::Value>(&before)?,
                        )? + "\n")
                    } else {
                        anyhow::bail!("No formatter for {}", language(&path))
                    }
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if !s
                    .current()
                    .is_some_and(|t| t.editor() == &editor && !t.conflict && !t.large)
                {
                    return;
                }
                let current = editor.read(cx).value();
                if disk::hash(&current) != hash {
                    s.error(s.t(Unsaved));
                    cx.notify();
                    return;
                }
                match result {
                    Ok(out) => {
                        if let Some(title) = tool {
                            s.secondary = None;
                            s.preview = Some((
                                title,
                                cx.new(|cx| {
                                    EditorState::new(w, cx).language("text").default_value(out)
                                }),
                            ));
                        } else if out.trim().is_empty() && !current.trim().is_empty() {
                            s.error("Empty formatter output")
                        } else {
                            if *current != out {
                                if let Some(t) = s.current() {
                                    t.track.checkpoint(&t.path, FormatFile, &t.body(cx));
                                }
                                editor.update(cx, |e, cx| {
                                    let pos = e.cursor_position();
                                    e.replace_ranges([(0..current.len(), out)], w, cx);
                                    e.set_cursor_position(pos, w, cx)
                                });
                            }
                            if save {
                                let owner = cx.weak_entity();
                                w.defer(cx, move |w, cx| {
                                    let _ = owner.update(cx, |s, cx| {
                                        if s.current().is_some_and(|t| t.editor() == &editor) {
                                            if let Some(i) = s.active {
                                                s.save_async(i, w, cx);
                                            }
                                            cx.notify()
                                        }
                                    });
                                });
                            }
                        }
                    }
                    Err(e) => s.error(e),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn complete_word(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.current().filter(|t| !t.large) else {
            return;
        };
        let path = t.path.clone();
        let e = t.editor().clone();
        let at = e.read(cx).cursor();
        let text = e.read(cx).value();
        let (_, start) = word(&text, at);
        let prefix = &text[start..at];
        if prefix.is_empty() {
            return;
        }
        let mut candidates: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| {
                tab.editor.is_some() && !tab.large && language(&tab.path) == language(&path)
            })
            .collect();
        candidates.sort_by_key(|tab| {
            (
                tab.path != path,
                tab.path.parent() != path.parent(),
                self.recent
                    .iter()
                    .position(|p| *p == tab.path)
                    .unwrap_or(usize::MAX),
            )
        });
        let mut budget = 2 * 1024 * 1024;
        let mut scores = HashMap::new();
        for (rank, tab) in candidates.iter().enumerate() {
            let input = tab.editor().read(cx);
            if input.text().len() > budget {
                continue;
            }
            budget -= input.text().len();
            let body = input.value();
            for w in body.split(|c: char| !c.is_alphanumeric() && c != '_') {
                if w.len() > prefix.len() && w.starts_with(prefix) && w.len() < 150 {
                    let offset = w.as_ptr() as usize - body.as_ptr() as usize;
                    let score = (
                        rank,
                        rank == 0 && offset > start,
                        if rank == 0 {
                            start.abs_diff(offset)
                        } else {
                            offset
                        },
                    );
                    scores
                        .entry(w.to_string())
                        .and_modify(|v| *v = score.min(*v))
                        .or_insert(score);
                }
            }
        }
        let mut words: Vec<_> = scores.into_iter().map(|(w, v)| (v, w)).collect();
        words.sort_unstable();
        self.cancel_query();
        self.mode = CompleteWord;
        self.sidebar = true;
        self.hits = words
            .into_iter()
            .map(|(_, w)| w)
            .take(100)
            .map(|label| Hit {
                label,
                path: path.clone(),
                col: start,
                line: at,
                ..Default::default()
            })
            .collect();
        self.selected = 0;
        self.focus.focus(w, cx);
        cx.notify()
    }
    pub(super) fn toggle_preference(
        &mut self,
        cmd: Msg,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let p = prefs();
        anyhow::ensure!(!disk::draft(&p).exists(), "{}", self.t(Unsaved));
        anyhow::ensure!(
            !self
                .tabs
                .iter()
                .any(|t| t.path == p && (t.dirty || t.saving || t.conflict)),
            "{}",
            self.t(Unsaved)
        );
        let (name, value) = match cmd {
            Retention => (
                "history_days",
                serde_json::json!(match self.prefs.history_days {
                    0 => 7,
                    7 => 14,
                    14 => 30,
                    _ => 0,
                }),
            ),
            WrapLines => ("wrap", (!self.prefs.wrap).into()),
            Numbers => ("line_numbers", (!self.prefs.line_numbers).into()),
            Guides => ("indent_guides", (!self.prefs.indent_guides).into()),
            FormatSave => ("format_on_save", (!self.prefs.format_on_save).into()),
            _ => return Ok(()),
        };
        let old = if p.exists() {
            Some(fs::read_to_string(&p)?)
        } else {
            None
        };
        let mut data = if let Some(body) = &old {
            serde_json::from_str::<serde_json::Value>(body)?
        } else {
            serde_json::to_value(&self.prefs)?
        };
        anyhow::ensure!(data.is_object(), "Invalid preferences");
        data[name] = value;
        let body = serde_json::to_string_pretty(&data)?;
        let parsed = serde_json::from_value(data)?;
        if let Some(old) = old {
            disk::save(&p, &disk::hash(&old), &body)?;
        } else {
            disk::prepare_profile(&p, body.as_bytes())?.persist_noclobber(&p)?;
        }
        self.update_preferences(parsed, cx);
        for tab in &self.tabs {
            if let Some(e) = &tab.editor {
                e.update(cx, |e, cx| match cmd {
                    WrapLines => e.set_soft_wrap(self.prefs.wrap && !tab.large, w, cx),
                    Numbers => e.set_line_number(self.prefs.line_numbers, w, cx),
                    Guides => e.set_indent_guides(self.prefs.indent_guides, w, cx),
                    _ => {}
                });
            }
        }
        self.check_disk(w, cx);
        Ok(())
    }
    pub(super) fn git_stage(&mut self, action: Msg, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.current() else { return };
        if t.dirty || t.conflict || t.large {
            self.error(self.t(Unsaved));
            return;
        }
        let path = t.path.clone();
        let expected = t.original.clone();
        let line = t.location(cx).line;
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if matches!(action, StageHunk | UnstageHunk) {
                        return disk::stage_hunk(&path, &expected, line, action == UnstageHunk);
                    }
                    if action == StageFile {
                        return disk::stage_checked(&path, &expected);
                    }
                    let root = path.parent().unwrap();
                    let args = ["--literal-pathspecs", "restore", "--staged"];
                    disk::git(root, &args, Some(&path))
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                match result {
                    Ok(_) => s.action(Changes, w, cx),
                    Err(e) => s.error(e),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn reorder(&mut self, source: &Path, to: usize, cx: &mut Context<Self>) {
        if to >= self.tabs.len() {
            return;
        }
        let Some(from) = self.tabs.iter().position(|t| t.path == source) else {
            return;
        };
        let active = self.current().map(|t| t.path.clone());
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self
            .tabs
            .iter()
            .position(|t| Some(&t.path) == active.as_ref());
        self.persist(cx);
        cx.notify()
    }
}
