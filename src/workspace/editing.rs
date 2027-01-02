use super::*;
use gpui_kit::component::input::TabSize;

// Read only indentation settings. Never rewrite an existing document at open.
pub(super) fn indentation(path: &Path, lang: &str) -> TabSize {
    let default = match lang {
        "go" => TabSize {
            tab_size: 4,
            hard_tabs: true,
        },
        "rust" | "python" => TabSize {
            tab_size: 4,
            hard_tabs: false,
        },
        _ => TabSize::default(),
    };
    let mut configs = Vec::new();
    for dir in path.ancestors().skip(1) {
        let p = dir.join(".editorconfig");
        if !p
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024)
        {
            continue;
        }
        let Ok(text) = fs::read_to_string(p) else {
            continue;
        };
        let root = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .take_while(|s| !s.starts_with('['))
            .any(|s| {
                s.split_once('=').is_some_and(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("root") && v.trim().eq_ignore_ascii_case("true")
                })
            });
        configs.push((dir, text));
        if root {
            break;
        }
    }
    let mut hard = default.hard_tabs;
    let mut size = None;
    let mut width = None;
    for (dir, text) in configs.into_iter().rev() {
        let mut active = false;
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if let Some(pattern) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let target = if pattern.contains('/') {
                    path.strip_prefix(dir).unwrap_or(path)
                } else {
                    Path::new(base(path))
                };
                active = globset::GlobBuilder::new(pattern.trim_start_matches('/'))
                    .literal_separator(true)
                    .build()
                    .is_ok_and(|g| g.compile_matcher().is_match(target));
            } else if active && let Some((k, v)) = line.split_once('=') {
                let v = v.trim().to_ascii_lowercase();
                let n = v.parse::<usize>().ok().filter(|n| (1..=16).contains(n));
                match k.trim().to_ascii_lowercase().as_str() {
                    "indent_style" => {
                        hard = match v.as_str() {
                            "space" => false,
                            "tab" => true,
                            "unset" => default.hard_tabs,
                            _ => hard,
                        }
                    }
                    "indent_size" => size = n,
                    "tab_width" => width = n,
                    _ => {}
                }
            }
        }
    }
    TabSize {
        tab_size: if hard { width.or(size) } else { size.or(width) }.unwrap_or(default.tab_size),
        hard_tabs: hard,
    }
}

fn transform(s: &str, cmd: Msg) -> String {
    match cmd {
        Uppercase => s.to_uppercase(),
        Lowercase => s.to_lowercase(),
        _ => {
            let mut lines = s.split_terminator('\n').collect::<Vec<_>>();
            match cmd {
                SortLines => lines.sort_unstable(),
                UniqueLines => {
                    let mut seen = HashSet::new();
                    lines.retain(|&v| seen.insert(v));
                }
                TrimLines => lines
                    .iter_mut()
                    .for_each(|v| *v = v.trim_end_matches([' ', '\t'])),
                _ => return s.to_owned(),
            }
            let mut out = lines.join("\n");
            if s.ends_with('\n') {
                out.push('\n');
            }
            out
        }
    }
}
impl Workspace {
    pub(super) fn transform_selection(&mut self, cmd: Msg, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.current().filter(|t| !t.large) else {
            return;
        };
        let editor = t.editor().clone();
        let e = editor.read(cx);
        let mut range = e.selected_range();
        if range.is_empty() {
            if cmd != TrimLines {
                self.info = self.t(SelectText).into();
                self.refocus(w, cx);
                return;
            }
            range = 0..e.text().len();
        }
        let body = e.value();
        let Some(input) = body.get(range.clone()) else {
            return;
        };
        let value = transform(input, cmd);
        if input != value {
            t.track.checkpoint(&t.path, cmd, &t.body(cx));
            let selection = range.start..range.start + value.len();
            editor.update(cx, |e, cx| {
                e.replace_ranges([(range, value)], w, cx);
                e.set_selected_range(selection, cx);
                e.focus(w, cx);
            });
        } else {
            self.refocus(w, cx);
        }
    }
}

#[core::prelude::v1::test]
fn editorconfig_overrides_and_transformations() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        root.path().join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 3\n[src/*.{go,py}]\nindent_size=5",
    )
    .unwrap();
    fs::write(
        src.join(".editorconfig"),
        "[*.go]\nindent_style = tab\ntab_width=8",
    )
    .unwrap();
    assert_eq!(indentation(&src.join("m.py"), "python").tab_size, 5);
    let go = indentation(&src.join("a.go"), "go");
    assert!(go.hard_tabs && go.tab_size == 8);
    assert_eq!(indentation(&src.join("a.rs"), "rust").tab_size, 3);
    assert_eq!(transform("b\nα\nb\n", UniqueLines), "b\nα\n");
    assert_eq!(transform("z\nx", SortLines), "x\nz");
    assert_eq!(transform("a \t\n \n", TrimLines), "a\n\n");
    assert_eq!(transform("straße", Uppercase), "STRASSE");
}

// Move a bookmark only when its original text identifies the shifted line.
// On ambiguous edits keep the prior context in the bookmark menu.
pub(super) fn move_marks(
    marks: &mut [Hit],
    path: &Path,
    text: &gpui_kit::component::input::Rope,
    previous: usize,
) {
    let lines = text.lines_len();
    for mark in marks
        .iter_mut()
        .filter(|m| m.path == path && !m.detail.is_empty())
    {
        let shifted = mark
            .line
            .saturating_add_signed(lines as isize - previous as isize);
        let matches = |n: usize| {
            n < lines
                && text
                    .slice_line(n)
                    .chars()
                    .take(160)
                    .collect::<String>()
                    .trim()
                    == mark.detail
        };
        if !matches(mark.line) && matches(shifted) {
            mark.line = shifted
        }
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn bookmark_tracks_context() {
    use gpui_kit::component::input::Rope;
    let p = Path::new("x.py");
    let mut m = [Hit {
        line: 1,
        detail: "def watch():".into(),
        ..Hit::file(p.to_owned())
    }];
    move_marks(&mut m, p, &Rope::from("a\nb\nc\ndef watch():\n body"), 3);
    assert_eq!(m[0].line, 3);
    move_marks(&mut m, p, &Rope::from("a\ndef watch():\n body"), 5);
    assert_eq!(m[0].line, 1);
    move_marks(&mut m, p, &Rope::from("a\nb\nc"), 3);
    assert_eq!(m[0].detail, "def watch():");
}
