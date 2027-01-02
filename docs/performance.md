# Measuring Folio

The CLI and window probes measure separate parts of the application. Use the same machine, source revision, and power mode to compare runs. A new Folio profile starts with no symbol database. Filesystem and system caches may still be warm.

## Current measurement notes

The tables below predate the v2 declaration and reference index. Use an empty `FOLIO_HOME` for a cold run. Reuse it for the warm run. With `FOLIO_METRICS=1`, the desktop emits markers for the first frame, file scan, priority project, Git and completed index. Query durations include debounce and end when hits reach the workspace model. Use a separate measurement for rendering and editor navigation. Report the scanned and indexed file counts whenever comparing versions, since the default exclusions changed.

## Local symbol index

```sh
cargo build --release --locked
python3 scripts/perf.py examples/ledger --million
```

The generated Go corpus contains 1,000 files of 1,000 lines each, with similar declarations. Its repeated shape is useful for regressions. It does not represent all languages or repository layouts.

A development run on Apple Silicon with other builds active returned these wall times for the optimized CLI. Rows for private projects use aggregate counts only. Each row is one observation.

| Source | Files indexed | Initial scan | Rescan | Exact lookup p95 |
| --- | ---: | ---: | ---: | ---: |
| Generated Go | 1,000 | 17.31 s | 7 ms | 7 µs |
| Go repository A | 545 | 8.04 s | 72 ms | 28 µs |
| Go repository B | 3,971 | 27.64 s | 158 ms | 1,318 µs |
| Python repository | 2,569 | 38.38 s | 199 ms | 2,767 µs |

No rescan reparsed a source file in these runs. The lookup sample uses the first 300 declarations ordered by name and measures exact-name SQL queries. It excludes editor opening, receiver inference, rendering and LSP. An unchanged scan uses modification time and file size. Replacing a file with the same size and timestamp can invalidate that assumption.

## Window

```sh
python3 scripts/desktop_perf.py --idle 10
python3 scripts/desktop_perf.py --idle 10 examples/ledger examples/ledger/internal/accounts/service.go
python3 scripts/desktop_perf.py --idle 10 --million
python3 scripts/desktop_perf.py --idle 10 --million --ten
```

The desktop probe starts a separate native process with a temporary workspace and measures launch to the first frame callback. Polling and process scheduling add overhead. It samples RSS with ps and takes its final reading two seconds after the first frame and initial directory listings. The desktop loads the active buffer and warms a limited set of declarations. Opening a workspace no longer schedules a full index. Use the CLI probe above to measure full indexing. This is process resident memory, not private allocations or total system memory. It does not cover optional language servers. Run the probe on a graphical desktop with the default build features.

### Earlier Folio 0.1.0 baseline on Apple M4 (automatic indexing)

Single runs of the packaged arm64 binary with a fresh profile and no language server. The million-line cases open one file. The ten folders divide the same 1,000 files between them, with 100 files per folder. Idle CPU is the process CPU time delta over ten seconds as a percentage of one core. The short sampling interval and timer precision limit the accuracy of small values.

| Workspace | First frame callback | Sampled peak RSS | RSS after indexing | Idle CPU |
| --- | ---: | ---: | ---: | ---: |
| Empty | 146 ms | 77.8 MiB | 77.8 MiB | 0.4% |
| Ledger example | 136 ms | 82.8 MiB | 82.7 MiB | 0.3% |
| 1M Go lines, one folder | 171 ms | 88.6 MiB | 88.6 MiB | 0.1% |
| 1M Go lines, ten folders | 168 ms | 91.2 MiB | 91.2 MiB | 0.39% |

The packaged CLI indexed the generated corpus in 2.112 s and rescanned it in 2 ms with zero files reparsed. The first frame precedes index completion. Earlier development builds ran under substantially different CPU load, so these samples cannot establish a speedup. To repeat the package tests add `--binary dist/Folio.app/Contents/MacOS/Folio` to either Python probe.

This local package used Rust 1.98 with the DropGuard feature enabled for GPUI only and Xcode's strip utility before signing. The same source passed `cargo check --locked --all-targets` on stable Rust 1.101. Use the stable toolchain for a source build.

