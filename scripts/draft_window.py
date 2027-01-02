"""Measure loss before an acknowledged backup, without touching the user's profile."""
from pathlib import Path
from collections import Counter
import json
import os
import random
import subprocess
import sys
import tempfile
import threading
import time

exe = Path(sys.argv[1]).resolve()
results = Counter()
delays = [0, 10, 50, 100, 200, 500] * (int(sys.argv[2]) if len(sys.argv)>2 else 5)
random.Random(42).shuffle(delays)
for delay in delays:
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        profile = root / "profile"
        profile.mkdir()
        (profile / "probe.flag").touch()
        target = root / "recovery.txt"
        target.write_bytes("revision 0 中文\n".encode())
        proc = subprocess.Popen([exe, target], stdout=subprocess.PIPE, text=True,
                                env=dict(os.environ, FOLIO_HOME=str(profile),
                                         FOLIO_RECOVERY_PROBE="0", FOLIO_RACE="1"))
        timer = threading.Timer(15, proc.kill)
        timer.start()
        try:
            assert proc.stdout.readline().strip() == "edited"
            time.sleep(delay/1000)
        finally:
            timer.cancel()
            if proc.poll() is None:
                proc.kill()
            proc.wait()
        assert target.read_bytes() == "revision 0 中文\n".encode()
        drafts = list((profile/"drafts").glob("[0-9a-f]"*64))
        if drafts:
            assert len(drafts)==1 and json.loads(drafts[0].read_bytes())["body"]=="revision 1 中文\n"
            results[delay] += 1
for delay in sorted(set(delays)):
    print(f"{delay} ms: {results[delay]}/{delays.count(delay)} persisted")
