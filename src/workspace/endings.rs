// Only mixed files need an alignment baseline. Match unchanged lines even
// after insertions and preserve paired replacements' original terminators.
#[derive(Default, Clone)]
pub(super) enum Endings {
    #[default]
    Lf,
    CrLf,
    Mixed(std::sync::Arc<str>),
}
impl Endings {
    pub fn detect(s: &str) -> Self {
        if !s.contains("\r\n") {
            return Self::Lf;
        }
        if s.split_inclusive('\n')
            .any(|l| l.ends_with('\n') && !l.ends_with("\r\n"))
        {
            Self::Mixed(s.into())
        } else {
            Self::CrLf
        }
    }
    pub fn encode(&self, text: String) -> String {
        let raw = match self {
            Self::Lf => return text,
            Self::CrLf => return text.replace("\r\n", "\n").replace('\n', "\r\n"),
            Self::Mixed(v) => v,
        };
        let old = raw.replace("\r\n", "\n");
        let text = text.replace("\r\n", "\n");
        if text == old {
            return raw.to_string();
        }
        let endings = raw
            .split_inclusive('\n')
            .map(|s| s.ends_with("\r\n"))
            .collect::<Vec<_>>();
        let mut out = String::with_capacity(text.len());
        let mut lines = text.split_inclusive('\n');
        let diff = similar::TextDiff::configure()
            .timeout(std::time::Duration::from_millis(30))
            .diff_lines(&old, &text);
        for op in diff.ops() {
            let before = op.old_range();
            for i in 0..op.new_range().len() {
                let Some(s) = lines.next() else { break };
                let use_cr = endings
                    .get(before.start + i.min(before.len().saturating_sub(1)))
                    .or_else(|| endings.last())
                    .copied()
                    .unwrap_or(false);
                if use_cr && let Some(line) = s.strip_suffix('\n') {
                    out.push_str(line);
                    out.push_str("\r\n")
                } else {
                    out.push_str(s)
                }
            }
        }
        out
    }
}
#[test]
fn preserve_unchanged_lines() {
    let e = Endings::detect("a\r\nb\nc\r\n");
    assert_eq!(e.encode("xa\nb\nc\n".into()), "xa\r\nb\nc\r\n");
    assert_eq!(e.encode("a\nx\nb\nc\n".into()), "a\r\nx\nb\nc\r\n");
    assert_eq!(e.encode("b\nc\n".into()), "b\nc\r\n");
}