## Repeated tab loading

Run the packaged desktop executable with `--smoke` and set `FOLIO_SOAK_SECONDS` to the desired number of seconds. The opt-in loop uses a temporary project and a target of three live editor buffers. It cycles ten files and repeatedly opens and dismisses file search while checking the focused contents and loaded buffer count. A dirty pinned buffer remains open. It quits on completion. Example for an eight-hour run on a graphical Mac

```sh
FOLIO_SOAK_SECONDS=28800 dist/Folio.app/Contents/MacOS/Folio --smoke
```

Sample this process separately for resident memory. A stable live buffer count alone cannot establish a memory bound. This synthetic workload excludes language servers and external tools.

## Editing and external changes

Run `python3 scripts/edit_probe.py dist/Folio.app/Contents/MacOS/Folio` from the project directory. This launches the native editor with an isolated profile. A separate Python process creates a file, writes it in place, replaces it by rename, moves it, recreates it and deletes it. The desktop waits for its normal watcher, tree, draft and live-search updates. The smoke test reopens a recovered tab three times with an unresolved disk conflict. It also tests deferred drafts, line endings, nested directory changes, selecting files for replacement, undoing a replacement batch and saving a batch.

Times cover editor model updates and foreground Save dispatch. The separate durable_us log measures elapsed time through verified completion with a 2 ms polling timer. It includes scheduling delay and does not guarantee power-loss durability. They exclude keyboard delivery and display latency. Each size uses 30 one-character insertions and ten saves. P95 uses nearest rank. External change samples include a 30 ms polling interval. Use multiple fresh processes for repeatability.

## Workspace reading

Run `dist/Folio.app/Contents/MacOS/Folio --read-probe ROOT FILE SYMBOL`. Supply a file inside the workspace containing a known call. Folio uses an isolated temporary profile, places the cursor on the first occurrence, invokes definition and reference lookup, searches for the original filename and then runs text and symbol searches. Each stage prints first and final timing, including inventory work, sampled about every 25 ms. The probe rests for 30 seconds before exiting. Set `FOLIO_METRICS=1` for additional internal timers. This exercise opens files for reading and does not edit the project.

A nonzero `FOLIO_SOAK_SECONDS` on the ordinary smoke test starts the window hidden. The loop performs a pair of verified temporary saves every 120 tab switches and emits a heartbeat. It exercises model and storage behavior without measuring visible rendering performance.

## Regression checks

Run from the repository root with a graphical session.

```sh
app=dist/Folio.app/Contents/MacOS/Folio
FOLIO_AUDIT=1 "$app" --smoke
python3 scripts/recovery_probe.py "$app" 100
```

The audit uses a hidden temporary workspace with Git. It checks staging after a preserved-timestamp swap, mixed line endings, rename state, conflict resolution, editing during a save, repeated saves, split focus, result stability, ignored dirty files and search dispatch with eight large drafts. The recovery script starts a fresh child per revision and terminates only its own child after observing a completed draft write. Each restart checks the previous revision against an externally changed file. This does not cover the interval before the first backup.

For a Go module with at least 200 distinct, statically identifiable local package function calls, use the standard-library AST sampler. It only reads source. The text check uses independent case-sensitive line and byte-column matching on the same inventory for three project-specific terms. Inventory coverage and type resolution require additional checks.

```sh
go run scripts/go_samples.go "$MODULE" >target/go-sample.jsonl
FOLIO_GO_SAMPLE="$PWD/target/go-sample.jsonl" cargo test --locked --release go_call_sample -- --nocapture
FOLIO_TEXT_SAMPLE="$MODULE" cargo test --locked --release match_line_oracle -- --nocapture
```

On macOS and Windows, up to three completed inventories under recursive watchers are reusable for twenty seconds. Workspace change notifications invalidate them. The reading probe repeats the final global symbol and file query to show reuse separately from initial enumeration.

## Local history and tab scopes, 2027-01-02

