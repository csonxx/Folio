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
                .update(cx, |s, _| !s.ready.is_empty() && !s.busy)
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update_in(cx, |s, w, cx| {
            assert_eq!(s.lang, 0);
            assert_eq!(s.snapshots.len(), 1, "{}", s.info);
            assert!(!s.rows.is_empty());
            for i in 0..8 {
                s.action(Language, w, cx);
                s.choose(i, w, cx);
                assert_eq!(s.lang, i);
                s.action(Commands, w, cx);
                assert_eq!(s.hits.len(), SHORTCUTS.len());
            }
            s.action(Language, w, cx);
            s.choose(0, w, cx);
            s.action(Definition, w, cx);
        })
        .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            if this.update(cx, |s, _| !s.busy).unwrap_or(false) {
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
            t.editor
                .update(cx, |e, cx| e.insert("测试 • ไทย • Привет ", w, cx));
        })
        .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(750))
            .await;
        this.update_in(cx, |s, w, cx| {
            let t = s.current().unwrap();
            assert!(t.dirty);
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
                .editor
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
            s.action(Discard, w, cx);
            assert_eq!(&*s.current().unwrap().editor.read(cx).value(), "external");
            fs::write(
                s.roots[0].join("added.go"),
                "package sample\nfunc Added() {}\n",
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
                    s.ready.contains(&s.roots[0])
                        && s.rows.iter().any(|r| base(&r.path) == "added.go")
                })
                .unwrap_or(false)
            {
                break;
            }
        }
        this.update(cx, |s, cx| {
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
            cx.quit();
        })
        .unwrap();
    })
    .detach();
}
