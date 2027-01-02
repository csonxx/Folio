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
    #[cfg(feature = "desktop")]
    if args.first().is_some_and(|arg| arg == "--read-probe") {
        anyhow::ensure!(args.len() == 4, "--read-probe ROOT FILE SYMBOL");
        let temp = tempfile::tempdir()?;
        let root = std::fs::canonicalize(&args[1])?;
        let file = std::fs::canonicalize(&args[2])?;
        anyhow::ensure!(
            root.is_dir() && file.is_file() && file.starts_with(&root),
            "Invalid probe inputs"
        );
        index::DATA_OVERRIDE.set(temp.path().to_owned()).unwrap();
        return desktop(vec![root.into_os_string(), file.into_os_string()], false);
    }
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
    let _profile = disk::lock_profile()?;
    let mut paths = Vec::new();
    let mut location = None;
    for arg in args {
        if let Ok(p) = std::path::Path::new(&arg).canonicalize() {
            if p.is_file() {
                location = None;
            }
            paths.push(p);
        } else if let Some(raw) = arg.to_str() {
            let (file, at) = disk::file_location(raw);
            if at.is_some()
                && let Ok(p) = std::path::Path::new(file).canonicalize()
                && p.is_file()
            {
                location = at;
                paths.push(p);
            }
        }
    }
    let hidden = smoke
        && (std::env::var_os("FOLIO_SOAK_SECONDS").is_some()
            || std::env::var_os("FOLIO_AUDIT").is_some()
            || std::env::var_os("FOLIO_TAB_PROBE").is_some())
        || recovery_probe()
        || (std::env::args_os()
            .nth(1)
            .is_some_and(|v| v == "--read-probe")
            && std::env::var_os("FOLIO_PROBE_HIDDEN").is_some());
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
                    show: !hidden,
                    focus: !hidden,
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
                    cx.new(|cx| workspace::Workspace::new(paths, location, smoke, w, cx))
                },
            )
            .detach_and_log_err(cx);
            if !hidden {
                cx.activate(true);
            }
        });
    Ok(())
}

#[cfg(feature = "desktop")]
fn recovery_probe() -> bool {
    std::env::var_os("FOLIO_RECOVERY_PROBE").is_some()
        && std::env::var_os("FOLIO_HOME")
            .map(std::path::PathBuf::from)
            .is_some_and(|dir| {
                dir.starts_with(std::env::temp_dir()) && dir.join("probe.flag").is_file()
            })
}
