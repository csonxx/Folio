"""Kill the disposable editor before a guaranteed backup, including on restored drafts."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import random
import subprocess
import tempfile
import threading
import time


def edit(revision, delay=None):
    args = [exe] if revision else [exe, target]
    env = dict(os.environ, FOLIO_HOME=str(profile), FOLIO_RECOVERY_PROBE=str(revision),
               FOLIO_RACE="1")
    proc = subprocess.Popen(args, stdout=subprocess.PIPE, text=True, env=env)
    timer = threading.Timer(15, proc.kill)
    timer.start()
    try:
        assert proc.stdout.readline().strip() == "edited"
        if delay is None:
            assert proc.stdout.readline().strip() == f"ready {revision}"
        else:
            time.sleep(delay / 1000)
        assert proc.poll() is None
    finally:
        timer.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.wait()


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("trials", nargs="?", type=int, default=5)
parser.add_argument("--restored", action="store_true",
                    help="measure the next edit on an already dirty, recovered tab")
args = parser.parse_args()
exe = args.binary.resolve()
results = Counter()
delays = [0, 10, 50, 100, 200, 500] * args.trials
random.Random(42).shuffle(delays)
for delay in delays:
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        profile = root / "profile"
        profile.mkdir()
        (profile / "probe.flag").touch()
        target = root / "recovery.txt"
        original = "revision 0 中文\n".encode()
        target.write_bytes(original)
        if args.restored:
            edit(0)
            original = b"external\n"
            target.write_bytes(original)
        revision = int(args.restored)
        edit(revision, delay)
        assert target.read_bytes() == original
        drafts = list((profile / "drafts").glob("[0-9a-f]" * 64))
        if drafts:
            assert len(drafts) == 1
            body = json.loads(drafts[0].read_bytes())["body"]
            if body == f"revision {revision + 1} 中文\n":
                results[delay] += 1
            else:
                assert args.restored and body == "revision 1 中文\n"
        else:
            assert not args.restored, "lost the previously acknowledged revision"
for delay in sorted(set(delays)):
    print(f"{delay} ms: {results[delay]}/{delays.count(delay)} persisted")
