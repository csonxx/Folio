//! Hover is a bounded local lookup. A modified click routes through the
//! same candidate list as F12 instead of taking the first same-name match.
use super::*;
use gpui_kit::component::input::{DefinitionProvider, HoverProvider, Rope};
use lsp_types::{Hover, HoverContents, LocationLink, MarkedString, Range};
use std::rc::Rc;

struct Local {
    owner: WeakEntity<Workspace>,
    path: PathBuf,
}
impl Local {
    fn candidates(&self, rope: Rope, offset: usize, cx: &App) -> Task<anyhow::Result<Vec<Hit>>> {
        let Some(owner) = self.owner.upgrade() else {
            return Task::ready(Ok(vec![]));
        };
        let roots = owner.read(cx).roots.clone();
        let path = self.path.clone();
        let scope = roots
            .iter()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count())
            .map(|r| project(&path, r));
        let dirty = owner
            .read(cx)
            .tabs
            .iter()
            .filter(|t| {
                t.dirty
                    && t.path != path
                    && language(&t.path) == language(&path)
                    && scope.as_ref().is_some_and(|p| t.path.starts_with(p))
            })
            .map(|t| {
                (
                    t.path.clone(),
                    t.editor.as_ref().map(|e| e.read(cx).text().clone()),
                )
            })
            .collect::<Vec<_>>();
        cx.background_executor().spawn(async move {
            let src = rope.to_string();
            if word(&src, offset).0.len() > 200 {
                return Ok(vec![]);
            }
            let indices = roots
                .iter()
                .filter(|r| path.starts_with(r))
                .filter_map(|r| Index::open(r).ok())
                .collect::<Vec<_>>();
            let mut hits = definitions(&path, &src, offset, &indices)?;
            let buffers = dirty
                .into_iter()
                .filter_map(|(p, r)| {
                    let v = match r {
                        Some(r) => r.to_string(),
                        None => disk::recovered(&p).ok()??.body,
                    };
                    Some((p, v))
                })
                .collect();
            overlay(&path, &src, offset, &mut hits, &buffers);
            Ok(hits)
        })
    }
}
impl HoverProvider for Local {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let Some(range) = text.word_range(offset) else {
            return Task::ready(Ok(None));
        };
        let hits = self.candidates(text.clone(), range.start, cx);
        let range = Range::new(
            text.offset_to_position(range.start),
            text.offset_to_position(range.end),
        );
        cx.background_executor().spawn(async move {
            let items = hits
                .await?
                .iter()
                .take(5)
                .map(|h| format!("{}   {}:{}", h.detail, base(&h.path), h.line + 1))
                .collect::<Vec<_>>();
            if items.is_empty() {
                return Ok(None);
            }
            Ok(Some(Hover {
                contents: HoverContents::Scalar(MarkedString::String(items.join("\n\n"))),
                range: Some(range),
            }))
        })
    }
}
impl DefinitionProvider for Local {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let Some(range) = text.word_range(offset) else {
            return Task::ready(Ok(vec![]));
        };
        // Resolve only on click, including when the symbol has never been indexed.
        let target = Range::new(
            text.offset_to_position(range.start),
            text.offset_to_position(range.end),
        );
        Task::ready(
            "folio:definition"
                .parse()
                .map(|target_uri| {
                    vec![LocationLink {
                        origin_selection_range: Some(target),
                        target_uri,
                        target_range: target,
                        target_selection_range: target,
                    }]
                })
                .map_err(Into::into),
        )
    }
}
pub(super) fn attach(editor: &mut EditorState, weak: WeakEntity<Workspace>, path: PathBuf) {
    let provider = Rc::new(Local {
        owner: weak.clone(),
        path: path.clone(),
    });
    editor.lsp_mut().hover_provider = Some(provider.clone());
    editor.lsp_mut().definition_provider = Some(provider);
    editor.lsp_mut().show_document = Some(Rc::new(move |params, w, cx| {
        let Some(pos) = params.selection.map(|r| r.start) else {
            return false;
        };
        let weak = weak.clone();
        let path = path.clone();
        w.defer(cx, move |w, cx| {
            let _ = weak.update(cx, |s, cx| {
                let Some(i) = s.tabs.iter().position(|t| t.path == path) else {
                    return;
                };
                s.select(i, w, cx);
                s.tabs[i]
                    .editor()
                    .update(cx, |e, cx| e.set_cursor_position(pos, w, cx));
                s.action(Definition, w, cx)
            });
        });
        true
    }));
}

pub(super) fn overlay(
    path: &Path,
    src: &str,
    at: usize,
    hits: &mut Vec<Hit>,
    buffers: &HashMap<PathBuf, String>,
) {
    if buffers.is_empty() {
        return;
    }
    let (name, start) = word(src, at);
    let known = hits
        .iter()
        .map(|h| (h.path.clone(), h.label.clone()))
        .collect::<HashMap<_, _>>();
    let selector = src[..start].trim_end().ends_with('.');
    let mut paths: Vec<_> = buffers
        .iter()
        .filter(|(p, _)| p.as_path() != path && language(p) == language(path))
        .collect();
    paths.sort_by_key(|(p, _)| *p);
    hits.retain(|h| h.path == path || !buffers.contains_key(&h.path));
    for (p, body) in paths {
        let bound = known.get(p);
        if bound.is_none()
            && !known.is_empty()
            && !(language(path) == "go"
                && selector
                && known.keys().any(|h| h.parent() == p.parent()))
        {
            continue;
        }
        let term = bound.map(String::as_str).unwrap_or(name);
        hits.extend(symbols(p, body).into_iter().filter(|h| h.label == term));
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn dirty_siblings() {
    let mut hits = vec![];
    let src = "package a\nfunc F(){Get()}";
    let mut buffers = HashMap::new();
    for p in ["b.go", "c.go"] {
        buffers.insert(PathBuf::from(p), "package a\nfunc Get(){}".into());
    }
    overlay(
        Path::new("a.go"),
        src,
        src.find("Get").unwrap(),
        &mut hits,
        &buffers,
    );
    assert_eq!(hits.len(), 2);
    buffers.insert(PathBuf::from("b.go"), "package a\nfunc Renamed(){}".into());
    overlay(
        Path::new("a.go"),
        src,
        src.find("Get").unwrap(),
        &mut hits,
        &buffers,
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, Path::new("c.go"));
}
