"""Measure only the process we launch in an isolated profile, on macOS or Linux."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from perf import million


def measure(binary, paths, profile):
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
                if ready is not None and report.count("folio.index") >= sum(p.is_dir() for p in paths):
                    time.sleep(2)
                    rss = int(subprocess.check_output(["ps", "-p", str(proc.pid), "-o", "rss="]))
                    print(json.dumps(dict(frame_ms=round(1000*ready),
                                          sampled_peak_mib=round(max(peak,rss)/1024,1),
                                          rss_mib=round(rss/1024,1))),flush=True)
                    return
                time.sleep(.015 if ready is None else .2)
            raise TimeoutError("window or index not ready")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("paths", type=Path, nargs="*")
    parser.add_argument("--binary",type=Path,default=Path("target/release/folio"))
    parser.add_argument("--million",action="store_true")
    args=parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        if args.million:
            root=Path(tmp)/"million"
            million(root)
            args.paths.extend([root, root/"set0000.go"])
        measure(args.binary.resolve(),args.paths,Path(tmp)/"profile")
