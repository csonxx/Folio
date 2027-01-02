mod sidebar;
#[derive(Clone)]
struct TabDrag(PathBuf);
fn picker(m: Msg) -> bool {
    matches!(
        m,
        Files
            | Symbols
            | Commands
            | Definition
            | Marks
            | JumpTrail
            | EditTrail
            | LoadSet
            | SaveSet
            | DeleteSet
            | CompleteWord
            | Recent
            | Projects
            | History
            | Actions
    )
}
fn result_text(label: String, query: &str, mode: Msg, light: bool, hit: &Hit) -> StyledText {
    let color = if light { 0xb24212 } else { 0xffad75 };
    let mut highlights = vec![];
    if mode == Search
        && let Some(span) = hit.matched
    {
        let range = span.visible(&hit.label);
        let prefix = label.len() - hit.label.len();
        if !range.is_empty() {
            highlights.push((
                (prefix + range.start)..(prefix + range.end),
                HighlightStyle {
                    color: Some(rgb(color).into()),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
            ));
        }
        return StyledText::new(label).with_highlights(highlights);
    }
    let needle = query
        .split(':')
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("");
    if !needle.is_empty() && matches!(mode, Files | Symbols | Search | Commands) {
        if let Some(i) = label
            .to_ascii_lowercase()
            .find(&needle.to_ascii_lowercase())
        {
            highlights.push((
                i..i + needle.len(),
                HighlightStyle {
                    color: Some(rgb(color).into()),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
            ));
        } else if mode == Files {
            let mut chars = needle.chars().peekable();
            for (i, c) in label.char_indices() {
                if chars.peek().is_some_and(|k| k.eq_ignore_ascii_case(&c)) {
                    chars.next();
                    highlights.push((
                        i..i + c.len_utf8(),
                        HighlightStyle {
                            color: Some(rgb(color).into()),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
    }
    StyledText::new(label).with_highlights(highlights)
}

use super::commands::*;
use super::*;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme,
    input::{Editor, Input},
    tooltip::Tooltip,
};
fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
fn icon(name: &str) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .text_color(rgb(0x999da5))
        .size(px(15.))
        .flex_shrink_0()
}
fn file_icon(path: &Path) -> impl IntoElement {
    let lang = match base(path) {
        "go.mod" | "go.sum" => "go",
        "Cargo.toml" => "cargo",
        "Cargo.lock" => "lock",
        _ => language(path),
    };
    let badge = row()
        .relative()
        .w(px(19.))
        .h(px(18.))
        .flex_shrink_0()
        .justify_center();
    match lang {
        "python" => badge
            .child(icon("lang-python").size(px(16.)).text_color(rgb(0x67b8ec)))
            .child(
                icon("lang-python")
                    .absolute()
                    .size(px(16.))
                    .text_color(rgb(0xffce63))
                    .with_transformation(Transformation::rotate(radians(std::f32::consts::PI))),
            ),
        "javascript" | "typescript" | "tsx" => badge.child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(if lang == "javascript" {
                    0xeab736
                } else {
                    0x539bf4
                }))
                .child(if lang == "javascript" { "JS" } else { "TS" }),
        ),
        _ => {
            let (name, color) = match lang {
                "go" => ("lang-go", 0x34bedd),
                "dart" => ("lang-dart", 0x33bcf5),
                "cargo" => ("package", 0xe3a76b),
                "rust" => ("settings", 0xf49359),
                "markdown" => ("book-open", 0x7fa6e9),
                "json" => ("braces", 0xe3ba74),
                "lock" => ("lock", 0xa3aab5),
                "yaml" | "toml" => ("sliders-horizontal", 0x91b7a1),
                _ => ("file", 0x999da5),
            };
            badge.child(
                icon(name)
                    .size(px(if lang == "go" { 19. } else { 15. }))
                    .text_color(rgb(color)),
            )
        }
    }
}
impl Workspace {
    fn button(&self, m: Msg, glyph: &'static str, cx: &Context<Self>) -> impl IntoElement {
        let tip = format!(
            "{}   {}",
            self.t(m),
            SHORTCUTS
                .iter()
                .find(|x| x.0 == m)
                .map(|v| self.shortcut(v.0, v.1))
                .unwrap_or_default()
        );
        row()
            .id(("command-button", m as usize))
            .justify_center()
            .size(px(27.))
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|d| d.bg(rgba(0x88888830)))
            .child(icon(glyph).text_color(cx.theme().foreground))
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(move |s, _, w, cx| s.action(m, w, cx)))
    }
    fn search_toggle(
        &self,
        mode: Msg,
        label: String,
        on: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tip = if mode == AllProjects {
            self.scope.as_ref().map_or_else(
                || self.t(mode).to_string(),
                |p| format!("{} ⇄ {}", p.display(), self.t(mode)),
            )
        } else {
            self.t(mode).to_string()
        };
        row()
            .id(("switch", mode as usize))
            .h(px(23.))
            .px_1()
            .min_w_0()
            .rounded(px(4.))
            .justify_center()
            .cursor_pointer()
            .hover(|d| d.bg(rgba(0x88888830)))
            .when(on, |d| {
                d.bg(rgba(0xff632b25))
                    .text_color(rgb(if self.light { 0xb63b13 } else { 0xff9068 }))
            })
            .text_size(px(12.))
            .child(div().truncate().child(label))
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(move |s, _, w, cx| {
                let opt = &mut s.search_options;
                match mode {
                    AllProjects if s.mode == Search => {
                        let raw = s.query.read(cx).value().to_string();
                        let q = commands::TextQuery::parse(&raw);
                        let mut words = raw[..raw.len() - q.term.len()]
                            .split_whitespace()
                            .filter(|v| !v.starts_with("scope:"))
                            .collect::<Vec<_>>();
                        let next = match q.area {
                            Some("module") => "scope:checkout",
                            Some("checkout") => "scope:dir",
                            Some("dir") => "scope:changed",
                            Some("changed") => "scope:all",
                            Some("all") => "scope:module",
                            _ if opt.all => "scope:module",
                            _ => "scope:all",
                        };
                        opt.all = next == "scope:all";
                        s.text_all = opt.all;
                        words.insert(0, next);
                        words.push(q.term);
                        s.query.update(cx, |e, cx| {
                            e.set_value(words.join(" "), w, cx);
                            e.focus(w, cx)
                        });
                    }
                    OpenTabs | DirtyTabs => {
                        let raw = s.query.read(cx).value().to_string();
                        let q = commands::TextQuery::parse(&raw);
                        let mut words = raw[..raw.len() - q.term.len()]
                            .split_whitespace()
                            .filter(|v| !v.starts_with("scope:"))
                            .collect::<Vec<_>>();
                        if q.tabs != Some(mode == DirtyTabs) {
                            words.insert(
                                0,
                                if mode == OpenTabs {
                                    "scope:open"
                                } else {
                                    "scope:dirty"
                                },
                            );
                        }
                        words.push(q.term);
                        s.query.update(cx, |e, cx| {
                            e.set_value(words.join(" "), w, cx);
                            e.focus(w, cx)
                        });
                    }
                    CaseSensitive => opt.sensitive = !opt.sensitive,
                    WholeWord => opt.whole = !opt.whole,
                    RegexMode => opt.regex = !opt.regex,
                    Functions => s.functions_only = !s.functions_only,
                    _ => {
                        opt.all = !opt.all;
                        if s.mode == Search {
                            s.text_all = opt.all;
                        }
                    }
                }
                s.filter(w, cx)
            }))
    }

    fn tab_label(&self, path: &Path) -> String {
        let name = base(path);
        let others = self
            .tabs
            .iter()
            .filter(|t| t.path != path && base(&t.path) == name)
            .collect::<Vec<_>>();
        if others.is_empty() {
            return name.into();
        }
        for parent in path.ancestors().skip(1) {
            let depth = path.components().count() - parent.components().count() + 1;
            let suffix = path
                .components()
                .skip(path.components().count().saturating_sub(depth))
                .collect::<PathBuf>();
            if others.iter().all(|t| !t.path.ends_with(&suffix)) {
                return format!("{name} · {}", suffix.parent().unwrap_or(parent).display());
            }
        }
        path.display().to_string()
    }
    fn sidebar(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
        let mode = self.mode;
        let dim = cx.theme().muted_foreground;
        let n = self.hits.len();
        let search = matches!(mode, Search | Files | Symbols);
        let panel = col()
            .flex_shrink_0()
            .h_full()
            .w(px(width - 4.))
            .bg(rgb(if self.light { 0xf6f7f9 } else { 0x17191d }));
        if mode == Explorer {
            return panel.child(self.explorer(cx));
        }
        panel
            .child(
                row()
                    .h(px(37.))
                    .px_2()
                    .flex_shrink_0()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .pl_1()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                self.t(if search {
                                    SearchPanel
                                } else if mode == Definition {
                                    Possible
                                } else {
                                    mode
                                })
                                .to_uppercase(),
                            ),
                    )
                    .when(mode == Search, |d| {
                        d.child(self.button(DockSearch, "panel-left", cx))
                            .child(self.button(ReplacePanel, "replace", cx))
                            .child(self.button(PrevMatch, "arrow-up", cx))
                            .child(self.button(NextMatch, "arrow-down", cx))
                            .child(self.button(History, "clock", cx))
                    })
                    .when(matches!(mode, AllHistory | LocalHistory | External), |d| {
                        d.child(self.button(LocalHistory, "file-diff", cx))
                            .child(self.button(AllHistory, "clock", cx))
                            .child(self.button(External, "refresh-cw", cx))
                    })
                    .when(mode == Changes, |d| {
                        d.child(self.button(StageFile, "plus", cx))
                            .child(self.button(UnstageFile, "minus", cx))
                            .child(self.button(StagedDiff, "file-diff", cx))
                    })
                    .child(self.button(Explorer, "x", cx)),
            )
            .when(search, |d| {
                let accent = rgb(if self.light { 0xbb4016 } else { 0xff8054 });
                d.child(
                    row()
                        .mx_2()
                        .mb_2()
                        .h(px(29.))
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .children(
                            [(Files, FileTab), (Symbols, SymbolTab), (Search, ContentTab)]
                                .into_iter()
                                .map(|(target, label)| {
                                    let tip = format!(
                                        "{}  {}",
                                        self.t(target),
                                        SHORTCUTS
                                            .iter()
                                            .find(|(m, _)| *m == target)
                                            .map(|(_, k)| self.shortcut(target, k))
                                            .unwrap_or_default()
                                    );
                                    row()
                                        .id(("search-mode", target as usize))
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_size(px(12.))
                                        .text_color(dim)
                                        .when(mode == target, |d| {
                                            d.text_color(accent)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .border_b_2()
                                                .border_color(accent)
                                        })
                                        .hover(|d| d.bg(rgba(0x88888818)))
                                        .child(div().truncate().child(self.t(label)))
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(tip.clone()).build(w, cx)
                                        })
                                        .on_click(cx.listener(move |s, _, w, cx| {
                                            s.switch_search(target, w, cx)
                                        }))
                                }),
                        ),
                )
            })
            .when(filterable(mode), |d| {
                d.child(div().px_2().pb_2().child(Input::new(&self.query)))
            })
            .when(mode == Search, |d| {
                d.child(div().px_2().pb_1().child(Input::new(&self.pattern)))
                    .when(self.show_replace, |d| {
                        d.child(
                            row()
                                .px_2()
                                .pb_2()
                                .gap_1()
                                .child(div().flex_1().child(Input::new(&self.replacement)))
                                .child(self.button(Review, "file-diff", cx)),
                        )
                    })
            })
            .when(matches!(mode, Search | Files | Symbols | Refs), |d| {
                let opt = self.search_options;
                let tabs = if mode == Search {
                    commands::TextQuery::parse(&self.query.read(cx).value()).tabs
                } else {
                    None
                };
                let area = if mode == Search {
                    commands::TextQuery::parse(&self.query.read(cx).value())
                        .area
                        .map(str::to_owned)
                } else {
                    None
                };
                let label = if !opt.all {
                    self.scope.as_deref().map(base)
                } else {
                    None
                }
                .unwrap_or(self.t(AllProjects));
                let bar = row()
                    .px_2()
                    .pb_1()
                    .gap_1()
                    .flex_shrink_0()
                    .text_color(dim)
                    .when(mode == Symbols, |r| {
                        r.child(self.search_toggle(
                            Functions,
                            format!(
                                "{}{}",
                                if self.functions_only { "✓ " } else { "□ " },
                                self.t(Functions)
                            ),
                            self.functions_only,
                            cx,
                        ))
                    })
                    .when(mode == Search, |r| {
                        r.child(self.search_toggle(CaseSensitive, "Aa".into(), opt.sensitive, cx))
                            .child(self.search_toggle(WholeWord, "‘ab’".into(), opt.whole, cx))
                            .child(self.search_toggle(RegexMode, ".*".into(), opt.regex, cx))
                    })
                    .when_some(area.clone(), |d, a| {
                        let title = self.t(match a.as_str() {
                            "checkout" => RepoScope,
                            "dir" => FolderScope,
                            "module" => ModuleScope,
                            "changed" => Changes,
                            _ => AllProjects,
                        });
                        d.child(self.search_toggle(
                            AllProjects,
                            format!("{title} ⇄"),
                            a != "all",
                            cx,
                        ))
                    })
                    .when(tabs.is_none() && area.is_none(), |d| {
                        d.child(self.search_toggle(
                            AllProjects,
                            format!("{label} ⇄"),
                            !opt.all && self.scope.is_some(),
                            cx,
                        ))
                    })
                    .when(mode == Search, |d| {
                        d.child(self.search_toggle(
                            OpenTabs,
                            self.t(OpenTabs).into(),
                            tabs == Some(false),
                            cx,
                        ))
                        .child(self.search_toggle(
                            DirtyTabs,
                            self.t(DirtyTabs).into(),
                            tabs == Some(true),
                            cx,
                        ))
                    })
                    .child(div().flex_1())
                    .child(div().flex_shrink_0().text_size(px(11.)).child(format!(
                        "{}/{}{}",
                        if n == 0 {
                            0
                        } else {
                            self.selected.min(n - 1) + 1
                        },
                        n,
                        if self.busy || self.demand.as_ref().is_some_and(|d| d.indexing) {
                            "…"
                        } else if n == self.limit {
                            "+"
                        } else {
                            ""
                        }
                    )));
                d.child(bar)
            })
            .when(mode == Review, |d| {
                d.child(
                    row()
                        .id("apply")
                        .mx_2()
                        .px_2()
                        .h(px(32.))
                        .rounded_md()
                        .bg(rgb(0xb74215))
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .child(format!(
                            "{} · {}",
                            self.t(ApplyEdits),
                            self.edits.iter().filter(|e| e.enabled).count()
                        ))
                        .on_click(cx.listener(|s, _, w, cx| s.action(ApplyEdits, w, cx))),
                )
            })
            .when(n == 0, |d| {
                let message = if self.busy {
                    Loading
                } else if matches!(mode, Search | Symbols) && self.query.read(cx).value().is_empty()
                {
                    SearchHint
                } else if self.demand.as_ref().is_some_and(|d| d.indexing) {
                    Indexing
                } else {
                    Msg::Empty
                };
                d.child(div().p_3().text_color(dim).child(self.t(message)).when(
                    mode == Search && message == SearchHint,
                    |d| {
                        d.child(
                            div()
                                .mt_2()
                                .text_size(px(11.))
                                .child("ext:go path:api/ RunService"),
                        )
                    },
                ))
            })
            .child(
                uniform_list(
                    ("rows", mode as usize),
                    n,
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|i| {
                                if mode != s.mode {
                                    return None;
                                }
                                let bg = if s.light { 0xe5e6e8 } else { 0x292a2e };
                                let d = row()
                                    .id(("item", i))
                                    .w_full()
                                    .overflow_hidden()
                                    .px_2()
                                    .gap_1()
                                    .cursor_pointer()
                                    .hover(|d| d.bg(rgba(0x88888822)));
                                {
                                    let h = s.hits.get(i)?;
                                    let first = mode == Search
                                        && !s.grouped.is_empty()
                                        && (i == 0 || s.hits[i - 1].path != h.path);
                                    let compact = matches!(
                                        mode,
                                        Language
                                            | Commands
                                            | Changes
                                            | Branches
                                            | Settings
                                            | History
                                            | LoadSet
                                            | DeleteSet
                                            | SaveSet
                                            | Actions
                                            | CompleteWord
                                    );
                                    let desc = if compact {
                                        h.detail.clone()
                                    } else {
                                        let rel = relative_path(&h.path, &s.roots);
                                        if matches!(mode, LocalHistory | AllHistory | External) {
                                            format!("{}  ·  {}", h.detail, rel)
                                        } else if matches!(
                                            mode,
                                            Files | Review | Remove | Worktrees | Favorites
                                        ) {
                                            rel
                                        } else {
                                            if mode == Search {
                                                if first {
                                                    format!(
                                                        "{}  ·  {}",
                                                        s.grouped
                                                            .iter()
                                                            .filter(|v| v.path == h.path)
                                                            .count(),
                                                        rel
                                                    )
                                                } else {
                                                    base(&h.path).to_owned()
                                                }
                                            } else {
                                                format!(
                                                    "{}:{}  ·  {}",
                                                    base(&h.path),
                                                    h.line + 1,
                                                    rel
                                                )
                                            }
                                        }
                                    };
                                    Some(
                                        d.h(px(if compact { 30. } else { 46. }))
                                            .when(!h.path.as_os_str().is_empty(), |d| {
                                                let tooltip = if matches!(
                                                    mode,
                                                    LocalHistory | External | AllHistory
                                                ) {
                                                    format!("{}  {}", h.path.display(), h.detail)
                                                } else {
                                                    format!(
                                                        "{}:{}  {}",
                                                        h.path.display(),
                                                        h.line + 1,
                                                        h.detail
                                                    )
                                                };
                                                d.tooltip(move |w, cx| {
                                                    Tooltip::new(tooltip.clone()).build(w, cx)
                                                })
                                            })
                                            .when(s.selected == i, |d| {
                                                d.bg(rgb(bg))
                                                    .border_l_2()
                                                    .border_color(rgb(0xff743f))
                                            })
                                            .when(
                                                mode == Search && s.show_replace && !s.busy,
                                                |d| {
                                                    let key = (h.path.clone(), h.line, h.col);
                                                    d.child(
                                                        row()
                                                            .id(("match-toggle", i))
                                                            .w(px(22.))
                                                            .h_full()
                                                            .child(if s.skipped.contains(&key) {
                                                                "☐"
                                                            } else {
                                                                "☑"
                                                            })
                                                            .on_click(cx.listener(
                                                                move |s, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    if !s.skipped.remove(&key) {
                                                                        s.skipped
                                                                            .insert(key.clone());
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                },
                                            )
                                            .when(mode == Review, |d| {
                                                d.child(
                                                    row()
                                                        .id(("include", i))
                                                        .w(px(25.))
                                                        .h_full()
                                                        .child(
                                                            if s.edits
                                                                .get(i)
                                                                .is_some_and(|e| e.enabled)
                                                            {
                                                                "☑"
                                                            } else {
                                                                "☐"
                                                            },
                                                        )
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if let Some(e) = s.edits.get_mut(i)
                                                                {
                                                                    e.enabled = !e.enabled;
                                                                }
                                                                cx.notify()
                                                            },
                                                        )),
                                                )
                                            })
                                            .when(first, |d| {
                                                let path = h.path.clone();
                                                d.child(
                                                    row()
                                                        .id(("fold-hits", i))
                                                        .w(px(19.))
                                                        .h_full()
                                                        .child(icon(
                                                            if s.collapsed.contains(&path) {
                                                                "chevron-right"
                                                            } else {
                                                                "chevron-down"
                                                            },
                                                        ))
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if !s.collapsed.remove(&path) {
                                                                    s.collapsed
                                                                        .insert(path.clone());
                                                                }
                                                                s.hits = s
                                                                    .grouped
                                                                    .iter()
                                                                    .enumerate()
                                                                    .filter(|(i, h)| {
                                                                        *i == 0
                                                                            || s.grouped[*i - 1]
                                                                                .path
                                                                                != h.path
                                                                            || !s
                                                                                .collapsed
                                                                                .contains(&h.path)
                                                                    })
                                                                    .map(|(_, h)| h.clone())
                                                                    .collect();
                                                                s.selected = 0;
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                            })
                                            .child(
                                                col()
                                                    .flex_1()
                                                    .when(compact, |d| {
                                                        d.flex_row()
                                                            .items_center()
                                                            .justify_between()
                                                    })
                                                    .child(div().truncate().child(result_text(
                                                        if matches!(mode, Symbols | Definition)
                                                            && !h.detail.is_empty()
                                                        {
                                                            format!("{}   {}", h.label, h.detail)
                                                        } else if mode == Search {
                                                            format!(
                                                                "{}:{}   {}",
                                                                h.line + 1,
                                                                h.col + 1,
                                                                h.label
                                                            )
                                                        } else {
                                                            h.label.clone()
                                                        },
                                                        &s.query.read(cx).value(),
                                                        mode,
                                                        s.light,
                                                        h,
                                                    )))
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(11.))
                                                            .text_color(dim)
                                                            .child(desc),
                                                    ),
                                            )
                                            .when(mode == Favorites, |d| {
                                                let path = h.path.clone();
                                                let tip = s.t(Unstar);
                                                d.child(
                                                    row()
                                                        .id(("unstar", i))
                                                        .size(px(24.))
                                                        .justify_center()
                                                        .child(
                                                            icon("star").text_color(rgb(0xf5ab48)),
                                                        )
                                                        .tooltip(move |w, cx| {
                                                            Tooltip::new(tip).build(w, cx)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |s, _, w, cx| {
                                                                cx.stop_propagation();
                                                                s.tree_action(Unstar, &path, w, cx);
                                                            },
                                                        )),
                                                )
                                            })
                                            .on_click(
                                                cx.listener(move |s, _, w, cx| s.choose(i, w, cx)),
                                            ),
                                    )
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0(),
            )
            .when(
                !self.busy
                    && matches!(mode, Files | Symbols | Search | Refs)
                    && n.max(self.grouped.len()) >= self.limit,
                |d| {
                    d.child(
                        row()
                            .id("load-more")
                            .px_3()
                            .h(px(30.))
                            .text_color(rgb(0xe6784a))
                            .cursor_pointer()
                            .child(self.t(More))
                            .on_click(cx.listener(|s, _, w, cx| s.action(More, w, cx))),
                    )
                },
            )
            .when(picker(mode) && !self.snippet.is_empty(), |d| {
                d.child(
                    div()
                        .p_3()
                        .h(px(if self.peek && mode == Definition {
                            247.
                        } else {
                            112.
                        }))
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().background)
                        .overflow_hidden()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .child(self.snippet.clone()),
                )
            })
    }
    fn welcome(&self, cx: &Context<Self>) -> impl IntoElement {
        let dim = cx.theme().muted_foreground;
        col().size_full().items_center().justify_center().child(
            col()
                .w(px(300.))
                .child(
                    row()
                        .mb_5()
                        .gap_2()
                        .child(img(self.icon.clone()).size(px(44.)))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(28.))
                                .child("Folio"),
                        ),
                )
                .children(
                    [
                        (New, "file-plus", "N"),
                        (Recent, "clock", ""),
                        (Projects, "folder", ""),
                        (Open, "folder-open", "⇧O"),
                        (File, "file", "O"),
                        (Files, "search", "P"),
                        (Symbols, "braces", "T"),
                        (Commands, "command", "⇧P"),
                    ]
                    .into_iter()
                    .map(|(m, g, k)| {
                        row()
                            .id(g)
                            .cursor_pointer()
                            .h(px(35.))
                            .px_2()
                            .gap_3()
                            .rounded_md()
                            .hover(|d| d.bg(rgba(0x88888820)))
                            .child(icon(g))
                            .child(div().flex_1().child(self.t(m)))
                            .child(div().text_color(dim).child(self.shortcut(m, k)))
                            .on_click(cx.listener(move |s, _, w, cx| s.action(m, w, cx)))
                    }),
                ),
        )
    }
    fn text_action(&self, m: Msg, cx: &Context<Self>) -> impl IntoElement {
        row()
            .id(("text-action", m as usize))
            .px_2()
            .h(px(24.))
            .rounded_sm()
            .cursor_pointer()
            .text_size(px(12.))
            .bg(rgba(0x88888820))
            .hover(|d| d.bg(rgba(0x88888848)))
            .child(self.t(m))
            .on_click(cx.listener(move |s, _, w, cx| s.action(m, w, cx)))
    }
    fn pane(&self, i: usize, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.tabs[i];
        let rel = if disk::scratch(&t.path) {
            base(&t.path).to_owned()
        } else {
            relative_path(&t.path, &self.roots).replace(std::path::MAIN_SEPARATOR, "   ›   ")
        };
        col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(
                row()
                    .h(px(29.))
                    .flex_shrink_0()
                    .px_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .text_color(cx.theme().muted_foreground)
                    .text_size(px(12.))
                    .when(t.large, |d| {
                        d.child(self.button(PrevPage, "chevron-left", cx))
                            .child(format!(
                                "{} – {} KiB",
                                t.offset / 1024,
                                (t.offset + t.editor().read(cx).value().len() as u64) / 1024
                            ))
                            .child(self.button(NextPage, "chevron-right", cx))
                    })
                    .child(div().truncate().child(rel)),
            )
            .when(t.conflict && self.active == Some(i), |d| {
                let missing = t.stamp.is_none();
                d.child(
                    col()
                        .flex_shrink_0()
                        .bg(rgba(0xef84371c))
                        .px_3()
                        .py_1()
                        .gap_1()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .child(self.t(if missing { Missing } else { Conflict })),
                        )
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .when(!missing && !t.large, |r| {
                                    r.child(self.text_action(CompareDisk, cx))
                                })
                                .when(!t.large, |r| r.child(self.text_action(SaveAs, cx)))
                                .when(!missing, |r| r.child(self.text_action(Discard, cx))),
                        ),
                )
            })
            .child(
                div()
                    .id(("buffer", i))
                    .flex_1()
                    .min_h_0()
                    .pt_1()
                    .overflow_hidden()
                    .child(
                        Editor::new(t.editor())
                            .appearance(false)
                            .bordered(false)
                            .readonly(t.large)
                            .h_full()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(self.zoom)),
                    ),
            )
    }
    fn tabs(&self, cx: &Context<Self>) -> impl IntoElement {
        let line = cx.theme().border;
        row()
            .h(px(37.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(line)
            .child(
                row()
                    .id("tabs")
                    .flex_1()
                    .h_full()
                    .overflow_x_scroll()
                    .children(self.tabs.iter().enumerate().map(|(i, t)| {
                        let path = t.path.clone();
                        let owner = cx.weak_entity();
                        let lang = self.lang;
                        row()
                            .id(("tab", i))
                            .gap_2()
                            .h_full()
                            .px_3()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .when_else(
                                self.active == Some(i),
                                |d| {
                                    d.border_b_2()
                                        .border_color(rgb(0xff5828))
                                        .bg(rgba(0x80808012))
                                },
                                |d| {
                                    d.border_r_1()
                                        .border_color(line)
                                        .text_color(cx.theme().muted_foreground)
                                },
                            )
                            .hover(|d| d.bg(rgba(0x88888820)))
                            .on_drag(TabDrag(t.path.clone()), |_, _, _, cx| cx.new(|_| EmptyView))
                            .drag_over::<TabDrag>(|d, _, _, _| {
                                d.border_l_2().border_color(rgb(0xff743f))
                            })
                            .on_drop(
                                cx.listener(move |s, p: &TabDrag, _, cx| s.reorder(&p.0, i, cx)),
                            )
                            .when(self.pins.contains(&t.path), |d| d.child(icon("bookmark")))
                            .child(file_icon(&t.path))
                            .when(self.transient.as_ref() == Some(&t.path), |d| d.italic())
                            .child(self.tab_label(&t.path))
                            .tooltip({
                                let path = t.path.display().to_string();
                                move |w, cx| Tooltip::new(path.clone()).build(w, cx)
                            })
                            .child(
                                row()
                                    .id(("close", i))
                                    .size(px(16.))
                                    .justify_center()
                                    .rounded_sm()
                                    .hover(|d| d.bg(rgba(0x88888840)))
                                    .when_else(
                                        t.dirty,
                                        |d| d.child(div().text_color(rgb(0xff632b)).child("●")),
                                        |d| d.child(icon("x").size(px(12.))),
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        cx.stop_propagation();
                                        s.close(i, w, cx)
                                    })),
                            )
                            .on_click(cx.listener(move |s, _, w, cx| s.select(i, w, cx)))
                            .context_menu(move |menu, _, _| {
                                let entry = |m: Msg| {
                                    let path = path.clone();
                                    let owner = owner.clone();
                                    PopupMenuItem::new(m.get(lang)).on_click(move |_, w, cx| {
                                        let path = path.clone();
                                        let owner = owner.clone();
                                        w.defer(cx, move |w, cx| {
                                            let _ = owner.update(cx, |s, cx| {
                                                if let Some(idx) =
                                                    s.tabs.iter().position(|t| t.path == path)
                                                {
                                                    s.select(idx, w, cx);
                                                    if s.current().is_some_and(|t| t.path == path) {
                                                        s.action(m, w, cx)
                                                    }
                                                }
                                            });
                                        });
                                    })
                                };
                                menu.item(entry(PinTab))
                                    .item(entry(Split))
                                    .separator()
                                    .item(entry(Close))
                                    .item(entry(CloseOthers))
                                    .item(entry(CloseRight))
                            })
                    })),
            )
            .child(self.button(LocalHistory, "clock", cx))
            .child(self.button(PinTab, "bookmark", cx))
            .child(self.button(Outline, "list-tree", cx))
            .child(self.button(Diff, "file-diff", cx))
            .child(self.button(Split, "columns-2", cx))
    }
}
impl Render for Workspace {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let floating =
            self.sidebar && (picker(self.mode) || (self.mode == Search && !self.dock_search));
        let bottom = self.sidebar && matches!(self.mode, Refs | FindRefs);
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let line = cx.theme().border;
        let dim = cx.theme().muted_foreground;
        let root = self.root();
        let repo = root.as_deref().map(base).unwrap_or("Folio").to_string();
        let branch = root
            .as_ref()
            .and_then(|p| self.snapshots.get(p))
            .and_then(|s| {
                s.branches
                    .iter()
                    .filter(|(p, _)| {
                        self.current()
                            .map_or_else(|| Some(*p) == root.as_ref(), |t| t.path.starts_with(p))
                    })
                    .max_by_key(|(p, _)| p.components().count())
                    .map(|(_, b)| b.clone())
            })
            .unwrap_or_default();
        let count: usize = self.snapshots.values().map(|s| s.changes.len()).sum();
        let t = self.current();
        let pos = t
            .map(|t| t.editor().read(cx).cursor_position())
            .unwrap_or_default();
        let state = if t.is_some_and(|t| t.conflict) {
            self.t(Conflict)
        } else if t.is_some_and(|t| t.saving) {
            self.t(Saving)
        } else if t.is_some_and(|t| t.large) {
            self.t(Large)
        } else if self.info.is_empty()
            && let Some(t) = t.filter(|t| t.dirty)
        {
            self.t(if t.backed.get() == Some(t.revision) {
                DraftReady
            } else {
                DraftPending
            })
        } else {
            &self.info
        };
        let side = self
            .secondary
            .as_ref()
            .and_then(|p| self.tabs.iter().position(|t| &t.path == p));
        let main = if side == self.active && side.is_some() && self.tabs.len() > 1 {
            self.tabs
                .iter()
                .position(|t| {
                    Some(&t.path) == self.primary.as_ref()
                        && t.saved.is_none()
                        && self.secondary.as_ref() != Some(&t.path)
                })
                .or_else(|| {
                    (0..self.tabs.len()).find(|i| Some(*i) != side && self.tabs[*i].saved.is_none())
                })
        } else {
            self.active
        };
        col()
            .size_full()
            .track_focus(&self.focus)
            .on_drag_move::<sidebar::Resize>(cx.listener(
                |s, e: &DragMoveEvent<sidebar::Resize>, w, cx| {
                    s.resize_side(e.event.position.x, w, cx)
                },
            ))
            .on_drop(cx.listener(|s, _: &sidebar::Resize, w, cx| {
                s.resize_side(w.mouse_position().x, w, cx);
                s.persist(cx);
            }))
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if !commands::intercepted(&e.keystroke) {
                    s.handle(&e.keystroke, w, cx)
                }
            }))
            .text_size(px(13.))
            .font_family(cx.theme().font_family.clone())
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                row()
                    .h(px(38.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(line)
                    .pl(px(if cfg!(target_os = "macos") { 78. } else { 9. }))
                    .pr_2()
                    .gap_1()
                    .child(img(self.icon.clone()).size(px(23.)))
                    .child(
                        div()
                            .mr_3()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Folio"),
                    )
                    .child(self.button(Explorer, "panel-left", cx))
                    .child(self.button(Back, "arrow-left", cx))
                    .child(self.button(Forward, "arrow-right", cx))
                    .child(
                        row()
                            .flex_1()
                            .h_full()
                            .justify_center()
                            .window_control_area(WindowControlArea::Drag)
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(repo)),
                    )
                    .child(self.button(Files, "file-search", cx))
                    .child(self.button(Terminal, "terminal", cx))
                    .child(self.button(Language, "languages", cx))
                    .child(self.button(Commands, "command", cx)),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.rail(cx))
                    .when(self.sidebar && (floating || bottom), |d| {
                        d.child(
                            col()
                                .h_full()
                                .w(px(self.tree.width.min((width - 390.).max(180.))))
                                .bg(rgb(if self.light { 0xf6f7f9 } else { 0x17191d }))
                                .child(self.explorer(cx)),
                        )
                    })
                    .when(self.sidebar && !floating && !bottom, |d| {
                        d.child(
                            self.sidebar(
                                self.tree
                                    .width
                                    .min((f32::from(w.viewport_size().width) - 390.).max(180.)),
                                cx,
                            ),
                        )
                        .child(self.divider(cx))
                    })
                    .child(col().h_full().flex_1().overflow_hidden().when_else(
                        main.is_some() || self.preview.is_some() || self.mode == Review,
                        |d| {
                            d.when(self.mode != Review, |d| d.child(self.tabs(cx)))
                                .when_some(self.version.as_ref(), |d, v| {
                                    let editable = self.current().is_some_and(|t| {
                                        t.path == v.path && !t.conflict && !t.large && !t.saving
                                    });
                                    d.child(
                                        row()
                                            .id("restore-tools")
                                            .overflow_x_scroll()
                                            .px_2()
                                            .gap_1()
                                            .h(px(34.))
                                            .flex_shrink_0()
                                            .child(self.text_action(OpenBefore, cx))
                                            .when(v.new.is_some(), |r| {
                                                r.child(self.text_action(OpenAfter, cx))
                                            })
                                            .when(
                                                self.current()
                                                    .is_some_and(|t| t.path == v.path && !t.large),
                                                |r| r.child(self.text_action(CompareCurrent, cx)),
                                            )
                                            .when(editable, |r| {
                                                r.child(self.text_action(RestoreVersion, cx))
                                                    .child(self.text_action(RestoreBlock, cx))
                                            }),
                                    )
                                })
                                .when(!self.batch.is_empty() && self.mode != Review, |d| {
                                    d.child(
                                        row()
                                            .h(px(34.))
                                            .flex_shrink_0()
                                            .px_2()
                                            .gap_2()
                                            .child(format!(
                                                "{} · {}",
                                                self.t(Unsaved),
                                                self.batch.len()
                                            ))
                                            .child(self.text_action(SaveBatch, cx))
                                            .child(self.text_action(UndoBatch, cx)),
                                    )
                                })
                                .child(
                                    row()
                                        .flex_1()
                                        .min_h_0()
                                        .when_some(main.filter(|_| self.mode != Review), |d, i| {
                                            d.child(self.pane(i, cx))
                                        })
                                        .when_some(side.filter(|i| Some(*i) != main), |d, i| {
                                            d.child(div().h_full().w_px().bg(line))
                                                .child(self.pane(i, cx))
                                        })
                                        .when_some(self.preview.as_ref(), |d, (title, editor)| {
                                            d.child(
                                                col()
                                                    .flex_1()
                                                    .h_full()
                                                    .border_l_1()
                                                    .border_color(line)
                                                    .child(
                                                        row()
                                                            .h(px(29.))
                                                            .px_2()
                                                            .justify_between()
                                                            .child(title.clone())
                                                            .child(self.button(
                                                                if self.mode == Review
                                                                    || self.version.is_some()
                                                                {
                                                                    Explorer
                                                                } else {
                                                                    Split
                                                                },
                                                                "circle-x",
                                                                cx,
                                                            )),
                                                    )
                                                    .child(
                                                        Editor::new(editor)
                                                            .appearance(false)
                                                            .readonly(true)
                                                            .h_full()
                                                            .font_family(
                                                                cx.theme().mono_font_family.clone(),
                                                            )
                                                            .text_size(px(self.zoom)),
                                                    ),
                                            )
                                        }),
                                )
                        },
                        |d| d.child(self.welcome(cx)),
                    )),
            )
            .when(bottom, |d| {
                d.child(
                    div()
                        .h(px((height * 0.30).clamp(135., 360.)))
                        .border_t_1()
                        .border_color(line)
                        .child(self.sidebar(width, cx)),
                )
            })
            .when(self.terminal_visible, |d| {
                let d = d.child(
                    row()
                        .h(px(28.))
                        .px_3()
                        .gap_2()
                        .text_size(px(12.))
                        .child(self.t(Terminal))
                        .child(format!("×{}", self.shells.len() + 1))
                        .when_some(self.shell.as_ref(), |d, sh| {
                            d.child(
                                div()
                                    .max_w(px(width * 0.45))
                                    .truncate()
                                    .child(sh.read(cx).dir.display().to_string()),
                            )
                        })
                        .when(self.last_run.is_some(), |d| {
                            d.child(self.button(Rerun, "refresh-cw", cx))
                        })
                        .child(self.button(NewShell, "plus", cx))
                        .child(self.button(NextShell, "arrow-right", cx))
                        .child(div().flex_1())
                        .child(self.button(StopShell, "x", cx)),
                );
                d.when_some(self.shell.clone(), |d, shell| d.child(shell))
            })
            .child(
                row()
                    .h(px(26.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(line)
                    .px_3()
                    .gap_3()
                    .text_size(px(12.))
                    .child(
                        row()
                            .id("git")
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(|s, _, w, cx| s.action(Changes, w, cx)))
                            .child(icon("git-branch"))
                            .child(branch)
                            .when(count > 0, |d| d.child(format!("· {count}"))),
                    )
                    .when(!self.roots.is_empty(), |d| {
                        d.child(
                            row()
                                .gap_1()
                                .text_color(dim)
                                .child(icon(if self.demand.as_ref().is_some_and(|d| d.indexing) {
                                    "loader"
                                } else {
                                    "check"
                                }))
                                .child(match self.demand.as_ref() {
                                    Some(d) if d.indexed => self.t(Indexed).to_string(),
                                    Some(d) if d.indexing => {
                                        if let Some((done, total)) = d.progress {
                                            format!("{} {done}/{total}", self.t(Indexing))
                                        } else {
                                            self.t(Indexing).into()
                                        }
                                    }
                                    _ => self.t(OnDemand).to_string(),
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(0xf86a39))
                            .child(state.to_string()),
                    )
                    .when_some(t, |d, t| {
                        d.child(language(&t.path).to_uppercase())
                            .child("UTF-8")
                            .child(format!("{} : {}", pos.line + 1, pos.character + 1))
                    })
                    .child(
                        row()
                            .id("locale")
                            .cursor_pointer()
                            .child(LANGS[self.lang].0.to_uppercase())
                            .on_click(cx.listener(|s, _, w, cx| s.action(Language, w, cx))),
                    ),
            )
            .when(floating, |d| {
                let size = (width - 64.).min(750.);
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x00000042))
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, w, cx| s.action(Explorer, w, cx)),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .top(px((height * 0.09).max(42.)))
                        .left(px((width - size) / 2.))
                        .w(px(size))
                        .h(px((height * 0.79).min(600.)))
                        .rounded_lg()
                        .overflow_hidden()
                        .border_1()
                        .border_color(line)
                        .shadow_lg()
                        .bg(cx.theme().background)
                        .occlude()
                        .child(self.sidebar(size + 2., cx)),
                )
            })
    }
}
