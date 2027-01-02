"""Measure the desktop's own RSS over three 200-file passes, in disposable profiles."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

app = Path(sys.argv[1]).resolve()
for mode in sys.argv[2:] or ("read", "save", "dirty"):
    start = time.monotonic()
    p = subprocess.Popen([app, "--smoke"], env=dict(os.environ, FOLIO_TAB_PROBE=mode),
                         stdout=subprocess.PIPE, text=True)
    peak = 0
    try:
        while p.poll() is None:
            result = subprocess.run(["ps", "-p", str(p.pid), "-o", "rss="],
                                    capture_output=True, text=True)
            if result.stdout.strip() and int(result.stdout) > 0:
                last = int(result.stdout)/1024
                peak = max(peak, last)
            if time.monotonic()-start > 240:
                raise TimeoutError(mode)
            time.sleep(.25)
        lines = p.stdout.read().splitlines()
        assert p.returncode == 0 and sum(x.startswith("round=") for x in lines)==3, lines
        print(json.dumps(dict(mode=mode, peak_mib=round(peak, 1), end_mib=round(last, 1),
                              seconds=round(time.monotonic()-start, 1), passes=lines)), flush=True)
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
