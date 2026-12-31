use super::commands::*;
use super::*;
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
    let (label, color) = match language(path) {
        "go" => ("go", 0x5ab9ed),
        "python" => ("py", 0xffce71),
        "rust" => ("rs", 0xff9865),
        "dart" => ("◆", 0x4bc5eb),
        "javascript" => ("JS", 0xf3df69),
        "typescript" | "tsx" => ("TS", 0x63a7fc),
        "json" => ("{}", 0xe3ba74),
        "markdown" => ("M", 0x7fa6e9),
        _ => ("", 0x999999),
    };
    row().w(px(19.)).flex_shrink_0().justify_center().when_else(
        label.is_empty(),
        |d| d.child(icon("file")),
        |d| {
            d.text_color(rgb(color))
                .font_weight(FontWeight::BOLD)
                .text_size(px(11.))
                .child(label)
        },
    )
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
            .id(glyph)
            .justify_center()
            .size(px(27.))
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|d| d.bg(rgba(0x88888830)))
            .child(icon(glyph).text_color(cx.theme().foreground))
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(move |s, _, w, cx| s.action(m, w, cx)))
    }
    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let mode = self.mode;
        let line = cx.theme().border;
        let dim = cx.theme().muted_foreground;
        let n = if mode == Explorer {
            self.rows.len()
        } else {
            self.hits.len()
        };
        col()
            .flex_shrink_0()
            .h_full()
            .w(px(if mode == Explorer { 236. } else { 326. }))
            .border_r_1()
            .border_color(line)
            .child(
                row()
                    .h(px(37.))
                    .px_2()
                    .flex_shrink_0()
                    .justify_between()
                    .child(
                        div()
                            .pl_1()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t(mode).to_uppercase()),
                    )
                    .child(if mode == Explorer {
                        row()
                            .child(self.button(New, "file-plus", cx))
                            .child(self.button(Open, "folder-plus", cx))
                    } else {
                        row().child(self.button(Explorer, "x", cx))
                    }),
            )
            .when(filterable(mode), |d| {
                d.child(div().px_2().pb_2().child(Input::new(&self.query)))
            })
            .when(n == 0 && mode != Explorer, |d| {
                d.child(div().p_3().text_color(dim).child(self.t(if self.busy {
                    Loading
                } else {
                    Msg::Empty
                })))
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
                                if mode == Explorer {
                                    let item = s.rows.get(i)?.clone();
                                    let is_open = s.expanded.contains(&item.path);
                                    let selected = s.current().is_some_and(|t| t.path == item.path);
                                    let label = base(&item.path).to_string();
                                    let dir = item.dir;
                                    let p = item.path;
                                    Some(
                                        d.h(px(25.))
                                            .pl(px(10. + item.depth as f32 * 15.))
                                            .when(selected, |d| d.bg(rgb(bg)))
                                            .when_else(
                                                dir,
                                                |d| {
                                                    d.child(icon(if is_open {
                                                        "chevron-down"
                                                    } else {
                                                        "chevron-right"
                                                    }))
                                                    .child(icon(if is_open {
                                                        "folder-open"
                                                    } else {
                                                        "folder"
                                                    }))
                                                },
                                                |d| d.child(div().w(px(14.))).child(file_icon(&p)),
                                            )
                                            .child(div().truncate().child(label))
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                if dir {
                                                    if !s.expanded.remove(&p) {
                                                        s.expanded.insert(p.clone());
                                                    }
                                                    s.rebuild();
                                                } else {
                                                    s.open(Hit::file(p.clone()), false, w, cx);
                                                    s.persist(cx);
                                                }
                                                cx.notify();
                                            })),
                                    )
                                } else {
                                    let h = s.hits.get(i)?;
                                    let compact =
                                        matches!(mode, Language | Commands | Changes | Branches);
                                    let desc = if compact {
                                        h.detail.clone()
                                    } else {
                                        let rel = relative_path(&h.path, &s.roots);
                                        if matches!(mode, Files | Remove | Worktrees) {
                                            rel
                                        } else {
                                            format!("{}:{}  {}", rel, h.line + 1, h.detail)
                                        }
                                    };
                                    Some(
                                        d.h(px(if compact { 30. } else { 46. }))
                                            .when(s.selected == i, |d| d.bg(rgb(bg)))
                                            .child(
                                                col()
                                                    .flex_1()
                                                    .when(compact, |d| {
                                                        d.flex_row()
                                                            .items_center()
                                                            .justify_between()
                                                    })
                                                    .child(div().truncate().child(h.label.clone()))
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(11.))
                                                            .text_color(dim)
                                                            .child(desc),
                                                    ),
                                            )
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
    fn pane(&self, i: usize, cx: &App) -> impl IntoElement {
        let t = &self.tabs[i];
        let rel = relative_path(&t.path, &self.roots).replace(std::path::MAIN_SEPARATOR, "   ›   ");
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
                    .child(div().truncate().child(rel)),
            )
            .child(
                div()
                    .id(("buffer", i))
                    .flex_1()
                    .min_h_0()
                    .pt_1()
                    .overflow_hidden()
                    .child(
                        Editor::new(&t.editor)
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
                            .child(file_icon(&t.path))
                            .child(base(&t.path).to_string())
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
                    })),
            )
            .child(self.button(Outline, "list-tree", cx))
            .child(self.button(Diff, "file-diff", cx))
            .child(self.button(Split, "columns-2", cx))
    }
}
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = cx.theme().border;
        let dim = cx.theme().muted_foreground;
        let root = self.root();
        let repo = root.as_deref().map(base).unwrap_or("Folio").to_string();
        let branch = root
            .as_ref()
            .and_then(|p| self.snapshots.get(p))
            .map(|s| s.branch.clone())
            .unwrap_or_default();
        let count: usize = self.snapshots.values().map(|s| s.changes.len()).sum();
        let t = self.current();
        let pos = t
            .map(|t| t.editor.read(cx).cursor_position())
            .unwrap_or_default();
        let state = if t.is_some_and(|t| t.conflict) {
            self.t(Conflict)
        } else if t.is_some_and(|t| t.large) {
            self.t(Large)
        } else {
            &self.info
        };
        let side = self
            .secondary
            .as_ref()
            .and_then(|p| self.tabs.iter().position(|t| &t.path == p));
        let main = if side == self.active && side.is_some() && self.tabs.len() > 1 {
            (0..self.tabs.len()).find(|i| Some(*i) != side)
        } else {
            self.active
        };
        col()
            .size_full()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::handle))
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
                    .child(self.button(Symbols, "braces", cx))
                    .child(self.button(Search, "search", cx))
                    .child(self.button(Terminal, "terminal", cx))
                    .child(self.button(Language, "languages", cx))
                    .child(self.button(Commands, "settings-2", cx)),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(self.sidebar, |d| d.child(self.sidebar(cx)))
                    .child(col().h_full().flex_1().overflow_hidden().when_else(
                        main.is_some(),
                        |d| {
                            d.child(self.tabs(cx)).child(
                                row()
                                    .flex_1()
                                    .min_h_0()
                                    .child(self.pane(main.unwrap(), cx))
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
                                                        .child(self.button(Split, "circle-x", cx)),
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
            .when(self.terminal_visible, |d| {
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
                                .child(icon(if self.roots.len() == self.ready.len() {
                                    "check"
                                } else {
                                    "loader"
                                }))
                                .child(self.t(if self.roots.len() == self.ready.len() {
                                    Indexed
                                } else {
                                    Indexing
                                })),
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
    }
}
