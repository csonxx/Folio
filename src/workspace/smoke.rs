//! Opt-in native smoke run, isolated under a fresh temporary data directory.
use super::*;
pub(super) fn exercise(w: &mut Window, cx: &mut Context<Workspace>) {
    let launched = std::time::Instant::now();
    cx.spawn_in(w, async move |this, cx| {
        for _ in 0..240 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            if this
                .update(cx, |s, _| !s.watchers.is_empty() && !s.busy)
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            assert_eq!(s.lang, 0);
            assert_eq!(s.snapshots.len(), 1, "{}", s.info);
            assert!(!s.rows.is_empty());
            assert_eq!(s.tabs.len(), 2);
            assert!(s.tabs[0].editor.is_none() && s.tabs[1].editor.is_some());
            assert_eq!(s.snapshots[&s.roots[0]].visible.len(), 1);
            assert!(s.demand.is_none());
            assert!(
                Index::open(&s.roots[0])
                    .unwrap()
                    .find("Later", true)
                    .unwrap()
                    .is_empty()
            );
            s.select(0, w, cx);
            assert!(s.tabs[0].editor.is_some());
            s.close(0, w, cx);
            assert_eq!(base(&s.current().unwrap().path), "main.go");
            for i in 0..8 {
                s.action(Language, w, cx);
                s.choose(i, w, cx);
                assert_eq!(s.lang, i);
                s.action(Commands, w, cx);
                assert_eq!(s.hits.len(), SHORTCUTS.len());
            }
            s.action(Language, w, cx);
            s.choose(0, w, cx);
            for mode in [Search, Changes, Symbols, Favorites, Settings] {
                s.toggle_panel(mode, w, cx);
                assert!(s.sidebar && s.mode == mode);
                s.toggle_panel(mode, w, cx);
                assert!(!s.sidebar);
            }
            s.toggle_panel(Explorer, w, cx);
            let root = s.roots[0].clone();
            let service = root.join("service.go");
            s.tree_action(Star, &service, w, cx);
            s.action(Favorites, w, cx);
            assert_eq!(s.hits[0].path, service);
            s.action(Explorer, w, cx);
            s.tree_action(NewFolder, &root, w, cx);
            s.tree
                .name
                .update(cx, |e, cx| e.set_value("test subdir", w, cx));
            s.finish_name(w, cx);
            let folder = root.join("test subdir");
            assert!(folder.is_dir());
            let moved = folder.join("moved.go");
            s.relocate(&service, Some(moved.clone()), w, cx);
            assert!(moved.exists() && !service.exists());
            assert_eq!(s.tree.favorites[0], moved);
            s.relocate(&moved, Some(service.clone()), w, cx);
            assert_eq!(s.tree.favorites[0], service);
            s.tree_action(Unstar, &service, w, cx);
            assert!(s.tree.favorites.is_empty());
            s.tree.outline_open = true;
            s.action(Definition, w, cx);
        })
        .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            if this
                .update(cx, |s, _| {
                    !s.busy && !s.demand.as_ref().is_some_and(|d| d.indexing)
                })
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            let t = s.current().unwrap();
            assert_eq!(base(&t.path), "service.go", "{} {:?}", s.info, s.hits);
            assert_eq!(t.location(cx).line, 2);
            s.action(Back, w, cx);
            assert_eq!(base(&s.current().unwrap().path), "main.go");
            s.action(Split, w, cx);
            s.action(Split, w, cx);
            let t = s.current().unwrap();
            t.editor()
                .update(cx, |e, cx| e.insert("测试 • ไทย • Привет ", w, cx));
        })
        .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(750))
            .await;
        this.update_in(cx, |s, w, cx| {
            let t = s.current().unwrap();
            assert!(t.dirty);
            let protected = t.path.clone();
            s.relocate(
                &protected,
                Some(protected.with_file_name("unsafe.go")),
                w,
                cx,
            );
            assert!(protected.exists());
            let t = s.current().unwrap();
            let path = t.path.clone();
            assert!(disk::draft(&path).exists());
            // Reopen the buffer from its recovery copy before saving it.
            let h = t.location(cx);
            let i = s.active.take().unwrap();
            s.tabs.remove(i);
            s.open(h, true, w, cx);
            assert!(s.current().unwrap().dirty);
            s.action(Save, w, cx);
            assert!(
                fs::read_to_string(&path).unwrap().contains("Привет"),
                "{}",
                s.info
            );
            assert!(!disk::draft(&path).exists());
            s.current()
                .unwrap()
                .editor()
                .update(cx, |e, cx| e.insert("dirty", w, cx));
        })
        .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
        this.update_in(cx, |s, w, cx| {
            let path = s.current().unwrap().path.clone();
            fs::write(&path, "external").unwrap();
            s.check_disk(w, cx);
            s.action(Save, w, cx);
            assert!(s.current().unwrap().conflict);
            assert_eq!(fs::read_to_string(&path).unwrap(), "external");
            s.discard(s.active.unwrap(), false, w, cx);
            assert_eq!(&*s.current().unwrap().editor().read(cx).value(), "external");
            fs::write(
                s.roots[0].join("added.go"),
                "package sample\nfunc Added() {}\ntype AddType struct{}\n",
            )
            .unwrap();
        })
        .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            if this
                .update(cx, |s, _| {
                    s.watchers.contains_key(&s.roots[0])
                        && s.rows.iter().any(|r| base(&r.path) == "added.go")
                })
                .unwrap_or(false)
            {
                break;
            }
        }
        for (mode, query, line) in [
            (Files, "added.go:2", 1),
            (Search, "func Added", 1),
            (Symbols, "Add", 1),
        ] {
            this.update_in(cx, |s, w, cx| {
                assert!(
                    Index::open(&s.roots[0])
                        .unwrap()
                        .find("Added", true)
                        .unwrap()
                        .is_empty()
                );
                if mode == Files {
                    s.action(mode, w, cx);
                } else {
                    let before = s.query.read(cx).value().to_string();
                    s.switch_search(mode, w, cx);
                    assert_eq!(s.query.read(cx).value().as_ref(), before.as_str());
                }
                s.functions_only = mode == Symbols;
                s.query
                    .update(cx, |e, cx| e.set_value("not-the-latest-query", w, cx));
                s.query.update(cx, |e, cx| e.set_value(query, w, cx));
                s.filter(w, cx);
            })
            .unwrap();
            for _ in 0..100 {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                if this
                    .update(cx, |s, _| {
                        !s.busy && !s.demand.as_ref().is_some_and(|d| d.indexing)
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
            this.update(cx, |s, _| {
                assert_eq!(s.hits.len(), 1, "{mode:?}: {:?}", s.hits);
                assert_eq!(base(&s.hits[0].path), "added.go");
                assert_eq!(s.hits[0].line, line);
            })
            .unwrap();
        }
        this.update_in(cx, |s, w, cx| {
            s.action(Explorer, w, cx);
            let p = s.roots[0].join("added.go");
            s.open(Hit::file(p), false, w, cx);
            s.current()
                .unwrap()
                .editor()
                .update(cx, |e, cx| e.insert("UnsavedNeedle\n", w, cx));
        })
        .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(140))
            .await;
        this.update_in(cx, |s, w, cx| {
            s.action(Search, w, cx);
            s.query
                .update(cx, |e, cx| e.set_value("UnsavedNeedle", w, cx));
            s.replacement
                .update(cx, |e, cx| e.set_value("Reviewed", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            if this
                .update(cx, |s, _| !s.busy && !s.hits.is_empty())
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            assert_eq!(s.hits.len(), 1, "{}", s.info);
            s.action(Review, w, cx)
        })
        .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            if this.update(cx, |s, _| s.mode == Review).unwrap_or(false) {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            assert_eq!(s.mode, Review, "{}", s.info);
            s.action(ApplyEdits, w, cx);
            let t = s.current().unwrap();
            assert!(t.dirty && t.body(cx).contains("Reviewed"));
            assert!(!fs::read_to_string(&t.path).unwrap().contains("Reviewed"));
            let keep = t.path.clone();
            s.action(PinTab, w, cx);
            assert!(s.pins.contains(&keep));
            s.action(New, w, cx);
            assert!(disk::scratch(&s.current().unwrap().path));
            s.close(s.active.unwrap(), w, cx);
            s.prefs.live_tabs = 3;
            for n in 0..10 {
                let p = s.roots[0].join(format!("file-{n}.txt"));
                fs::write(&p, "fixture").unwrap();
                s.open(Hit::file(p), false, w, cx);
            }
            assert_eq!(s.tabs.iter().filter(|t| t.editor.is_some()).count(), 3);
            assert!(
                s.tabs
                    .iter()
                    .any(|t| t.path == keep && t.dirty && t.editor.is_some())
            );
            let i = s.tabs.iter().position(|t| t.saved.is_some()).unwrap();
            s.select(i, w, cx);
            assert_eq!(s.active, Some(i));
        })
        .unwrap();
        this.update_in(cx, |s, w, cx| {
            let temp = s.roots[0].join("scratch.txt");
            fs::write(&temp, "").unwrap();
            s.open(Hit::file(temp), false, w, cx);
            s.current()
                .unwrap()
                .editor()
                .update(cx, |e, cx| e.insert("WorkspaceReader Works", w, cx));
            s.current().unwrap().editor().update(cx, |e, cx| {
                e.set_cursor_position(Position::new(0, 21), w, cx)
            });
            s.action(CompleteWord, w, cx);
            assert_eq!(s.hits[0].label, "WorkspaceReader");
            s.choose(0, w, cx);
            assert_eq!(
                s.current().unwrap().body(cx),
                "WorkspaceReader WorkspaceReader"
            );
            let p = s.roots[0].join("log.txt");
            let mut data = "row\n".repeat(4300000);
            data.push_str("folio_tail_marker\n");
            fs::write(&p, data).unwrap();
            s.open(
                Hit {
                    path: p,
                    line: 4300000,
                    ..Default::default()
                },
                true,
                w,
                cx,
            );
            assert!(s.current().unwrap().large);
        })
        .unwrap();
        for _ in 0..120 {
            cx.background_executor()
                .timer(Duration::from_millis(30))
                .await;
            if this
                .update(cx, |s, _| s.current().is_some_and(|t| t.offset > 0))
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            let t = s.current().unwrap();
            assert!(t.body(cx).contains("folio_tail_marker"), "{}", s.info);
            assert!(!t.dirty);
            let p = s.roots[0].join("sample.json");
            fs::write(&p, r#"{"id":12}"#).unwrap();
            s.open(Hit::file(p), false, w, cx);
            s.action(FormatFile, w, cx);
        })
        .unwrap();
        for _ in 0..60 {
            cx.background_executor()
                .timer(Duration::from_millis(30))
                .await;
            if this
                .update(cx, |s, _| s.current().is_some_and(|t| t.dirty))
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update(cx, |s, cx| {
            assert!(s.current().unwrap().body(cx).contains("\"id\": 12"));
            assert_eq!(s.watchers.len(), 1);
            assert_eq!(
                Index::open(&s.roots[0])
                    .unwrap()
                    .find("Added", true)
                    .unwrap()
                    .len(),
                1
            );
            println!("Folio native smoke OK · {:?}", launched.elapsed());
            if std::env::var_os("FOLIO_SOAK_SECONDS").is_none() {
                cx.quit();
            }
        })
        .unwrap();
        if let Some(seconds) = std::env::var("FOLIO_SOAK_SECONDS")
            .ok()
            .map(|s| s.parse::<u64>().expect("integer seconds"))
        {
            let start = std::time::Instant::now();
            let mut n = 0;
            while start.elapsed() < Duration::from_secs(seconds) {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                this.update_in(cx, |s, w, cx| {
                    let p = s.roots[0].join(format!("file-{}.txt", n % 10));
                    s.open(Hit::file(p), false, w, cx);
                    assert_eq!(s.current().unwrap().body(cx), "fixture");
                    assert!(
                        s.tabs
                            .iter()
                            .filter(|t| t.editor.is_some() && !t.dirty)
                            .count()
                            <= 3
                    );
                    if n % 20 == 0 {
                        s.action(Files, w, cx)
                    }
                    if n % 20 == 2 {
                        s.action(Explorer, w, cx)
                    }
                    n += 1;
                })
                .unwrap();
            }
            this.update(cx, |_, cx| {
                println!("Folio soak OK · {n} tab switches");
                cx.quit();
            })
            .unwrap();
        }
    })
    .detach();
}
