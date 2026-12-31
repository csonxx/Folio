//! Hover is a bounded local lookup. A modified click routes through the
//! same candidate list as F12 instead of taking the first same-name match.
use super::*;
use gpui_kit::component::input::{DefinitionProvider, HoverProvider, Rope};
use lsp_types::{Hover, HoverContents, LocationLink, MarkedString, Range};
use std::rc::Rc;

struct Local {
    owner: WeakEntity<Workspace>,
    lang: &'static str,
}
impl Local {
    fn candidates(&self, word: String, cx: &App) -> Task<anyhow::Result<Vec<Hit>>> {
        let Some(owner) = self.owner.upgrade() else {
            return Task::ready(Ok(vec![]));
        };
        let roots = owner.read(cx).roots.clone();
        let lang = self.lang;
        cx.background_executor().spawn(async move {
            let mut hits = vec![];
            if word.is_empty() || word.len() > 200 {
                return Ok(hits);
            }
            for r in roots {
                if let Ok(idx) = Index::open(&r) {
                    hits.extend(
                        idx.find(&word, true)?
                            .into_iter()
                            .filter(|h| language(&h.path) == lang)
                            .take(5),
                    )
                }
                if hits.len() >= 5 {
                    break;
                }
            }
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
        let hits = self.candidates(text.slice(range.clone()).to_string(), cx);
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
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let Some(range) = text.word_range(offset) else {
            return Task::ready(Ok(vec![]));
        };
        let hits = self.candidates(text.slice(range.clone()).to_string(), cx);
        let target = Range::new(
            text.offset_to_position(range.start),
            text.offset_to_position(range.end),
        );
        cx.background_executor().spawn(async move {
            if hits.await?.is_empty() {
                return Ok(vec![]);
            }
            Ok(vec![LocationLink {
                origin_selection_range: Some(target),
                target_uri: "folio:definition".parse()?,
                target_range: target,
                target_selection_range: target,
            }])
        })
    }
}
pub(super) fn attach(
    editor: &mut EditorState,
    lang: &'static str,
    weak: WeakEntity<Workspace>,
    path: PathBuf,
) {
    let provider = Rc::new(Local {
        owner: weak.clone(),
        lang,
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
                    .editor
                    .update(cx, |e, cx| e.set_cursor_position(pos, w, cx));
                s.action(Definition, w, cx)
            });
        });
        true
    }));
}
