use gpui::{AssetSource, SharedString};
use gpui_kit::assets::AllAssets;
use std::borrow::Cow;

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "icons/lang-go.svg" => include_bytes!("../assets/filetypes/go.svg"),
            "icons/lang-dart.svg" => include_bytes!("../assets/filetypes/dart.svg"),
            "icons/lang-python.svg" => include_bytes!("../assets/filetypes/python.svg"),
            _ => return AllAssets.load(path),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        AllAssets.list(path)
    }
}
