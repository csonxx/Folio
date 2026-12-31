mod cli;
mod disk;
#[cfg(feature = "desktop")]
mod filetypes;
mod index;
mod locale;
mod lsp;
#[cfg(feature = "desktop")]
mod workspace;

#[cfg(feature = "desktop")]
use gpui::*;
#[cfg(feature = "desktop")]
use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
fn main() -> anyhow::Result<()> {
    #[cfg(feature = "desktop")]
    if std::env::args_os().nth(1).is_some_and(|a| a == "--smoke") {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        index::DATA_OVERRIDE.set(root.join("data")).unwrap();
        let project = root.join("sample");
        std::fs::create_dir(&project)?;
        std::fs::create_dir(project.join("nested"))?;
        let deferred = project.join("nested/other.go");
        std::fs::write(&deferred, "package nested\nfunc Later() {}\n")?;
        let caller = project.join("main.go");
        std::fs::write(&caller, "Hello()\n")?;
        std::fs::write(
            project.join("service.go"),
            "package sample\n\nfunc Hello() {}\n",
        )?;
        return desktop(
            vec![
                project.into_os_string(),
                deferred.into_os_string(),
                caller.into_os_string(),
            ],
            true,
        );
    }
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Some(option) = args
        .first()
        .and_then(|x| x.to_str())
        .filter(|s| s.starts_with("--"))
    {
        return cli::run(option, &args[1..]);
    }
    #[cfg(not(feature = "desktop"))]
    return cli::run("--help", &[]);
    #[cfg(feature = "desktop")]
    desktop(args, false)
}
#[cfg(feature = "desktop")]
fn desktop(args: Vec<std::ffi::OsString>, smoke: bool) -> anyhow::Result<()> {
    let paths = args
        .iter()
        .filter_map(|p| std::path::Path::new(p).canonicalize().ok())
        .collect::<Vec<_>>();
    gpui_kit::application()
        .with_assets(filetypes::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            LanguageRegistry::singleton().register(
                "dart",
                &GrammarConfig::new(
                    "dart",
                    tree_sitter_dart::LANGUAGE.into(),
                    vec![],
                    tree_sitter_dart::HIGHLIGHTS_QUERY,
                    "",
                    tree_sitter_dart::LOCALS_QUERY,
                ),
            );
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1160.), px(755.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(720.), px(440.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Folio".into()),
                        appears_transparent: cfg!(target_os = "macos"),
                        traffic_light_position: Some(point(px(12.), px(12.))),
                    }),
                    ..Default::default()
                },
                cx,
                move |w, cx| {
                    if std::env::var_os("FOLIO_METRICS").is_some() {
                        w.on_next_frame(|_, _| eprintln!("folio.frame"));
                    }
                    cx.new(|cx| workspace::Workspace::new(paths, smoke, w, cx))
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
