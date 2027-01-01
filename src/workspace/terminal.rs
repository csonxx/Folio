use super::*;
use gpui_kit::component::ActiveTheme;
use portable_pty::{Child, CommandBuilder, PtySize};
use std::io::{Read, Write};

const WIDTH: u16 = 96;
const HEIGHT: u16 = 12;
pub(super) struct Shell {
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
        cmd.cwd(dir);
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
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let bytes = match k.key.as_str() {
            "v" if k.modifiers.platform || k.modifiers.control && k.modifiers.shift => cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default()
                .into_bytes(),
            _ if k.modifiers.platform => return,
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
fn terminal_line(screen: &vt100::Screen, row: u16, width: u16, fg: Hsla, bg: Hsla) -> StyledText {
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
        div()
            .flex()
            .flex_col()
            .id("pty")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.focus.focus(w, cx)),
            )
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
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
            .children((0..height).map(|line| {
                div().h(px(16.)).whitespace_nowrap().child(terminal_line(
                    screen,
                    line,
                    width,
                    cx.theme().foreground,
                    cx.theme().background,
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
