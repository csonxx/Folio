# Measuring Folio

The CLI and window probes measure separate parts of the application. Use the same machine, source revision, and power mode to compare runs. A new Folio profile starts with no symbol database. Filesystem and system caches may still be warm.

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
python3 scripts/desktop_perf.py
python3 scripts/desktop_perf.py examples/ledger examples/ledger/internal/accounts/service.go
python3 scripts/desktop_perf.py --million
```

The desktop probe starts a separate native process with a temporary workspace and measures launch to the first frame callback. Polling and process scheduling add overhead. It samples RSS with ps and takes its final reading two seconds after indexing. This is process resident memory, not private allocations or total system memory. It does not cover optional language servers. Run the probe on a graphical desktop with the default build features.
