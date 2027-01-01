use super::*;
use gpui_kit::component::ActiveTheme;
use portable_pty::{Child, CommandBuilder, PtySize};
use std::io::{Read, Write};

const WIDTH: u16 = 96;
const HEIGHT: u16 = 12;
type CellRange = ((u16, u16), (u16, u16));
pub(super) struct Shell {
    selection: Option<CellRange>,
    origin: std::rc::Rc<std::cell::Cell<Point<Pixels>>>,
    pub dir: PathBuf,
    child: Box<dyn Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    _pty: Box<dyn portable_pty::MasterPty + Send>,
    parser: vt100::Parser,
    pub focus: FocusHandle,
    done: bool,
}
impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Shell {
    pub fn start(
        dir: PathBuf,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> anyhow::Result<Entity<Self>> {
        let pair = portable_pty::native_pty_system().openpty(PtySize {
            rows: HEIGHT,
            cols: WIDTH,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut cmd = CommandBuilder::new(std::env::var_os("SHELL").unwrap_or_else(|| {
            if cfg!(windows) {
                "powershell.exe".into()
            } else {
                "/bin/sh".into()
            }
        }));
        cmd.cwd(&dir);
        cmd.env("TERM", "xterm-256color");
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let child = pair.slave.spawn_command(cmd)?;
        let (sender, rx) = async_channel::bounded::<Vec<u8>>(32);
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || sender.send_blocking(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(cx.new(|cx: &mut Context<Self>| {
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            cx.spawn(async move |this, cx| {
                while let Ok(bytes) = rx.recv().await {
                    cx.background_executor()
                        .timer(Duration::from_millis(12))
                        .await;
                    if this
                        .update(cx, |s, cx| {
                            s.parser.process(&bytes);
                            for _ in 0..31 {
                                if let Ok(bytes) = rx.try_recv() {
                                    s.parser.process(&bytes)
                                } else {
                                    break;
                                }
                            }
                            cx.notify()
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = this.update(cx, |s, cx| {
                    s.done = true;
                    cx.notify()
                });
            })
            .detach();
            Self {
                selection: None,
                origin: Default::default(),
                dir,
                child,
                writer,
                _pty: pair.master,
                parser: vt100::Parser::new(
                    HEIGHT.try_into().unwrap(),
                    WIDTH.try_into().unwrap(),
                    3000,
                ),
                focus,
                done: false,
            }
        }))
    }
    fn cell_at(&self, p: Point<Pixels>) -> (u16, u16) {
        let delta = p - self.origin.get();
        let (rows, cols) = self.parser.screen().size();
        let row = (f32::from(delta.y) / 16.).floor() as u16;
        let col = (f32::from(delta.x) / 7.23).round() as u16;
        (row.min(rows.get() - 1), col.min(cols.get()))
    }
    fn ordered(&self) -> Option<CellRange> {
        self.selection.map(|(a, b)| (a.min(b), a.max(b)))
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let bytes = match k.key.as_str() {
            "c" if k.modifiers.platform || k.modifiers.control && k.modifiers.shift => {
                if let Some((a, b)) = self.ordered().filter(|(a, b)| a != b) {
                    let value = self.parser.screen().contents_between(a.0, a.1, b.0, b.1);
                    cx.write_to_clipboard(ClipboardItem::new_string(value));
                }
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            "v" if k.modifiers.platform || k.modifiers.control && k.modifiers.shift => {
                let value = cx
                    .read_from_clipboard()
                    .and_then(|c| c.text())
                    .unwrap_or_default();
                if self.parser.screen().bracketed_paste() {
                    format!("\x1b[200~{}\x1b[201~", value.replace('\x1b', "")).into_bytes()
                } else {
                    value.into_bytes()
                }
            }
            _ if k.modifiers.platform => return,
            "delete" => b"\x1b[3~".to_vec(),
            "pageup" => b"\x1b[5~".to_vec(),
            "pagedown" => b"\x1b[6~".to_vec(),
            "tab" if k.modifiers.shift => b"\x1b[Z".to_vec(),
            "up" | "down" | "right" | "left" if self.parser.screen().application_cursor() => {
                vec![
                    27,
                    b'O',
                    match k.key.as_str() {
                        "up" => b'A',
                        "down" => b'B',
                        "right" => b'C',
                        _ => b'D',
                    },
                ]
            }
            "enter" => vec![13],
            "tab" => vec![9],
            "backspace" => vec![127],
            "escape" => vec![27],
            "up" => b"\x1b[A".to_vec(),
            "down" => b"\x1b[B".to_vec(),
            "right" => b"\x1b[C".to_vec(),
            "left" => b"\x1b[D".to_vec(),
            "home" => b"\x1b[H".to_vec(),
            "end" => b"\x1b[F".to_vec(),
            "space" => vec![32],
            key if k.modifiers.control && key.len() == 1 => vec![key.as_bytes()[0] & 31],
            _ => k.key_char.clone().unwrap_or_default().into_bytes(),
        };
        self.selection = None;
        self.parser.screen_mut().set_scrollback(0);
        let _ = self.writer.write_all(&bytes);
        let _ = self.writer.flush();
        cx.stop_propagation();
        w.prevent_default()
    }
}
fn ansi_color(color: vt100::Color) -> Option<Hsla> {
    let rgb_value = match color {
        vt100::Color::Default => return None,
        vt100::Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        vt100::Color::Idx(n @ 0..=15) => [
            0x202124, 0xe46a67, 0x6abe80, 0xe5b962, 0x669bf0, 0xc588df, 0x66c7c2, 0xc2c4ca,
            0x767e87, 0xff8985, 0x93e6a5, 0xffdb87, 0x92bcff, 0xe3a1ff, 0x8eeae5, 0xffffff,
        ][n as usize],
        vt100::Color::Idx(n @ 16..=231) => {
            let x = n - 16;
            let v = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            u32::from_be_bytes([0, v(x / 36), v((x / 6) % 6), v(x % 6)])
        }
        vt100::Color::Idx(n) => u32::from(8 + 10 * (n - 232)) * 0x010101,
    };
    Some(rgb(rgb_value).into())
}
fn terminal_line(
    screen: &vt100::Screen,
    row: u16,
    width: u16,
    fg: Hsla,
    bg: Hsla,
    selection: Option<CellRange>,
) -> StyledText {
    let mut text = String::new();
    let mut highlights = vec![];
    let mut previous = HighlightStyle::default();
    let mut start = 0;
    for col in 0..width {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let (mut color, mut background_color) =
            (ansi_color(cell.fgcolor()), ansi_color(cell.bgcolor()));
        if cell.inverse() {
            (color, background_color) = (
                Some(background_color.unwrap_or(bg)),
                Some(color.unwrap_or(fg)),
            )
        }
        if selection.is_some_and(|(a, b)| a <= (row, col) && (row, col) < b) {
            background_color = Some(rgb(0x395b86).into());
            color = Some(rgb(0xffffff).into());
        }
        let style = HighlightStyle {
            color,
            background_color,
            font_weight: cell.bold().then_some(FontWeight::BOLD),
            ..Default::default()
        };
        if style != previous {
            if start < text.len() {
                highlights.push((start..text.len(), previous));
            }
            start = text.len();
            previous = style;
        }
        if cell.contents().is_empty() {
            text.push(' ')
        } else {
            text.push_str(cell.contents())
        }
    }
    if start < text.len() {
        highlights.push((start..text.len(), previous));
    }
    StyledText::new(text).with_highlights(highlights)
}
impl Render for Shell {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = ((f32::from(w.viewport_size().width) - 24.) / 7.23).clamp(32., 480.) as u16;
        let height =
            ((f32::from(w.viewport_size().height) * 0.27 - 10.) / 16.).clamp(5., 36.) as u16;
        if self.parser.screen().size() != (height.try_into().unwrap(), width.try_into().unwrap())
            && self
                ._pty
                .resize(PtySize {
                    rows: height,
                    cols: width,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .is_ok()
        {
            self.parser
                .set_size(height.try_into().unwrap(), width.try_into().unwrap());
        }
        let screen = self.parser.screen();
        let (r, c) = screen.cursor_position();
        let origin = self.origin.clone();
        div()
            .flex()
            .flex_col()
            .id("pty")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.focus.focus(w, cx);
                    let p = s.cell_at(e.position);
                    s.selection = Some((p, p));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.dragging()
                    && let Some((a, _)) = s.selection
                {
                    s.selection = Some((a, s.cell_at(e.position)));
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                s.selection = None;
                let dy: f32 = e.delta.pixel_delta(px(16.)).y.into();
                let pos = s
                    .parser
                    .screen()
                    .scrollback()
                    .saturating_add_signed((dy / 4.).round() as isize);
                s.parser.screen_mut().set_scrollback(pos);
                cx.notify();
            }))
            .relative()
            .h(px(height as f32 * 16. + 10.))
            .flex_shrink_0()
            .overflow_x_scroll()
            .border_t_1()
            .border_color(cx.theme().border)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(12.))
            .line_height(px(16.))
            .pt(px(5.))
            .pl(px(12.))
            .child(
                canvas(
                    move |bounds, _, _| origin.set(bounds.origin),
                    |_, _, _, _| {},
                )
                .absolute()
                .top(px(5.))
                .left(px(12.))
                .size(px(1.)),
            )
            .children((0..height).map(|line| {
                div().h(px(16.)).whitespace_nowrap().child(terminal_line(
                    screen,
                    line,
                    width,
                    cx.theme().foreground,
                    cx.theme().background,
                    self.ordered(),
                ))
            }))
            .when(
                self.focus.is_focused(w) && screen.scrollback() == 0 && !self.done,
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(12. + c as f32 * 7.23))
                            .top(px(5. + r as f32 * 16.))
                            .h(px(15.))
                            .w(px(2.))
                            .bg(rgb(0xff5a25)),
                    )
                },
            )
            .when(self.done, |d| {
                d.child(div().absolute().top_1().right_3().child("■"))
            })
    }
}