One macOS arm64 packaged run with a fresh profile used 90,924 eligible files in a multi-repository workspace. Other checks were active during parts of this run. The final column measures time until the workspace model finished the query. Sampling includes polling overhead and excludes actual display latency.

| Operation in probe order | First result | Completion |
| --- | ---: | ---: |
| Local definition before inventory | 46 ms | 46 ms |
| References in checkout | 111 ms | 137 ms |
| Global references | 601 ms | 680 ms |
| Files after the global walk | 37 ms | 37 ms |
| Text in the active module | 66 ms | 66 ms |
| Global text, 47 matching lines | 53 ms | 4.86 s |
| Global symbols, index building | 27 ms | 2.83 s |
| Same symbol query, warm | 30 ms | 30 ms |

Sampled RSS peaked at 154 MiB and ended at 127 MiB after 30 seconds idle. The first definition changed the active file. The subsequent checkout had 8,294 files and the active module had 1,697. A separate sample of 250 local Go package function calls returned a unique correct file, line and byte column in all 250 cases. That sample excludes ambiguous dynamic dispatch. Three case-sensitive queries matched the independent line and byte-column scan on all 884 matching lines.

The external writer in the editing probe created, overwrote, atomically replaced, renamed, recreated and deleted files in an isolated project. While a draft was dirty, the writer changed the disk copy, restored its original content, changed it again and removed it. The probe verified history contents on both sides of the revert, compared the earlier version with the live draft and checked that saving a conflict did not recreate the deleted file. A nested file entered search results after 141 ms and left after 173 ms.

| Plain text fixture | Edit dispatch p95 | Save dispatch p95 | Observed save completion median | Slowest observed save |
| --- | ---: | ---: | ---: | ---: |
| 4 KiB | 0.124 ms | 1.24 ms | 17.08 ms | 26.79 ms |
| 256 KiB | 0.138 ms | 6.12 ms | 11.42 ms | 30.58 ms |
| 1 MiB | 0.122 ms | 3.79 ms | 7.55 ms | 18.00 ms |

Each fixture used 30 insertions and 10 saves. Completion includes polling until the saving flag clears and checking the clean buffer. The probe also verified the resulting file length. The sample is too small to infer a size trend. It excludes key-to-pixel time, power failure, and the background history queue finishing compression. The local Rust 1.98 build used scoped compiler feature flags for GPUI and its macros. Xcode strip and ad hoc signature verification succeeded.

## Multi-project editing and search candidate

Run these commands from the repository on macOS. Use a new directory for each run. The read probe requires a symbol used in the selected source file. It opens a temporary profile and does not edit your working tree. Logs are local. Check for private paths before sharing them.

```sh
app=dist/Folio.app/Contents/MacOS/Folio
python3 scripts/desktop_trials.py "$app" target/hot --read "$ROOT" "$FILE" "$SYMBOL" --repeat 100
python3 scripts/desktop_trials.py "$app" target/cold --read "$ROOT" "$FILE" "$SYMBOL" --cold 30 --hidden --idle 0
python3 scripts/desktop_trials.py "$app" target/reverse --read "$ROOT" "$FILE" "$SYMBOL" --symbols-first --cold 3 --hidden --idle 0
python3 scripts/tab_probe.py "$app" save
python3 scripts/edit_probe.py "$app"
python3 scripts/recovery_probe.py "$app" 1000
python3 scripts/draft_window.py "$app" 15
python3 scripts/draft_window.py "$app" 10 --restored
python3 scripts/desktop_trials.py "$app" target/mixed --soak 86400
```

The read probe checks counts and digests of sorted hit locations across repeats. It rejects scan errors, truncation and invalidated results. It saves stdout and worker diagnostics separately to prevent interleaved samples. Use the reverse sequence to measure the first symbol request before a text scan can help it. Both orders still start with definition and reference requests.

The read probe measures the workspace model through the event loop, including result polling. Rendering and display latency need a separate test. The first call in each scope includes any required inventory work. Subsequent calls may reuse inventory or cached misses. The launcher reports P50, P95 and maximum in microseconds. The optional hidden mode avoids showing a window. Cold profiles do not clear the OS page cache.

