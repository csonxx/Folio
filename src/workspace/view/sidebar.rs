use super::*;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};

pub(super) struct Resize;
struct Moving(PathBuf);
struct DragLabel(String);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .py_1()
            .px_2()
            .rounded_sm()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.0.clone())
    }
}

impl Workspace {
    pub(super) fn rail(&self, cx: &Context<Self>) -> impl IntoElement {
        let button = |m: Msg, glyph: &'static str| {
            let active = self.sidebar
                && (self.mode == m || (m == Search && matches!(self.mode, Files | Symbols)));
            let name = self.t(if m == Search { SearchPanel } else { m });
            let key = SHORTCUTS
                .iter()
                .find(|(cmd, _)| *cmd == m)
                .map(|(m, k)| self.shortcut(*m, k))
                .unwrap_or_default();
            let accent = rgb(if self.light { 0xc84412 } else { 0xff733d });
            row()
                .id(("rail", m as usize))
                .size(px(44.))
                .justify_center()
                .relative()
                .cursor_pointer()
                .hover(|d| d.bg(rgba(0x868b971a)))
                .when(active, |d| {
                    d.child(div().absolute().left_0().w(px(2.)).h(px(27.)).bg(accent))
                })
                .child(icon(glyph).size(px(21.)).text_color(if active {
                    accent
                } else if self.light {
                    rgb(0x535860)
                } else {
                    rgb(0xa7abb5)
                }))
                .tooltip(move |w, cx| Tooltip::new(format!("{name}  {key}")).build(w, cx))
                .on_click(cx.listener(move |s, _, w, cx| s.toggle_panel(m, w, cx)))
        };
        col()
            .w(px(44.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(if self.light { 0xf0f1f4 } else { 0x131519 }))
            .border_r_1()
            .border_color(cx.theme().border)
            .child(button(Explorer, "files"))
            .child(button(Search, "search"))
            .child(button(Changes, "git-branch"))
            .child(button(Favorites, "star"))
            .child(div().flex_1())
            .child(button(Settings, "settings"))
    }
    pub(super) fn resize_side(&mut self, x: Pixels, w: &Window, cx: &mut Context<Self>) {
        let max = (f32::from(w.viewport_size().width) - 390.).clamp(180., 650.);
        self.tree.width = (f32::from(x) - 44.).clamp(180., max);
        cx.notify()
    }
    pub(super) fn divider(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("resize-explorer")
            .h_full()
            .w(px(8.))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .child(div().h_full().w_px().bg(cx.theme().border))
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|d| d.bg(rgba(0xfe672a44)))
            .on_drag(Resize, |_, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| EmptyView)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    if e.click_count == 2 {
                        s.tree.width = 250.;
                        cx.notify();
                    }
                }),
            )
    }
    pub(super) fn explorer_heading(&self, cx: &Context<Self>) -> impl IntoElement {
        let button = |m: Msg, glyph: &'static str| {
            let label = self.t(m);
            row()
                .id(("explorer-tool", m as usize))
                .size(px(24.))
                .justify_center()
                .cursor_pointer()
                .rounded_sm()
                .hover(|d| d.bg(rgba(0x87878930)))
                .child(icon(glyph).text_color(cx.theme().foreground))
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                .on_click(cx.listener(move |s, _, w, cx| {
                    if matches!(m, New | NewFolder) {
                        let dir = s
                            .tree
                            .target
                            .clone()
                            .filter(|p| p.is_dir())
                            .or_else(|| s.root());
                        if let Some(dir) = dir {
                            s.tree_action(m, &dir, w, cx)
                        } else {
                            s.action(Open, w, cx);
                        }
                    } else {
                        s.action(m, w, cx);
                    }
                }))
        };
        row()
            .h(px(37.))
            .pl_3()
            .pr_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.t(Explorer)),
            )
            .when(!self.roots.is_empty(), |d| {
                d.child(button(New, "file-plus"))
                    .child(button(NewFolder, "folder-plus"))
            })
            .child(button(Open, "folder-input"))
            .when(!self.roots.is_empty(), |d| {
                d.child(button(Collapse, "chevrons-down-up"))
            })
    }
    fn tree_row(&self, i: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let item = self.rows.get(i)?;
        let root = item.depth == 0;
        let dir = item.dir;
        let p = &item.path;
        let open = self.expanded.contains(p);
        let active = self.current().is_some_and(|t| t.path == *p);
        let favorite = self.tree.favorites.contains(p);
        let status = self
            .roots
            .iter()
            .filter_map(|r| self.snapshots.get(r))
            .find_map(|s| s.marks.get(p))
            .copied();
        let color = match status {
            Some('A' | '?') => {
                if self.light {
                    0x237947
                } else {
                    0x75cd99
                }
            }
            Some('U' | 'D') => 0xee6464,
            _ => {
                if self.light {
                    0xac5800
                } else {
                    0xeeb174
                }
            }
        };
        let star = if favorite { Unstar } else { Star };
        let name = if root {
            item.label.to_uppercase()
        } else {
            let budget =
                (((self.tree.width - 72. - item.depth as f32 * 15.) / 7.3) as usize).max(9);
            let len = item.label.chars().count();
            if !dir && len > budget {
                let tail = budget / 2;
                format!(
                    "{}…{}",
                    item.label
                        .chars()
                        .take(budget - tail - 1)
                        .collect::<String>(),
                    item.label.chars().skip(len - tail).collect::<String>()
                )
            } else {
                item.label.clone()
            }
        };
        let path = p.clone();
        let drag = p.clone();
        let dest = p.clone();
        let group = SharedString::from(format!("file-{i}"));
        let label = p.display().to_string();
        let d = row()
            .id(("entry", i))
            .group(group.clone())
            .w_full()
            .h(px(26.))
            .relative()
            .cursor_pointer()
            .pl(px(if root {
                7.
            } else {
                10. + (item.depth - 1) as f32 * 15.
            }))
            .pr_1()
            .gap(px(4.))
            .when(root, |d| {
                d.bg(rgb(if self.light { 0xe8eaf0 } else { 0x202228 }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(11.5))
            })
            .when(active, |d| {
                d.bg(rgb(if self.light { 0xdde2ec } else { 0x30333b }))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .h_full()
                            .w(px(2.))
                            .bg(rgb(0xff692e)),
                    )
            })
            .hover(|d| d.bg(rgba(0x888e9c28)))
            .children((1..item.depth).map(|level| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(16. + (level - 1) as f32 * 15.))
                    .w_px()
                    .bg(rgba(0x9298a432))
            }))
            .when_else(
                dir,
                |d| {
                    d.child(
                        icon(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .size(px(13.))
                        .text_color(cx.theme().foreground),
                    )
                    .when(!root, |d| {
                        d.child(
                            icon(if open { "folder-open" } else { "folder" })
                                .size(px(16.))
                                .text_color(rgb(if self.light { 0x336da6 } else { 0x7bb2dd })),
                        )
                    })
                },
                |d| {
                    d.child(div().w(px(12.)).flex_shrink_0())
                        .child(file_icon(p))
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(status.is_some(), |d| d.text_color(rgb(color)))
                    .child(name),
            )
            .when_some(status, |d, mark| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(color))
                        .child(mark.to_string()),
                )
            })
            .child(
                row()
                    .id(("quick", i))
                    .size(px(20.))
                    .justify_center()
                    .flex_shrink_0()
                    .rounded_sm()
                    .when(!favorite, |d| {
                        d.opacity(0.).group_hover(group, |d| d.opacity(1.))
                    })
                    .hover(|d| d.bg(rgba(0x90949e38)))
                    .child(
                        icon("star")
                            .size(px(13.))
                            .when(favorite, |d| d.text_color(rgb(0xf5ab48))),
                    )
                    .tooltip({
                        let tip = self.t(star);
                        move |w, cx| Tooltip::new(tip).build(w, cx)
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.tree_action(star, &path, w, cx)
                    })),
            )
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
            .when(!root, |d| {
                d.on_drag(Moving(drag), |m, _, _, cx| {
                    cx.new(|_| DragLabel(base(&m.0).into()))
                })
            })
            .when(dir, |d| {
                d.drag_over::<Moving>(|style, _, _, _| style.bg(rgba(0x559ddd35)))
                    .on_drop(cx.listener(move |s, m: &Moving, w, cx| {
                        if let Some(name) = m.0.file_name() {
                            s.relocate(&m.0, Some(dest.join(name)), w, cx);
                        }
                    }))
            })
            .on_click(cx.listener({
                let p = p.clone();
                move |s, event: &ClickEvent, w, cx| {
                    s.tree.edit = None;
                    if dir {
                        s.tree.target = Some(p.clone());
                        if !s.expanded.remove(&p) {
                            s.expanded.insert(p.clone());
                        }
                        s.rescan(&p);
                        s.rebuild();
                    } else {
                        let existing = s.tabs.iter().any(|t| t.path == p);
                        let previous = s.transient.clone();
                        s.open(Hit::file(p.clone()), false, w, cx);
                        if s.current().is_some_and(|t| t.path == p) {
                            if !existing {
                                if let Some(i) = s.tabs.iter().position(|t| {
                                    Some(&t.path) == previous.as_ref()
                                        && !t.dirty
                                        && !t.conflict
                                        && !s.pins.contains(&t.path)
                                        && s.secondary.as_ref() != Some(&t.path)
                                }) {
                                    s.close(i, w, cx)
                                }
                                s.transient = Some(p.clone());
                            }
                            if event.click_count() >= 2 {
                                s.transient = None
                            }
                        }
                        s.persist(cx);
                    }
                    cx.notify();
                }
            }));
        let weak = cx.weak_entity();
        let lang = self.lang;
        let path = p.clone();
        Some(
            d.context_menu(move |menu, _, _| {
                let entry = |m: Msg| {
                    let weak = weak.clone();
                    let p = path.clone();
                    PopupMenuItem::new(m.get(lang)).on_click(move |_, w, cx| {
                        let weak = weak.clone();
                        let p = p.clone();
                        w.defer(cx, move |w, cx| {
                            let _ = weak.update(cx, |s, cx| s.tree_action(m, &p, w, cx));
                        });
                    })
                };
                let menu = if dir {
                    menu.item(entry(New)).item(entry(NewFolder))
                } else {
                    menu.item(entry(File))
                };
                let menu = menu
                    .item(entry(star))
                    .separator()
                    .item(entry(CopyPath))
                    .item(entry(CopyRelative))
                    .item(entry(Reveal))
                    .separator();
                if root {
                    menu.item(entry(Compact)).item(entry(Remove))
                } else {
                    menu.item(entry(Rename)).item(entry(Trash))
                }
            })
            .into_any_element(),
        )
    }
    pub(super) fn explorer(&self, cx: &Context<Self>) -> impl IntoElement {
        let dim = cx.theme().muted_foreground;
        let open = self.tree.outline_open;
        col()
            .h_full()
            .flex_1()
            .overflow_hidden()
            .child(self.explorer_heading(cx))
            .when_some(self.tree.edit.as_ref(), |d, (m, p)| {
                d.child(
                    col()
                        .px_2()
                        .py_1()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            row()
                                .justify_between()
                                .child(div().truncate().text_size(px(12.)).child(format!(
                                    "{}  ·  {}",
                                    self.t(*m),
                                    base(p)
                                )))
                                .child(
                                    row()
                                        .id("abort-edit")
                                        .size(px(20.))
                                        .cursor_pointer()
                                        .child(icon("x"))
                                        .on_click(cx.listener(|s, _, w, cx| {
                                            s.tree.edit = None;
                                            s.refocus(w, cx);
                                            cx.notify()
                                        })),
                                ),
                        )
                        .child(Input::new(&self.tree.name)),
                )
            })
            .when(self.roots.is_empty(), |d| {
                d.child(
                    row()
                        .id("open-root")
                        .mx_3()
                        .mt_3()
                        .h(px(28.))
                        .justify_center()
                        .cursor_pointer()
                        .rounded_sm()
                        .bg(rgba(0x858a9824))
                        .hover(|d| d.bg(rgba(0x858a9840)))
                        .gap_2()
                        .child(icon("folder-open"))
                        .child(self.t(Open))
                        .on_click(cx.listener(|s, _, w, cx| s.action(Open, w, cx))),
                )
            })
            .child(
                uniform_list(
                    "project-tree",
                    self.rows.len(),
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        range.filter_map(|i| s.tree_row(i, cx)).collect()
                    }),
                )
                .track_scroll(&self.tree.scroll)
                .flex_1()
                .min_h_0(),
            )
            .child(
                row()
                    .id("outline-toggle")
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .h(px(30.))
                    .flex_shrink_0()
                    .gap_1()
                    .px_2()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(0x88888820)))
                    .child(icon(if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    }))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t(Outline).to_uppercase()),
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.tree.outline_open = !s.tree.outline_open;
                        s.refresh_outline(cx);
                        s.persist(cx);
                        cx.notify();
                    })),
            )
            .when(open, |d| {
                d.child(
                    col()
                        .h(px(146.))
                        .flex_shrink_0()
                        .when(self.tree.outline.is_empty(), |d| {
                            d.child(div().px_3().text_color(dim).child(self.t(Msg::Empty)))
                        })
                        .child(
                            uniform_list(
                                "outline-entries",
                                self.tree.outline.len(),
                                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                                    range
                                        .filter_map(|i| {
                                            let h = s.tree.outline.get(i)?.clone();
                                            let tip = h.detail.clone();
                                            Some(
                                                row()
                                                    .id(("outline-row", i))
                                                    .w_full()
                                                    .gap_2()
                                                    .h(px(24.))
                                                    .px_3()
                                                    .cursor_pointer()
                                                    .hover(|d| d.bg(rgba(0x88888822)))
                                                    .child(
                                                        icon("box")
                                                            .size(px(13.))
                                                            .text_color(rgb(0xb099e4)),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .truncate()
                                                            .child(h.label.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(dim)
                                                            .child((h.line + 1).to_string()),
                                                    )
                                                    .tooltip(move |w, cx| {
                                                        Tooltip::new(tip.clone()).build(w, cx)
                                                    })
                                                    .on_click(cx.listener(move |s, _, w, cx| {
                                                        if let Some(t) = s.current() {
                                                            s.back.push(t.location(cx));
                                                            s.forward.clear();
                                                        }
                                                        s.open(h.clone(), true, w, cx);
                                                        s.persist(cx);
                                                    })),
                                            )
                                        })
                                        .collect()
                                }),
                            )
                            .flex_1(),
                        ),
                )
            })
    }
}
