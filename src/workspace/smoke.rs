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
            s.action(ToggleMark, w, cx);
            s.action(Marks, w, cx);
            assert_eq!(s.hits.len(), 1);
            s.choose(0, w, cx);
            s.action(SaveSet, w, cx);
            s.query.update(cx, |e, cx| e.set_value("task alpha", w, cx));
            s.filter(w, cx);
            s.choose(0, w, cx);
            let saved: Session =
                serde_json::from_slice(&fs::read(disk::session()).unwrap()).unwrap();
            assert_eq!(saved.groups[0].name, "task alpha");
            assert_eq!(saved.marks.len(), 1);
            s.action(LoadSet, w, cx);
            s.choose(0, w, cx);
            s.action(Peek, w, cx);
        })
        .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            if this
                .update(cx, |s, _| !s.busy && !s.snippet.is_empty())
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            assert_eq!(base(&s.current().unwrap().path), "main.go");
            assert!(s.snippet.contains("func Hello"), "{}", s.snippet);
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
            s.save_current(w, cx);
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
            (Search, "ext:go func Added", 1),
            (Symbols, "Add", 1),
            (Files, "added.go:2:4", 1),
        ] {
            this.update_in(cx, |s, w, cx| {
                if query != "added.go:2:4" {
                    assert!(
                        Index::open(&s.roots[0])
                            .unwrap()
                            .find("Added", true)
                            .unwrap()
                            .is_empty()
                    );
                }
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
            this.update_in(cx, |s, w, cx| {
                assert_eq!(s.hits.len(), 1, "{mode:?}: {:?}", s.hits);
                assert_eq!(base(&s.hits[0].path), "added.go");
                assert_eq!(s.hits[0].line, line);
                if query == "added.go:2:4" {
                    s.choose(0, w, cx);
                    let hit = s.current().unwrap().location(cx);
                    assert_eq!((hit.line, hit.col), (1, 3));
                    s.open_position(Hit::file(hit.path), true, Some(0), w, cx);
                }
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
            s.query.update(cx, |e, cx| {
                e.set_value("scope:dirty ext:go UnsavedNeedle", w, cx)
            });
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
            assert!(s.demand.is_none());
            assert!(!s.edit_trail.is_empty());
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
                    if n % 120 == 0 {
                        let editor = s.current().unwrap().editor().clone();
                        for body in ["edited", "fixture"] {
                            editor.update(cx, |e, cx| {
                                e.replace_ranges([(0..e.value().len(), body)], w, cx)
                            });
                            s.tabs[s.active.unwrap()].refresh_dirty(cx);
                            s.save_current(w, cx);
                            assert_eq!(
                                fs::read_to_string(&s.current().unwrap().path).unwrap(),
                                body
                            );
                        }
                        println!(
                            "soak heartbeat switches={n} seconds={}",
                            start.elapsed().as_secs()
                        );
                    }
                    let external = s.roots[0].join("soak-external.go");
                    match n % 240 {
                        4 => fs::write(&external, "package trial\nfunc Created() {}").unwrap(),
                        34 => fs::write(&external, "package trial\nfunc Changed() {}").unwrap(),
                        64 => fs::remove_file(&external).unwrap(),
                        84 => {
                            s.action(Search, w, cx);
                            s.query.update(cx, |e, cx| e.set_value("fixture", w, cx));
                            s.filter(w, cx);
                        }
                        98 => {
                            assert!(
                                !s.busy && s.hits.len() >= 10,
                                "{} hits, {}",
                                s.hits.len(),
                                s.info
                            );
                            s.action(Explorer, w, cx);
                        }
                        _ => {}
                    }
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

// scripts/edit_probe.py owns the external writes. No direct calls to check_disk,
// refresh or filter while waiting for the window to observe an event.
pub(super) fn edit_test(w: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(w, async move |this, cx| {
        macro_rules! wait_for {
            ($name:expr,$check:expr) => {{
                let started = std::time::Instant::now();
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(30))
                        .await;
                    if this.update(cx, $check).unwrap() {
                        break;
                    }
                    assert!(started.elapsed().as_secs() < 12, "timeout {}", $name);
                }
                println!("observed {} {:?}", $name, started.elapsed());
            }};
        }
        let root = this.update(cx, |s, _| s.roots[0].clone()).unwrap();
        let file = root.join("outside.txt");
        wait_for!("watcher", |s, _| !s.watchers.is_empty());
        println!("fixture {}", root.display());
        wait_for!("created", |s, _| s.rows.iter().any(|r| r.path == file));
        this.update_in(cx, |s, w, cx| {
            s.open(Hit::file(file.clone()), false, w, cx);
            assert_eq!(s.current().unwrap().body(cx), "alpha\r\n");
            s.current()
                .unwrap()
                .editor()
                .update(cx, |e, cx| e.insert("本地 ", w, cx));
        })
        .unwrap();
        wait_for!("edit", |s, _| s.current().unwrap().dirty);
        this.update_in(cx, |s, w, cx| {
            s.action(Save, w, cx);
        })
        .unwrap();
        wait_for!("saved", |s, _| !s.current().unwrap().saving);
        this.update_in(cx, |s, _w, _cx| {
            assert_eq!(fs::read_to_string(&file).unwrap(), "本地 alpha\r\n");
            assert!(!s.current().unwrap().dirty);
        })
        .unwrap();
        println!("external overwrite");
        wait_for!("clean update", |s, cx| s.current().unwrap().body(cx)
            == "bravo\r\n"
            && !s.current().unwrap().dirty);
        println!("external atomic");
        wait_for!("atomic replacement", |s, cx| s.current().unwrap().body(cx)
            == "delta\r\n");
        this.update_in(cx, |s, w, cx| s.action(LocalHistory, w, cx))
            .unwrap();
        wait_for!("file timeline", |s, _| !s.busy && s.hits.len() >= 3);
        this.update_in(cx, |s, w, cx| {
            assert!(s.hits.iter().all(|h| h.path == file));
            s.choose(0, w, cx);
        })
        .unwrap();
        wait_for!("history diff", |s, _| s.version.is_some());
        this.update_in(cx, |s, w, cx| {
            let v = s.version.as_ref().unwrap();
            assert_eq!(v.old, "bravo\r\n");
            assert_eq!(v.new.as_deref(), Some("delta\r\n"));
            s.action(OpenBefore, w, cx);
            let t = s.current().unwrap();
            assert!(disk::scratch(&t.path) && t.dirty);
            assert_eq!(t.body(cx), "bravo\r\n");
            assert_eq!(fs::read_to_string(&file).unwrap(), "delta\r\n");
            s.discard(s.active.unwrap(), true, w, cx);
            s.open(Hit::file(file.clone()), false, w, cx);
        })
        .unwrap();
        println!("external rename");
        wait_for!("renamed", |s, _| (if cfg!(unix) {
            base(&s.current().unwrap().path) == "renamed.txt" && !s.current().unwrap().conflict
        } else {
            s.current().unwrap().conflict
        }) && s
            .rows
            .iter()
            .any(|r| base(&r.path) == "renamed.txt")
            && !s.rows.iter().any(|r| r.path == file));
        println!("external recreate");
        wait_for!("reappeared", |s, _| s.rows.iter().any(|r| r.path == file));
        this.update_in(cx, |s, w, cx| s.open(Hit::file(file.clone()), false, w, cx))
            .unwrap();
        wait_for!("recreated", |s, cx| !s.current().unwrap().conflict
            && s.current().unwrap().body(cx) == "clean\n");
        this.update_in(cx, |s, w, cx| {
            s.current()
                .unwrap()
                .editor()
                .update(cx, |e, cx| e.replace_ranges([(0..5, "local")], w, cx))
        })
        .unwrap();
        wait_for!("same length edit", |s, _| s.current().unwrap().dirty);
        this.update_in(cx, |s, w, cx| {
            s.current()
                .unwrap()
                .editor()
                .update(cx, |e, cx| e.replace_ranges([(0..5, "clean")], w, cx))
        })
        .unwrap();
        wait_for!("back at save point", |s, _| !s.current().unwrap().dirty);
        this.update_in(cx, |s, w, cx| {
            s.current().unwrap().editor().update(cx, |e, cx| {
                e.replace_ranges([(0..5, "unique_draft")], w, cx)
            })
        })
        .unwrap();
        wait_for!("backup", |_, _| disk::draft(&file).is_file());
        println!("external conflict");
        wait_for!("initial conflict", |s, _| s.current().unwrap().conflict);
        println!("external revert");
        wait_for!("external revert", |s, cx| !s.current().unwrap().conflict
            && s.current().unwrap().dirty
            && s.current().unwrap().body(cx) == "unique_draft\n");
        this.update_in(cx, |s, w, cx| s.action(External, w, cx))
            .unwrap();
        wait_for!("external history after revert", |s, _| !s.busy
            && s.hits.iter().any(|h| h.path == file));
        this.update_in(cx, |s, w, cx| {
            let i = s.hits.iter().position(|h| h.path == file).unwrap();
            s.choose(i, w, cx);
        })
        .unwrap();
        wait_for!("reverted version", |s, _| s.version.is_some());
        this.update_in(cx, |s, w, cx| {
            let v = s.version.as_ref().unwrap();
            assert_eq!(v.old, "other\n");
            assert_eq!(v.new.as_deref(), Some("clean\n"));
            s.action(CompareCurrent, w, cx);
        })
        .unwrap();
        wait_for!("compare with draft", |s, cx| s
            .preview
            .as_ref()
            .is_some_and(|(_, e)| e.read(cx).value().contains("unique_draft")));
        this.update_in(cx, |s, w, cx| s.action(Explorer, w, cx))
            .unwrap();
        println!("external conflict");
        wait_for!("conflict", |s, _| s.current().unwrap().conflict);
        this.update_in(cx, |s, w, cx| {
            for _ in 0..3 {
                s.action(Save, w, cx);
                assert_eq!(fs::read_to_string(&file).unwrap(), "other\n");
                assert!(s.flush(cx));
                let i = s.active.take().unwrap();
                s.tabs[i] = Tab::deferred(Hit::file(file.clone()));
                s.select(i, w, cx);
                assert!(s.current().unwrap().conflict);
                assert_eq!(s.current().unwrap().body(cx), "unique_draft\n");
            }
            s.action(CompareDisk, w, cx);
        })
        .unwrap();
        wait_for!("compare", |s, cx| s
            .preview
            .as_ref()
            .is_some_and(|(_, e)| e.read(cx).value().contains("unique_draft")));
        println!("external delete");
        wait_for!("deleted dirty", |s, _| s.current().unwrap().stamp.is_none()
            && !s.rows.iter().any(|r| r.path == file));
        this.update_in(cx, |s, w, cx| {
            s.action(Save, w, cx);
            assert!(!file.exists());
            s.action(External, w, cx);
        })
        .unwrap();
        wait_for!("deleted file history", |s, _| !s.busy
            && s.hits
                .iter()
                .any(|h| h.path == file && h.label.contains(s.t(RemovedFile))));
        this.update_in(cx, |s, w, cx| {
            let i = s
                .hits
                .iter()
                .position(|h| h.path == file && h.label.contains(s.t(RemovedFile)))
                .unwrap();
            s.choose(i, w, cx);
        })
        .unwrap();
        wait_for!("deleted preview", |s, _| s.version.is_some());
        this.update_in(cx, |s, w, cx| {
            assert_eq!(s.version.as_ref().unwrap().old, "other\n");
            assert!(!file.exists());
            assert!(s.flush(cx));
            let i = s.active.take().unwrap();
            s.tabs[i] = Tab::deferred(Hit::file(file.clone()));
            s.select(1, w, cx);
            s.action(Search, w, cx);
            s.query
                .update(cx, |e, cx| e.set_value("unique_draft", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        wait_for!("deferred draft", |s, _| !s.busy
            && s.hits.len() == 1
            && s.hits[0].path == file);
        this.update_in(cx, |s, w, cx| {
            assert!(
                s.tabs
                    .iter()
                    .find(|t| t.path == file)
                    .unwrap()
                    .editor
                    .is_none()
            );
            s.query
                .update(cx, |e, cx| e.set_value("ExternalNeedle", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        wait_for!("empty", |s, _| !s.busy && s.hits.is_empty());
        println!("external nested");
        wait_for!("nested search add", |s, _| !s.busy && s.hits.len() == 1);
        println!("external remove_nested");
        wait_for!("nested search remove", |s, _| !s.busy && s.hits.is_empty());
        for turn in 0..2 {
            this.update_in(cx, |s, w, cx| {
                s.action(Search, w, cx);
                s.query
                    .update(cx, |e, cx| e.set_value("re:^markerXYZ$", w, cx));
                s.replacement
                    .update(cx, |e, cx| e.set_value("replaced", w, cx));
                s.filter(w, cx);
            })
            .unwrap();
            wait_for!("both line endings", |s, _| !s.busy && s.hits.len() == 2);
            this.update_in(cx, |s, w, cx| s.action(Review, w, cx))
                .unwrap();
            wait_for!("preview", |s, _| s.mode == Review);
            this.update_in(cx, |s, w, cx| {
                if turn == 0 {
                    s.edits[1].enabled = false;
                }
                s.action(ApplyEdits, w, cx);
                assert_eq!(s.batch.len(), 1 + turn);
            })
            .unwrap();
            this.update_in(cx, |s, w, cx| {
                s.action(if turn == 0 { UndoBatch } else { SaveBatch }, w, cx);
            })
            .unwrap();
            wait_for!("batch finished", |s, _| !s.tabs.iter().any(|t| t.saving));
            this.update_in(cx, |s, _w, _cx| {
                assert!(s.batch.is_empty(), "{}", s.info);
                for (name, sep) in [("unix.txt", "\n"), ("windows.txt", "\r\n")] {
                    assert_eq!(
                        fs::read_to_string(root.join(name)).unwrap(),
                        format!(
                            "{}{}",
                            if turn == 0 { "markerXYZ" } else { "replaced" },
                            sep
                        )
                    );
                }
            })
            .unwrap();
        }
        let repeated = root.join("occurrences.txt");
        fs::write(&repeated, "🦀 中文 Abc abc ABC\r\nnext\r\n").unwrap();
        wait_for!("repeated fixture", |s, _| s
            .rows
            .iter()
            .any(|r| r.path == repeated));
        this.update_in(cx, |s, w, cx| {
            s.open(Hit::file(repeated.clone()), false, w, cx);
            s.action(Search, w, cx);
            s.query
                .update(cx, |e, cx| e.set_value("scope:open abc", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        wait_for!("occurrences", |s, _| !s.busy
            && s.hits.iter().filter(|h| h.path == repeated).count() == 3);
        this.update_in(cx, |s, w, cx| {
            let idx = s.hits.iter().position(|h| h.path == repeated).unwrap() + 1;
            let hit = &s.hits[idx];
            assert_eq!(&hit.label[hit.matched.unwrap().visible(&hit.label)], "abc");
            s.choose(idx, w, cx);
            let e = s.current().unwrap().editor().read(cx);
            assert_eq!(e.selected_range().start, "🦀 中文 Abc ".len());
            assert_eq!(e.text().slice(e.selected_range()).to_string(), "abc");
            s.action(NextMatch, w, cx);
            let e = s.current().unwrap().editor().read(cx);
            assert_eq!(e.text().slice(e.selected_range()).to_string(), "ABC");
            s.action(Explorer, w, cx);
        })
        .unwrap();
        println!("per-occurrence highlight and F3 OK");
        // Measure edits through the real editor and save command, excluding display latency.
        for size in [4096, 262144, 1048576] {
            let path = root.join("edit.txt");
            this.update_in(cx, |s, w, cx| {
                fs::write(&path, "0123456789abcde\n".repeat(size / 16)).unwrap();
                s.open(Hit::file(path.clone()), false, w, cx);
            })
            .unwrap();
            let mut edits = vec![];
            let mut saves = vec![];
            for n in 0..30 {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                let start = std::time::Instant::now();
                this.update_in(cx, |s, w, cx| {
                    s.current()
                        .unwrap()
                        .editor()
                        .update(cx, |e, cx| e.insert("x", w, cx))
                })
                .unwrap();
                edits.push(start.elapsed().as_micros());
                if n % 3 == 2 {
                    let start = std::time::Instant::now();
                    this.update_in(cx, |s, w, cx| {
                        assert!(s.current().unwrap().dirty);
                        s.action(Save, w, cx);
                    })
                    .unwrap();
                    saves.push(start.elapsed().as_micros());
                    for _ in 0..1000 {
                        cx.background_executor()
                            .timer(Duration::from_millis(2))
                            .await;
                        if this
                            .update(cx, |s, _| !s.current().unwrap().saving)
                            .unwrap()
                        {
                            break;
                        }
                    }
                    assert!(this.update(cx, |s, _| !s.current().unwrap().dirty).unwrap());
                    println!("durable_us={}", start.elapsed().as_micros());
                    assert_eq!(fs::metadata(&path).unwrap().len() as usize, size + n + 1);
                }
            }
            edits.sort();
            saves.sort();
            println!(
                "edit bytes={size} p50_us={} p95_us={} save_p50_us={} save_p95_us={}",
                edits[14], edits[28], saves[4], saves[9]
            );
            this.update_in(cx, |s, w, cx| s.close(s.active.unwrap(), w, cx))
                .unwrap();
        }
        println!("Folio editing OK");
        this.update(cx, |_, cx| cx.quit()).unwrap();
    })
    .detach()
}

// Launch with an isolated profile. Only navigation and search commands run here.
pub(super) fn read_probe(w: &mut Window, cx: &mut Context<Workspace>) {
    let query = std::env::args_os()
        .nth(4)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    cx.spawn_in(w, async move |this, cx| {
        let start=std::time::Instant::now();
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let source=this.update_in(cx,|s,w,cx|{
            let t=s.current().unwrap();
            let source=t.path.clone();
            let src=t.body(cx);
            let (line,body)=src.lines().enumerate().find(|(_,l)|l.contains(&query)).expect("symbol missing");
            let col=body[..body.find(&query).unwrap()].chars().count();
            t.editor().update(cx,|e,cx|e.set_cursor_position(Position::new(line as u32,col as u32),w,cx));
            source
        }).unwrap();
        let tail=source.components().rev().take(2).map(|v|v.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>();
        let repeats=std::env::var("FOLIO_PROBE_REPEATS").ok().and_then(|s|s.parse::<usize>().ok()).unwrap_or(0).min(1000);
        let mut cases=vec![
            (Definition,false,String::new()),(Refs,false,String::new()),(Refs,true,String::new()),
            (Files,true,format!("{}/{}",tail[1],tail[0])),(Search,false,query.clone()),(Search,true,query.clone()),(Search,true,query.clone()),
            (Symbols,false,query.clone()),(Symbols,true,query.clone()),(Symbols,true,query.clone()),(Files,true,format!("{}/{}",tail[1],tail[0]))
        ];
        if std::env::var_os("FOLIO_SYMBOLS_FIRST").is_some(){
            cases[4..10].rotate_left(3);
        }
        for _ in 0..repeats {
            cases.extend([(Files,true,format!("{}/{}",tail[1],tail[0])),(Symbols,true,query.clone()),(Search,true,query.clone())]);
        }
        for (mode,all,term) in cases {
            let started=std::time::Instant::now();
            println!("start {:?} all={all} {:?}",mode,start.elapsed());
            this.update_in(cx,|s,w,cx|{
                s.action(mode,w,cx);
                if !term.is_empty() || all{
                    s.search_options.all=all;
                    s.query.update(cx,|e,cx|e.set_value(term,w,cx));
                    s.filter(w,cx);
                }
            }).unwrap();
            let mut first=None;
            loop{
                cx.background_executor().timer(Duration::from_millis(5)).await;
                let (busy,more,count,found)=this.update(cx,|s,_|(
                    s.busy,s.demand.as_ref().is_some_and(|d|d.indexing),s.hits.len(),s.hits.iter().any(|h|h.path==source)
                )).unwrap();
                if count>0 && first.is_none(){first=Some(started.elapsed())}
                if !busy && !more {
                    this.update(cx,|s,_|{
                      let elapsed=started.elapsed().as_micros();
                      let mut rows=s.hits.iter().map(|h|(&h.path,h.line,h.col,h.matched.map(|span|span.len))).collect::<Vec<_>>();
                      rows.sort_unstable();
                      let positions=blake3::hash(&serde_json::to_vec(&rows).unwrap()).to_hex().to_string();
                      println!("sample {}",serde_json::json!({"positions":positions,"mode":format!("{mode:?}"),"all":all,"count":count,"first_us":first.map(|d|d.as_micros()),"total_us":elapsed,"limited":count>=s.limit,"included":found,"changed":s.results_changed}));}).unwrap();
                    println!("end {mode:?} all={all} hits={count} includes_source={found} first={first:?} total={:?}",started.elapsed());
                    break
                }
                assert!(started.elapsed().as_secs()<240,"probe timeout {mode:?}");
            }
            cx.background_executor().timer(Duration::from_millis(if repeats>0{50}else{300})).await;
        }
        this.update_in(cx,|s,w,cx|s.action(Explorer,w,cx)).unwrap();
        println!("idle {:?}",start.elapsed());
        let idle=std::env::var("FOLIO_PROBE_IDLE").ok().and_then(|s|s.parse().ok()).unwrap_or(30);
        cx.background_executor().timer(Duration::from_secs(idle)).await;
        this.update(cx,|_,cx|cx.quit()).unwrap();
    }).detach();
}

pub(super) fn audit(w: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(w, async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        let dir = this
            .update_in(cx, |s, w, cx| {
                let root = s.roots[0].clone();
                let p = root.join("mix.txt");
                fs::write(&p, "a\r\nb\nc\r\n").unwrap();
                s.open(Hit::file(p.clone()), false, w, cx);
                s.current()
                    .unwrap()
                    .editor()
                    .clone()
                    .update(cx, |e, cx| e.insert("x", w, cx));
                s.tabs[s.active.unwrap()].refresh_dirty(cx);
                s.save_current(w, cx);
                assert_eq!(fs::read_to_string(&p).unwrap(), "xa\r\nb\nc\r\n");
                println!("mixed={:?}", fs::read_to_string(&p).unwrap());
                s.action(PinTab, w, cx);
                let q = root.join("new.txt");
                s.relocate(&p, Some(q.clone()), w, cx);
                assert!(s.pins.contains(&q) && !s.pins.contains(&p) && !s.recent.contains(&p));
                println!(
                    "rename pinned={} old_pin={} stale_recent={}",
                    s.pins.contains(&q),
                    s.pins.contains(&p),
                    s.recent.contains(&p)
                );
                let p = root.join("recover.txt");
                fs::write(&p, "orig").unwrap();
                s.open(Hit::file(p.clone()), false, w, cx);
                s.current()
                    .unwrap()
                    .editor()
                    .clone()
                    .update(cx, |e, cx| e.set_value("mine", w, cx));
                s.tabs[s.active.unwrap()].refresh_dirty(cx);
                s.flush(cx);
                fs::write(&p, "change outside").unwrap();
                let i = s.active.take().unwrap();
                s.tabs[i] = Tab::deferred(Hit::file(p.clone()));
                s.select(i, w, cx);
                println!(
                    "recovered={:?} conflict={}",
                    s.current().unwrap().body(cx),
                    s.current().unwrap().conflict
                );
                s.current()
                    .unwrap()
                    .editor()
                    .clone()
                    .update(cx, |e, cx| e.set_value("change outside", w, cx));
                s.tabs[i].refresh_dirty(cx);
                s.check_disk(w, cx);
                assert!(!s.current().unwrap().dirty && !s.current().unwrap().conflict);
                println!(
                    "manual resolve matches_disk={} dirty={} conflict={}",
                    s.current().unwrap().body(cx) == fs::read_to_string(&p).unwrap(),
                    s.current().unwrap().dirty,
                    s.current().unwrap().conflict
                );
                let g = root.join("stage.txt");
                disk::git(&root, &["init", "-q"], None).unwrap();
                fs::write(&g, "shown").unwrap();
                s.open(Hit::file(g.clone()), false, w, cx);
                let ts = fs::metadata(&g).unwrap().modified().unwrap();
                let swap = root.join("tmp");
                fs::write(&swap, "other").unwrap();
                fs::File::open(&swap).unwrap().set_modified(ts).unwrap();
                fs::rename(&swap, &g).unwrap();
                println!(
                    "stage user sees={:?} disk={:?} conflict={}",
                    s.current().unwrap().body(cx),
                    fs::read_to_string(&g).unwrap(),
                    s.current().unwrap().conflict
                );
                s.action(StageFile, w, cx);
                root
            })
            .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(1100))
            .await;
        this.update_in(cx, |s, _w, cx| {
            assert!(disk::git(&dir, &["show", ":stage.txt"], None).is_err());
            assert_eq!(s.current().unwrap().body(cx), "other");
            disk::stage_checked(&dir.join("stage.txt"), &disk::hash("other")).unwrap();
            assert_eq!(
                disk::git(&dir, &["show", ":stage.txt"], None).unwrap(),
                "other"
            );
            println!(
                "git index={:?} editor={:?}",
                disk::git(&dir, &["show", ":stage.txt"], None),
                s.current().unwrap().body(cx)
            );
        })
        .unwrap();
        macro_rules! delay {
            ($ms:expr) => {
                cx.background_executor()
                    .timer(Duration::from_millis($ms))
                    .await
            };
        }
        // A new keystroke while the old save is syncing must survive, and
        // repeated saves must publish the latest requested revision in order.
        this.update_in(cx, |s, w, cx| {
            let p = dir.join("inflight.txt");
            fs::write(&p, "old").unwrap();
            s.open(Hit::file(p), false, w, cx);
            for value in ["first", "next"] {
                s.current().unwrap().editor().update(cx, |e, cx| {
                    e.replace_ranges([(0..e.value().len(), value)], w, cx)
                });
                s.tabs[s.active.unwrap()].refresh_dirty(cx);
                if value == "first" {
                    s.action(Save, w, cx);
                }
            }
        })
        .unwrap();
        delay!(600);
        this.update_in(cx, |s, w, cx| {
            let t = s.current().unwrap();
            assert_eq!(fs::read_to_string(&t.path).unwrap(), "first");
            assert!(t.dirty && t.body(cx) == "next");
            s.action(Save, w, cx);
            s.current().unwrap().editor().update(cx, |e, cx| {
                e.replace_ranges([(0..e.value().len(), "latest")], w, cx)
            });
            s.tabs[s.active.unwrap()].refresh_dirty(cx);
            s.action(Save, w, cx);
        })
        .unwrap();
        delay!(750);
        this.update_in(cx, |s, w, cx| {
            let t = s.current().unwrap();
            assert_eq!(fs::read_to_string(&t.path).unwrap(), "latest");
            assert!(!t.dirty && !t.conflict);
            let saved = t.path.clone();
            s.action(Split, w, cx);
            let primary = s.primary.clone();
            let secondary = s.tabs.iter().position(|t| t.path == saved).unwrap();
            s.select(secondary, w, cx);
            assert_eq!(primary, s.primary);
            assert!(s.primary != s.secondary);
            s.action(Split, w, cx);
            println!("Save during edits, repeated saves and split focus OK");
        })
        .unwrap();
        this.update_in(cx, |s, w, cx| {
            let p = dir.join("list.txt");
            fs::write(&p, "MyNeedle\n".repeat(30)).unwrap();
            fs::write(dir.join(".folioignore"), "private.txt\n").unwrap();
            fs::write(dir.join("private.txt"), "HiddenNeedle\n").unwrap();
            s.open(Hit::file(p), false, w, cx);
            s.action(Search, w, cx);
            s.query.update(cx, |e, cx| e.set_value("MyNeedle", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        delay!(700);
        this.update_in(cx, |s, w, cx| {
            assert_eq!(s.hits.len(), 30);
            s.choose(19, w, cx);
            println!(
                "selected before unrelated change={} row={}",
                s.selected + 1,
                s.hits[s.selected].line + 1
            );
            fs::write(dir.join("unrelated.txt"), "irrelevant").unwrap();
        })
        .unwrap();
        delay!(800);
        this.update_in(cx, |s, w, cx| {
            println!(
                "selected after unrelated change={} row={} total={}",
                s.selected + 1,
                s.hits[s.selected].line + 1,
                s.hits.len()
            );
            s.action(NextMatch, w, cx);
            assert_eq!(s.hits[s.selected].line, 20);
            println!(
                "next in list={} row={}",
                s.selected + 1,
                s.hits[s.selected].line + 1
            );
            s.query
                .update(cx, |e, cx| e.set_value("HiddenNeedle", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        delay!(500);
        this.update_in(cx, |s, w, cx| {
            println!("ignored clean hits={}", s.hits.len());
            s.open(Hit::file(dir.join("private.txt")), false, w, cx);
            s.current()
                .unwrap()
                .editor()
                .clone()
                .update(cx, |e, cx| e.insert("x ", w, cx));
        })
        .unwrap();
        delay!(650);
        this.update_in(cx, |s, w, cx| {
            assert!(s.hits.is_empty());
            println!("ignored dirty hits={}", s.hits.len());
            s.review(w, cx);
        })
        .unwrap();
        delay!(400);
        this.update_in(cx, |s, w, cx| {
            assert!(s.edits.is_empty());
            println!(
                "ignored selected in replacement={}",
                s.edits
                    .iter()
                    .any(|e| e.enabled && e.path == dir.join("private.txt"))
            );
            s.action(Explorer, w, cx);
            let body =
                "123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n".repeat(32768);
            for n in 0..8 {
                let p = dir.join(format!("edit-{n}.txt"));
                fs::write(&p, &body).unwrap();
                s.open(Hit::file(p), false, w, cx);
                s.current()
                    .unwrap()
                    .editor()
                    .clone()
                    .update(cx, |e, cx| e.insert("x", w, cx));
                s.tabs[s.active.unwrap()].refresh_dirty(cx);
            }
            s.action(Search, w, cx);
            s.query.update(cx, |e, cx| e.set_value("NoSuchWord", w, cx));
            s.filter(w, cx);
        })
        .unwrap();
        delay!(1800);
        this.update_in(cx, |s, w, cx| {
            for round in 0..2 {
                let mut times = Vec::new();
                for _ in 0..12 {
                    let t = std::time::Instant::now();
                    s.filter(w, cx);
                    times.push(t.elapsed().as_micros());
                }
                times.sort();
                println!(
                    "filter round={round} dirty={} p50_us={} max_us={}",
                    s.tabs.iter().filter(|t| t.dirty).count(),
                    times[5],
                    times[11]
                );
                let t = std::time::Instant::now();
                s.flush(cx);
                println!("flush us={}", t.elapsed().as_micros());
                if round == 0 {
                    for tab in &mut s.tabs {
                        if tab
                            .path
                            .file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("edit-")
                        {
                            tab.write(cx).unwrap();
                        }
                    }
                }
            }
            println!("Folio audit OK");
            cx.quit()
        })
        .unwrap()
    })
    .detach();
}

// The parent kills this process only after the ordinary draft timer commits.
// Each launch must read the preceding revision before generating a new one.
pub(super) fn recovery(w: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(w, async move |this, cx| {
        let n: usize = std::env::var("FOLIO_RECOVERY_PROBE")
            .unwrap()
            .parse()
            .unwrap();
        let p = this
            .update_in(cx, |s, w, cx| {
                let t = s.current().unwrap();
                assert!(t.path.ends_with("recovery.txt"));
                assert_eq!(t.body(cx), format!("revision {n} 中文\n"));
                if n > 0 {
                    assert!(t.dirty && t.conflict);
                }
                let p = t.path.clone();
                t.editor().update(cx, |e, cx| {
                    e.replace_ranges(
                        [(0..e.value().len(), format!("revision {} 中文\n", n + 1))],
                        w,
                        cx,
                    )
                });
                p
            })
            .unwrap();
        if std::env::var_os("FOLIO_RACE").is_some() {
            println!("edited");
            std::io::Write::flush(&mut std::io::stdout()).unwrap();
        }
        for _ in 0..200 {
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
            if disk::recovered(&p)
                .unwrap()
                .is_some_and(|d| d.body == format!("revision {} 中文\n", n + 1))
            {
                println!("ready {n}");
                std::io::Write::flush(&mut std::io::stdout()).unwrap();
                return;
            }
        }
        panic!("no draft");
    })
    .detach();
}

pub(super) fn many_tabs(mode: String, w: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(w, async move |this, cx| {
        assert!(matches!(mode.as_str(), "read" | "save" | "dirty"));
        let dir = this.update(cx, |s, _| s.roots[0].clone()).unwrap();
        let body =
            "package fixture\n".to_string() + &"// 中文 abcdefghijklmnopqrstuvwxyz\n".repeat(950);
        for i in 0..200 {
            fs::write(dir.join(format!("trial{i}.go")), &body).unwrap();
        }
        for round in 0..3 {
            for i in 0..200 {
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
                this.update_in(cx, |s, w, cx| {
                    let p = dir.join(format!("trial{i}.go"));
                    s.open(Hit::file(p.clone()), false, w, cx);
                    let t = s.current().unwrap();
                    assert_eq!(t.path, p);
                    if mode != "read" {
                        let old = t.body(cx);
                        if round > 0 {
                            assert!(old.starts_with(&format!("// {i} {}\n", round - 1)));
                        }
                        t.editor().update(cx, |e, cx| {
                            e.replace_ranges([(0..0, format!("// {i} {round}\n"))], w, cx)
                        });
                        let t = &mut s.tabs[s.active.unwrap()];
                        t.refresh_dirty(cx);
                        if mode == "save" {
                            t.write(cx).unwrap();
                        }
                    }
                })
                .unwrap()
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
            this.update_in(cx, |s, w, cx| {
                let p = dir.join("trial0.go");
                s.open(Hit::file(p.clone()), false, w, cx);
                if mode != "read" {
                    assert!(
                        s.current()
                            .unwrap()
                            .body(cx)
                            .starts_with(&format!("// 0 {round}\n"))
                    );
                }
                if mode == "save" {
                    assert_eq!(
                        s.current().unwrap().body(cx),
                        fs::read_to_string(&p).unwrap()
                    );
                }
                if mode == "dirty" {
                    assert_eq!(
                        s.current().unwrap().body(cx),
                        disk::recovered(&p).unwrap().unwrap().body
                    );
                }
                println!(
                    "round={round} loaded={} dirty={}",
                    s.tabs.iter().filter(|t| t.editor.is_some()).count(),
                    s.tabs.iter().filter(|t| t.dirty).count()
                );
            })
            .unwrap();
        }
        if mode == "save" {
            for redo in [false, true] {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                this.update_in(cx, |_, w, cx| {
                    // A hidden window receives no display ticks. Materialize the focused
                    // editor's dispatch tree before sending the normal undo/redo actions.
                    w.defer(cx, move |w, cx| {
                        w.draw(cx).clear(cx);
                        if redo {
                            w.dispatch_action(Box::new(gpui_kit::component::input::Redo), cx)
                        } else {
                            w.dispatch_action(Box::new(gpui_kit::component::input::Undo), cx)
                        }
                    });
                })
                .unwrap();
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                this.update(cx, |s, cx| {
                    let body = s.current().unwrap().body(cx);
                    let expected = if redo { "// 0 2\n" } else { "// 0 1\n" };
                    assert!(
                        body.starts_with(expected),
                        "redo={redo} first line {:?}",
                        body.lines().next()
                    );
                })
                .unwrap();
            }
            println!("undo/redo OK");
        }
        this.update(cx, |_, cx| cx.quit()).unwrap();
    })
    .detach();
}
