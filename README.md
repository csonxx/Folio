<p align="center"><img src="assets/Folio.png" width="92" alt="Folio"></p>
<h1 align="center">Folio</h1>
<p align="center">A native code editor for reading across repositories.</p>

Folio is built with Rust and GPUI. It keeps a local declaration index so you can follow code without starting a language server. Use the keyboard to jump across projects, compare a file with Git or run a shell in the workspace. No account, model API or remote indexing service is required.

[Performance measurements](docs/performance.md) · [Desktop builds](https://github.com/csonxx/Folio/actions/workflows/check.yml) · [Go example](examples/ledger)

## First run

Use stable Rust 1.100 or newer. On macOS install Xcode and its Metal toolchain. Linux uses X11 or XWayland and needs Vulkan. See [desktop checks](.github/workflows/check.yml) for build dependencies.

```sh
cargo build --release --locked
target/release/folio examples/ledger examples/ledger/internal/httpapi/balance.go
```

From a fresh window, press **⌘ Shift O** to open a project, **⌘ P** to find a file and **⌘ T** to look up a symbol.

On macOS, run `scripts/macos.sh` for an ad hoc signed app bundle and ZIP in `dist/`. On Windows use `target\release\folio.exe`. Launch with any combination of files and folders, or add folders from the explorer. Folio remembers the workspace in your OS application data directory. Set `FOLIO_HOME` to use a different profile. Concurrent desktop processes acquire separate profile locks. A second process stores its own settings, session and drafts under `instance-1` and subsequent processes use the next available number.

Try the sample by putting the cursor on `Balance` in the call to `service.Balance(...)`. Press F12 to list declarations. Select the method on Service, then use the Back button to return to the handler. Run **LSP definition** for a type-checked answer with gopls installed.

## Explorer

The left rail switches between Explorer, Search, Changes and Favorites. Click the active icon again to hide its panel. Drag the divider to resize it or double-click to restore 250 px. Use Settings at the bottom for language, appearance and compact folders.

* Expand projects independently. Click a folder to make it the target for the new file and folder buttons. The third button adds another workspace folder.
* Hover a row and click the star to pin it. Right-click for file actions, path copying and reveal in the system file manager. Right-click a project heading to remove the project from this workspace.
* Drag a file or folder onto another folder to move it within the same filesystem. Save pending edits first. Folio rejects name collisions. Moving to the system trash requires confirmation.
* Expand Outline below the tree to follow declarations in the current buffer. Click a symbol to jump and use Back to return.

## Keyboard

Use Command on macOS and Control on Windows or Linux.

| Action | Shortcut |
| --- | --- |
| Commands | ⌘ Shift P |
| Open folder / file | ⌘ Shift O / ⌘ O |
| New file / save / save a copy | ⌘ N / ⌘ S / ⌘ Shift S |
| Files / project symbols / outline | ⌘ P / ⌘ T / ⌘ Shift . |
| Search across files | ⌘ Shift F |
| In-file search / select next occurrence | ⌘ F / ⌘ D |
| Local definition / possible references | F12 / Shift F12 |
| Back / forward | ⌘ [ / ⌘ ] |
| Toggle sidebar / split / changes | ⌘ B / ⌘ \ / ⌘ Shift G |
| Reopen a closed tab | ⌘ Shift T |
| Next / previous match | F3 / Shift F3 |
| Terminal | Command or Control plus backtick |
| Zoom in / out / reset | ⌘ + / ⌘ - / ⌘ 0 |

Use the language icon in the title bar to choose English (default), 简体中文, 繁體中文, ไทย, Русский, Español, Français or Deutsch. The command palette also accepts English names in every locale. Platform dialogs and third-party widgets can follow the system locale or fall back to English.

## Searching a workspace

Search has three tabs. Files and Symbols use a wide picker with a five-line preview. Text opens in the same picker and docks when you choose a hit. Use the panel button to dock or expand it. Click a tab to keep the current query as you switch modes.

- Open **Files** with ⌘ P and type a partial filename. Include a slash to match a path. Append a one-based line or line and column, for example `main.go:42:8`. The same syntax works on the command line. Columns count Unicode characters. Use ↑ or ↓ to move through results and Enter to jump.
- Open **Symbols** with ⌘ T and enter a declaration prefix. Toggle **Functions** to limit matches to functions and methods. Results show a file and line. Try `Server.New` or `drama/New` to narrow by owner or directory. Hover to see the full path and signature.
- Open **Text** with ⌘ Shift F. The second field takes comma-separated globs such as `*.go, !**/*_test.go`. Toggle **Aa** for case, **‘ab’** for whole words and `.*` for regex. The legacy `re:` prefix enables case-sensitive regex. Use ⌘ F to search the current file and ⌘ Option F on Mac or Ctrl H elsewhere for replacement.
- Files starts across all projects, includes open tabs, and treats a slash as a path filter. Symbols and references start in the current Git checkout. Text starts in the active checkout or Go module and remembers the all-projects switch. Without an active project the search spans the workspace. The first page shows up to 500 results. Choose **Load more** to raise the limit. Text has one entry per occurrence. The preview highlights the matching range. Opening a hit selects it when the range still matches the buffer. Results include in-scope live edits and restored drafts even before activating their tabs. Text search can still recover a deleted open draft. Regular workspace replacement uses the inventory. Explicit tab searches restrict the preview to matching open files. Refreshing the same query restores the selected file and nearest matching position. F3 and Shift F3 step through text or reference hits. The clock opens in-memory search history.
- When a folder contains multiple top-level Git repositories, Changes aggregates their status. To reduce duplicate results, the scan skips linked worktrees, including nested ones, and the collection folders `output`, `outputs`, `backups`, `.worktrees` and `*-worktrees`. Open a skipped project directly to include it. Add project-specific exclusions to `.folioignore` using Git ignore syntax.

Text search accepts leading filters. Separate them with spaces. The rest of the query is the search term. Use `-- ` before a literal query that starts with a filter.

| Query | Scope |
| --- | --- |
| `ext:go,py path:api/ RunService` | Go and Python files with `api/` in the relative path |
| `repo:ledger ext:go re:Read[A-Z]` | A Git directory named `ledger` inside the selected scope |
| `scope:open handler` | All open tabs, including deferred tabs |
| `scope:dirty ext:go RunService` | Modified Go tabs only |
| `scope:dir query` | Directory containing the active file, recursively |
| `scope:module query` | Nearest Go module or project |
| `scope:checkout query` | Current checkout |
| `scope:changed query` | Current Git changes in the inventory, including untracked files |
| `scope:all query` | All included projects |

The two tab buttons override project scope and skip the directory walk. They include explicitly opened ignored files. Filename globs still apply. Review the list before replacing anything.

Select up to 1,024 bytes on a single line before opening Text to seed the query. Each occurrence has a separate position, including repeated matches on one line. Click the scope label to cycle through project scopes. On Unix, literal searches and symbol prefixes can share recent negative results across scopes. Folio checks each file’s identity and revision again before skipping a read. Regex and whole-word queries bypass this optimization. Dirty buffers always take precedence.

For workspace replacement, expand **Replace** in Text, untick any occurrences to skip, enter the new text and use the diff icon. Review the unified diff and tick the files to include. **Apply replacements** edits buffers. Use **Undo replacements** or **Save replacements** for the latest batch, or handle each file separately. Manual edits invalidate batch actions for safety. Folio prepares the full batch before publishing any file. It attempts to restore already published files if a later write fails, provided no other tool has modified them. A crash or rollback failure can still leave a partially saved batch. After interruption, Folio reports which files match the before and after hashes and which need inspection. It archives that receipt in the profile without replaying writes. The replacement is literal even for regex searches. Load all results before previewing. Previews accept files up to 16 MiB each and 64 MiB of combined input and output.

## Navigation

* Go, Python, Dart, Rust, JavaScript, TypeScript and TSX have local parsing. JSON, TOML and YAML keys appear in the outline and symbol index. Tree-sitter extracts declaration names, owners, positions and short signatures. SQLite stores them per workspace. Symbols use prefix matching. Files use fuzzy matching. Text search accepts literals or `re:` followed by a regular expression.
* On startup the desktop restores tab paths, loads the active buffer and lists only expanded directories. Opening another tab loads its contents. Closing it releases its editor. Opening a source file warms its declarations on disk. Go resolves local directory replacements in go.mod within the current checkout. Go also warms up to four files from each of eight directly imported local packages, with a combined 1 MiB limit for imports.
* Files lists paths on demand. Text reads files on demand. Neither builds a project index. Entering a symbol prefix starts an incremental index. Above 2,048 paths the desktop filters uncached files by the query before parsing. Reference lookup checks files of the same language and reuses valid postings, scanning missing or stale entries directly. Committed batches become searchable during indexing. Closing the search panel cancels pending work while retaining committed data. The CLI --index command still indexes the whole selected folder.
* A contentless SQLite FTS5 index narrows reference candidates before syntax checks. Go local bindings take priority over same-name package functions. Local Go selectors can follow module imports and aliases on disk before indexing finishes. Method candidates use receiver and constructor hints, including imported parameter types, composite literals and simple single-result factory functions. References are identifier matches in parsed source, including possible namesakes. Calls and imports are syntax-based views. Local results are candidates, not proof of a type relationship. F12 opens a candidate picker for uncertain targets. Local imports include Python aliases and relative re-exports, Go workspace siblings and vendor directories, and local Dart package configuration and exports within the project. No dependency resolver runs in the background. Saved imports can still be used when a new unsaved declaration changes the import graph.
* The three LSP commands request definitions, implementations or references from an installed server on PATH. Each request starts a fresh process and reaps it on completion or timeout. The first request can take several seconds. Open only trusted projects with these commands, a shell or Git branch switching.
* Optional servers are `gopls`, `basedpyright-langserver`, `dart`, `rust-analyzer` and `typescript-language-server`. A server can decline an unsupported request. On macOS, apps started from Finder may have a different PATH. To use a server from your shell environment, run `dist/Folio.app/Contents/MacOS/Folio /path/to/project` from that shell.
* The index follows ignore files and skips common output trees. Files above 8 MiB stream through text search and are skipped for declaration and reference indexing. JavaScript bundles with lines longer than 32 KiB stay available to text search and are skipped by declaration and reference indexing. Files above 2 MiB open without syntax highlighting. Files above 16 MiB open in read-only 128 KiB pages. Use the breadcrumb arrows to page, or jump from a search result. Lines and columns in the editor are page-relative. Save a copy copies the entire file. Search uses overlapping chunks on lines longer than 1 MiB. Very long or anchored regular expressions across chunk boundaries may miss or misidentify a match. Text must be UTF-8.

## Navigation and local history

- Alt F12 opens a definition preview. Use the arrows to inspect candidates, Enter to follow one or Escape to return. ⌘ Shift B toggles a line bookmark and ⌘ Shift J lists bookmarks. Use Ctrl instead of ⌘ off macOS. **Jump history** and **Edit locations** reopen saved positions. These are line and column snapshots. Bookmarks use the original line text to follow simple line shifts. Check the saved snippet after ambiguous edits.
- **Save tab group as…** saves a named list of paths, cursor positions, active file, both pane paths and navigation stacks. Use a new name. **Open tab group** adds the files alongside existing tabs and leaves unrelated drafts open. Missing paths without drafts are skipped. **Forget tab group** removes the saved list. The group contains no file copies.
- The clock beside the tabs opens **File history**. Switch to **Local history** for the entire profile or **External changes** for observed changes to loaded files. Select an entry to see its diff. **Compare with editor** compares its earlier text with the current buffer. Open either available side as an unsaved copy, including after deletion. **Restore to editor** and **Restore block at cursor** require confirmation and affect only the active compatible buffer. Put the cursor on the desired change before opening history. Check the result before saving.
- History runs on a separate worker. It records saves and observed external versions, with additional snapshots around formatting, selected editing commands, replacements and file operations. Changes between observations can be missed. A busy queue, crash or disk error can leave gaps. Use Git and backups for long-term recovery.
- History is local, compressed and **unencrypted** in `history.sqlite`. It skips files above 4 MiB, the profile, symlinks and common credential names. This cannot identify all sensitive content. Configure `history_exclude` with gitignore-style patterns such as `["**/private/**"]`. The default `history_days` is 14 and `history_mib` is 64. Pruning runs on writes and limits compressed chunk data and event count (5,000). SQLite metadata and free pages can use extra disk space.
- Set either limit to zero to stop new captures. **Clear all local file history** removes stored history after confirmation. Draft recovery is separate and can still retain unsaved text.

## Running and reviewing code

- Use **Run tests**, **Run file** and **Run again** from Commands. Confirm the working directory and argument list before starting. Only use these commands in trusted projects. Test commands use Go package tests, pytest, Dart tests or Cargo. File commands support Go, Python, Dart and JavaScript. The tools run on saved files. Send Ctrl+C to stop the foreground process.
- Command-click or Control-click a terminal row containing a source location such as `main.go:42:5` or a Python traceback. Relative paths use the terminal's initial directory.
- The optional `language_servers` preference maps languages to absolute executable paths, for example `{"go":"/opt/homebrew/bin/gopls"}`. Manual requests include same-language modified buffers in the requested project. Go requests disable proxy and VCS downloads. Hover and local definition share the open-buffer overlay. Receiver hints in reference results are heuristic. Use precise references in a trusted project for type checking.
- Set wrapping, line numbers, indent guides, format on save and local history retention in Settings. The history entry cycles through 0, 7, 14 and 30 days. Zero disables new captures. Preferences JSON still accepts custom limits and exclusion patterns.

## Editing and review

- On open, Folio reads `indent_style`, `indent_size` and `tab_width` from matching `.editorconfig` sections up to `root = true`. It supports basic globs, 1–16 columns and configuration files up to 64 KiB. Defaults are tabs for Go, four spaces for Python and Rust, and two spaces otherwise.
- Select text to sort lines, remove duplicate lines or change case in Commands. **Trim trailing whitespace** acts on the selection or the full buffer when nothing is selected.
- **Import UTF-16 or GBK copy** reads up to 4 MiB into a new UTF-8 scratch tab. It uses the BOM first, then strict UTF-8, then GBK. Check the result, especially when the same bytes could represent multiple encodings. Saving prompts for a new destination.
- **Stage hunk at cursor** stages one Git diff hunk from a saved, tracked file. **Unstage hunk at cursor** maps the current line to the index and rejects a cursor inside an unstaged edit. Git can group nearby changes into the same hunk. Check **Staged diff** before committing.

- ⌘ S stages and syncs a temporary file on a worker before a final foreground content check and replacement. The saving indicator stays visible while the request is in flight. Edits made during saving remain dirty. Another save queues the latest revision. Mixed LF and CRLF files retain line endings using a bounded line diff.
- ⌘ N creates a scratch tab. Save prompts for a destination. Closing a modified tab offers to save or discard changes. Unsaved drafts are stored outside the project.
- Click a file in Explorer to preview, double click to keep it, or bookmark the active tab to pin it. Drag tabs to reorder. Ctrl Tab switches to the previous open tab. **Recent files** and **Recent projects** are available in Commands.
- The default target is 16 fully highlighted buffers. Inactive clean buffers can be unloaded and reopened at their saved cursor. This releases their undo history. Buffers edited in this session stay live after save to retain undo history. Inactive saved buffers can release their syntax highlighters until selected again. These buffers, conflicted tabs, pins and split panes can exceed the target. Close tabs to release their editors.
- Ctrl Space completes identifiers from open buffers of the same language. Use ⌘ / to toggle comments, Option ↑ or ↓ to move lines, Shift Option ↑ or ↓ to copy lines, and ⌘ Shift K to delete a line. The system input switcher may intercept Ctrl Space.
- **Stage file** and **Unstage file** affect the active saved file. **Staged diff** shows its staged changes. Right-click a tab for pinning, splitting and closing other clean tabs. Terminal controls create, cycle and close individual sessions. The PTY follows window size and renders ANSI foreground and background colors. Drag over terminal text to select it. Use ⌘ C on Mac or Ctrl Shift C elsewhere to copy. Paste respects terminal bracketed paste mode.


Open two tabs to split. Select **Changes** to list Git changes, then **File diff** for a comparison against HEAD including current unsaved edits to tracked files. **Restore current change from HEAD** applies the change under the cursor to the buffer only. Undo or review before saving. **Line history**, **Switch branch** and **Open Git worktree** use the system Git installation. The terminal runs your shell in the selected folder. Hiding the terminal leaves the process running. Use **Close terminal** to end it.

Folio keeps unsaved drafts locally, outside the repository. On the first change to a clean buffer of up to 16 KiB, Folio attempts to write a draft before returning from the change handler, outside IME composition. This can delay that edit on a slow disk. Larger buffers and subsequent changes use background snapshots. Abrupt termination can lose pending changes. A recorded draft still needs Save to update the file on disk. When another tool changes an open file, clean buffers reload. For modified buffers the conflict banner offers comparison, saving a copy, and a confirmed reload. On macOS and Linux, untouched open files can follow a rename within the same directory when identity and content match. For other moves or deletions the editor keeps the open text and does not recreate the old path on Save. Use **Save a copy** to recover it. Folio doesn't merge conflicts. Drafts, session paths and the index are stored as plaintext on your device. The index includes token vocabulary and file associations. The v3 index stores function metadata in a new cache. Previous cache files remain on disk.

## CLI and verification

```sh
cargo test --locked
cargo test --locked -- --ignored   # requires gopls
target/release/folio --smoke        # requires a desktop
python3 scripts/edit_probe.py target/release/folio
target/release/folio --index examples/ledger
target/release/folio --symbols examples/ledger Balance
python3 scripts/perf.py examples/ledger --million
```

Build with `--no-default-features` to omit the desktop. Run `folio --mcp /absolute/project` as a local stdio server. Its only tool, `symbols`, takes a string `prefix` and returns relative paths with zero-based rows and byte columns. The client receives source signatures. Only connect a client you trust.

The [design brief](docs/design.md) and [concept image](docs/concept.png) describe the initial visual direction.

### Preferences and external tools

Choose **Open preferences** in Settings. The local JSON profile includes `live_tabs`, `wrap`, `line_numbers`, `indent_guides`, `format_on_save`, `formatters` and `tools`. Save the preferences file and reopen buffers for editor display changes. Zoom persists independently. The optional user-defined tool mechanism uses processes, with no plugins loaded from workspace directories.

For example, add a command under `tools` and run it from **External tools** in the command palette.

```json
{
  "tools": {
    "Count words": ["/usr/bin/wc", "-w"]
  }
}
```

The executable receives the active text on standard input, the file path in `FOLIO_FILE` and the containing directory as its working directory. Output opens in a read-only pane. Only configure trusted commands. They run with your user permissions. Formatters use the same argument-array convention and replace the buffer on success. Go, Rust, Python and Dart use installed gofmt, rustfmt, Ruff and dart respectively. JSON formatting is built in. Format on save is opt-in for configured formatters. Commands have a 15-second time limit.

### Remap workspace commands

Add a `keys.json` file beside `workspace.json` in your profile. Use the English command labels as keys and GPUI keystrokes as values. Saving from Folio reloads key assignments. Restart after external edits. For example, to move definition and reference navigation to familiar Mac shortcuts, use

```json
{
  "Go to definition": "cmd-b",
  "Possible references": "alt-f7",
  "Explorer": "cmd-1"
}
```
