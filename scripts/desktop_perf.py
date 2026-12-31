"""Measure only the process we launch in an isolated profile, on macOS or Linux."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from perf import million


def cpu_seconds(pid):
    value = subprocess.check_output(["ps", "-p", str(pid), "-o", "time="], text=True)
    seconds = 0.0
    for field in value.strip().split(":"):
        seconds = seconds * 60 + float(field)
    return seconds


def measure(binary, paths, profile, idle):
    with tempfile.TemporaryFile() as log:
        start = time.monotonic()
        proc = subprocess.Popen(
            [binary, *paths], stderr=log,
            env=dict(os.environ, FOLIO_HOME=str(profile), FOLIO_METRICS="1")
        )
        try:
            ready = None
            peak = 0
            while time.monotonic() - start < 180:
                if proc.poll() is not None:
                    raise RuntimeError(os.pread(log.fileno(), 8192, 0).decode())
                report = os.pread(log.fileno(), 8192, 0).decode(errors="replace")
                if ready is None and "folio.frame" in report:
                    ready = time.monotonic() - start
                rss = int(subprocess.check_output(["ps", "-p", str(proc.pid), "-o", "rss="]))
                peak = max(peak, rss)
                if "folio.index\n" in report:
                    raise RuntimeError("unexpected project indexing at startup")
                if ready is not None and report.count("folio.tree ") >= sum(p.is_dir() for p in paths):
                    time.sleep(2)
                    rss = int(subprocess.check_output(["ps", "-p", str(proc.pid), "-o", "rss="]))
                    result = dict(frame_ms=round(1000 * ready),
                                  sampled_peak_mib=round(max(peak, rss) / 1024, 1),
                                  rss_mib=round(rss / 1024, 1))
                    if idle:
                        before = cpu_seconds(proc.pid)
                        now = time.monotonic()
                        time.sleep(idle)
                        cpu = cpu_seconds(proc.pid) - before
                        result["idle_cpu_percent"] = round(100 * cpu / (time.monotonic() - now), 2)
                    print(json.dumps(result), flush=True)
                    return
                time.sleep(.015 if ready is None else .2)
            raise TimeoutError("window or explorer not ready")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("paths", type=Path, nargs="*")
    parser.add_argument("--binary",type=Path,default=Path("target/release/folio"))
    parser.add_argument("--million",action="store_true")
    parser.add_argument("--idle", type=int, default=0, help="sample idle CPU for N seconds")
    parser.add_argument("--ten", action="store_true", help="partition --million across ten roots")
    args = parser.parse_args()
    if args.ten and not args.million:
        parser.error("--ten requires --million")
    with tempfile.TemporaryDirectory() as tmp:
        if args.million:
            root=Path(tmp)/"million"
            million(root)
            if args.ten:
                roots = [root / str(i) for i in range(10)]
                for directory in roots:
                    directory.mkdir()
                for i, path in enumerate(sorted(root.glob("*.go"))):
                    path.rename(roots[i % 10] / path.name)
                args.paths.extend(roots)
                root = roots[0]
            else:
                args.paths.append(root)
            args.paths.append(root / "set0000.go")
        measure(args.binary.resolve(), args.paths, Path(tmp) / "profile", args.idle)
