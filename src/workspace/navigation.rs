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
            definitions(&path, &src, offset, &indices)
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