- The text oracle now checks individual positions. Three queries over 8,294 files produced 10, 101 and 793 occurrences, matching the independent literal scan. The original row counts are a different metric.
- The Go regression sample returned the expected unique definition for 250/250 static calls. A separate generated matrix checks 108 cases each for Go, Python and Dart. Cases reuse source shapes and names. These results cannot establish production false-jump rates. The optional gopls test includes an unsaved declaration in a second file.
- On the earlier build, a native probe recovered 1,000/1,000 revisions after observing the written draft. In a separate test of the first edit on tiny files, immediate kill lost the last edit in 10/10 trials. All 10 trials per delay recovered it at 10, 50, 100, 200 and 500 ms. These delays are observations on one machine. Neither test simulates power loss.
- Three passes through 200 small Go files cover cold tabs, repeated edits with synchronous saves and dirty buffers. The save probe returns to the first tab, materializes the hidden window's dispatch tree and invokes the normal Undo and Redo actions. Post-save tabs keep their undo state. This workload does not bound memory for large files.
- A mixed soak opens and edits fixture files, checks saves and queries, and creates, modifies and removes an external file on a timer. Require the final success line and a zero process exit before counting the soak as passed.

### Apple Silicon desktop observations

With a fresh local profile, a 90,924-file inventory and the default ignore policy, one visible run completed F12 in 36 ms, a first global text search in 3.22 s and a first global symbol search in 1.97 s. The first text result took 50 ms. The sequence had already requested global references. These are individual observations. The independent Go sample measured 15.8 ms P95 in the resolver, excluding the desktop.

The same run alternated files, symbols and text for 100 additional cycles. The table includes the first repeat of each operation from the initial sequence. All 101 repeats returned the same counts as the first operation, with no truncation or reported scan errors. Stable counts alone cannot prove correctness.

| Operation | Hits | P50 ms | P95 ms | Max ms |
| --- | ---: | ---: | ---: | ---: |
| File lookup | 2 | 24.4 | 38.0 | 69.3 |
| Symbol lookup | 3 | 40.6 | 46.2 | 48.4 |
| First text hit | 47 total | 82.5 | 95.9 | 100.2 |
| Complete text search | 47 | 127.1 | 157.8 | 178.6 |

RSS peaked at 168.0 MiB and ended at 124.8 MiB after 30 seconds in Explorer. The saved-tab run with Undo and Redo peaked at 119.3 MiB. File and symbol latency, first text hit, first full scan and idle memory still need improvement. The profile-miss cache helps repeated or extended literal queries. New terms can require a full scan.

### Cross-scope search and first-edit recovery

On Unix, Folio can reuse a literal miss when the new query contains the previous term and case sensitivity permits it. It checks the path and file revision again. Unsaved buffers take precedence. Symbol filtering can reuse misses from valid text files. A text scan that skipped a binary file cannot rule out a declaration. The cache keeps at most three sets of misses and skips inventories above 140,000 paths. Fresh large macOS text scans can use up to 24 workers, with two shared buffers for files over 128 KiB. Repeats can use fewer workers. Compare both query orders before attributing any speedup to the initial scan.

The macOS bundle was killed after the edit callback on a tiny UTF-8 file, with the delays below. Each cell counts trials that retained the **latest** edit. The restored case first confirmed an earlier draft, modified the source externally, restarted the editor, then edited the conflicted draft. The previous draft survived every failed attempt to capture the latest edit. The test verifies the original disk content at each step.

| Buffer before editing | 0 ms | 10 ms | 50 ms | 100 ms | 200 ms | 500 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Clean | 15/15 | 15/15 | 15/15 | 15/15 | 15/15 | 15/15 |
| Restored and dirty | 0/10 | 5/10 | 7/10 | 10/10 | 10/10 | 10/10 |

The first small edit now attempts a synchronous write to the local profile. Dirty buffers still batch changes. The observed delays depend on scheduling and storage. The probe cannot establish a guaranteed recovery interval or measure power-loss durability.
