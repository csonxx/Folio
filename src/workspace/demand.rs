//! A search owns its inventory. Dropping it stops the walk or index writer.
//! Changing the search text keeps this inventory and only cancels result delivery.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub(super) struct Demand {
    #[cfg(target_os = "linux")]
    watchers: Vec<notify::RecommendedWatcher>,
    pub scope: Option<PathBuf>,
    pub paths: Vec<Arc<Vec<PathBuf>>>,
    pub progress: Option<(usize, usize)>,
    pub indexing: bool,
    pub indexed: bool,
    prefix: Option<String>,
    started: std::time::Instant,
    cancel: Arc<AtomicBool>,
}
impl Drop for Demand {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed)
    }
}
impl Workspace {
    // Reuse only complete inventories under a live recursive watcher. A
    // filesystem notification or root change invalidates the entire cache.
    pub(super) fn park_search(&mut self) {
        let Some(mut d) = self.demand.take() else {
            return;
        };
        if cfg!(any(target_os = "macos", windows))
            && !d.indexing
            && !d.paths.is_empty()
            && self.roots.iter().all(|r| self.watchers.contains_key(r))
        {
            self.inventories
                .retain(|v| v.scope != d.scope && v.started.elapsed().as_secs() < 20);
            if self.inventories.len() >= 3 {
                self.inventories.remove(0);
            }
            d.started = std::time::Instant::now();
            self.inventories.push(d);
        }
    }
    pub(super) fn expire_inventories(&mut self, cx: &mut Context<Self>) {
        let n = self.inventories.len();
        self.inventories
            .retain(|d| d.started.elapsed().as_secs() < 20);
        if n != self.inventories.len() && self.demand.is_none() {
            self.misses = Default::default();
            cx.background_executor()
                .spawn(async { release_pages() })
                .detach();
        }
    }
    pub(super) fn warm_file(&self, path: &Path, cx: &mut Context<Self>) {
        let Some(root) = self
            .roots
            .iter()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count())
            .cloned()
        else {
            return;
        };
        let path = path.to_owned();
        let branch_root = root.clone();
        let active = path.clone();
        cx.spawn(async move |this, cx| {
            let repo = cx
                .background_executor()
                .spawn(async move {
                    let repo = active
                        .ancestors()
                        .skip(1)
                        .take_while(|p| p.starts_with(&branch_root))
                        .find(|p| p.join(".git").exists())?;
                    let name =
                        disk::git(repo, &["rev-parse", "--abbrev-ref", "HEAD"], None).ok()?;
                    let name = if name.trim() == "HEAD" {
                        disk::git(repo, &["rev-parse", "--short", "HEAD"], None).ok()?
                    } else {
                        name
                    };
                    Some((repo.to_owned(), name.trim().to_string()))
                })
                .await;
            if let Some((repo, name)) = repo {
                let _ = this.update(cx, |s, cx| {
                    if let Some(root) = s
                        .roots
                        .iter()
                        .filter(|p| repo.starts_with(p))
                        .max_by_key(|r| r.components().count())
                    {
                        s.snapshots
                            .entry(root.clone())
                            .or_default()
                            .branches
                            .insert(repo, name);
                        cx.notify()
                    }
                });
            }
        })
        .detach();
        if grammar(language(&path)).is_none() {
            return;
        }
        cx.background_executor()
            .spawn(async move {
                match Index::open(&root).and_then(|mut i| i.warm(&path)) {
                    Ok(n) if std::env::var_os("FOLIO_METRICS").is_some() => {
                        eprintln!("folio.warm updated={n}")
                    }
                    Err(e) => eprintln!("Folio warm-up: {e}"),
                    _ => {}
                }
            })
            .detach();
    }

    pub(super) fn prepare_search(
        &mut self,
        scope: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // References can scan the originating language without building a
        // workspace-wide symbol database. Reuse postings when already ready.
        let index = self.mode == Symbols;
        if self.roots.is_empty() {
            return true;
        }
        if self
            .demand
            .as_ref()
            .is_some_and(|d| d.scope != scope || (!index && d.indexing))
        {
            self.park_search();
        }
        if self.demand.is_none()
            && let Some(i) = self
                .inventories
                .iter()
                .position(|v| v.scope == scope && v.started.elapsed().as_secs() < 20)
        {
            self.demand = Some(self.inventories.remove(i));
        }
        let mut roots = self
            .roots
            .iter()
            .filter(|r| scope.as_ref().is_none_or(|p| p.starts_with(r)))
            .cloned()
            .collect::<Vec<_>>();
        if scope.is_some() && roots.len() > 1 {
            // When both a workspace and its project are open, scan this scope once.
            roots.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
            roots.truncate(1);
        }
        if roots.is_empty() {
            return true;
        }
        if self.demand.is_none() {
            let cancel = Arc::new(AtomicBool::new(false));
            self.demand = Some(Demand {
                #[cfg(target_os = "linux")]
                watchers: Vec::new(),
                scope: scope.clone(),
                paths: vec![],
                progress: None,
                indexing: false,
                indexed: false,
                prefix: None,
                started: std::time::Instant::now(),
                cancel: cancel.clone(),
            });
            cx.spawn_in(w, async move |this, cx| {
                let flag = cancel.clone();
                #[cfg(target_os = "linux")]
                let tx = this.update(cx, |s, _| s.events.clone()).unwrap();
                let (paths, extra) = cx
                    .background_executor()
                    .spawn(async move {
                        let mut paths = vec![];
                        #[allow(unused_mut)]
                        let mut extra: Vec<notify::RecommendedWatcher> = vec![];
                        for root in roots {
                            if flag.load(Relaxed) {
                                break;
                            }
                            let dir = scope.as_deref().unwrap_or(&root);
                            #[cfg(target_os = "linux")]
                            {
                                let mut folders = vec![dir.to_owned()];
                                let found = scan_until(dir, Some(&mut folders), &flag);
                                if !flag.load(Relaxed) {
                                    match Self::watch(
                                        &root,
                                        &folders.into_iter().collect(),
                                        tx.clone(),
                                    ) {
                                        Ok(w) => extra.push(w),
                                        Err(err) => eprintln!("Folio search watcher: {err}"),
                                    }
                                }
                                paths.push(Arc::new(found));
                            }
                            #[cfg(not(target_os = "linux"))]
                            paths.push(Arc::new(scan_until(dir, None, &flag)));
                        }
                        (paths, extra)
                    })
                    .await;
                let _ = this.update_in(cx, |s, w, cx| {
                    if cancel.load(Relaxed) {
                        return;
                    }
                    let Some(d) = s.demand.as_mut() else { return };
                    if std::env::var_os("FOLIO_METRICS").is_some() {
                        eprintln!(
                            "folio.inventory scoped={} files={}",
                            d.scope.is_some(),
                            paths.iter().map(|ps| ps.len()).sum::<usize>()
                        );
                    }
                    #[cfg(target_os = "linux")]
                    {
                        d.watchers = extra;
                    }
                    #[cfg(not(target_os = "linux"))]
                    drop(extra);
                    d.paths = paths;
                    s.filter(w, cx);
                });
            })
            .detach();
            return false;
        }
        let d = self.demand.as_mut().unwrap();
        if d.paths.is_empty() {
            return false;
        }
        let query = self.query.read(cx).value();
        let needle = query.rsplit(['.', '/']).next().unwrap_or("");
        let targeted = index && d.paths.iter().map(|v| v.len()).sum::<usize>() > 2048;
        if targeted
            && d.prefix
                .as_ref()
                .is_some_and(|p| !needle.starts_with(p) || (d.indexing && p != needle))
        {
            d.cancel.store(true, Relaxed);
            d.cancel = Arc::new(AtomicBool::new(false));
            d.indexed = false;
            d.indexing = false;
            d.progress = None;
        }
        if !index || d.indexed {
            return true;
        }
        if !d.indexing {
            d.indexing = true;
            d.prefix = targeted.then(|| needle.to_string());
            let prefix = d.prefix.clone();
            let misses = self.misses.clone();
            let paths = d.paths.clone();
            let cancel = d.cancel.clone();
            let (sender, updates) = async_channel::unbounded();
            let flag = cancel.clone();
            let (result, finished) = async_channel::bounded(1);
            std::thread::spawn(move || {
                if prefix.is_some() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let update = || -> anyhow::Result<()> {
                    for (root, paths) in roots.iter().zip(&paths) {
                        if flag.load(Relaxed) {
                            break;
                        }
                        let dir = scope.as_deref().unwrap_or(root);
                        let mut idx = Index::open(root)?;
                        idx.reconcile_query(
                            paths,
                            Some(dir),
                            &flag,
                            prefix.as_deref(),
                            Some(&misses),
                            |done, total| {
                                let _ = sender.try_send((done, total));
                            },
                        )?;
                    }
                    Ok(())
                };
                let outcome = update();
                release_pages();
                let _ = result.try_send(outcome);
            });
            cx.spawn_in(w, async move |this, cx| {
                while let Ok((done, total)) = updates.recv().await {
                    if cancel.load(Relaxed) {
                        return;
                    }
                    let _ = this.update_in(cx, |s, w, cx| {
                        let Some(d) = s.demand.as_mut() else { return };
                        d.progress = Some((done, total));
                        if s.mode == Symbols && !s.busy && s.hits.is_empty() && done > 0 {
                            s.filter(w, cx);
                        }
                        cx.notify();
                    });
                }
                let outcome = finished.recv().await.unwrap_or_else(|e| Err(e.into()));
                let _ = this.update_in(cx, |s, w, cx| {
                    if cancel.load(Relaxed) {
                        return;
                    }
                    let Some(d) = s.demand.as_mut() else { return };
                    d.progress = None;
                    d.indexing = false;
                    match outcome {
                        Ok(()) => {
                            d.indexed = true;
                            if std::env::var_os("FOLIO_METRICS").is_some() {
                                eprintln!("folio.index")
                            }
                            if s.mode == Symbols {
                                s.filter(w, cx)
                            }
                        }
                        Err(e) => {
                            s.error(e);
                            s.busy = false
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        true
    }
}
