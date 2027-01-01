"""Kill only test children in a disposable profile after the normal backup timer."""
from pathlib import Path
import tempfile, os, subprocess, sys, threading

exe = Path(sys.argv[1]).resolve()
count = int(sys.argv[2]) if len(sys.argv)>2 else 100
with tempfile.TemporaryDirectory() as d:
    root = Path(d)
    profile = root / "profile"
    profile.mkdir()
    (profile/"probe.flag").touch()
    p = root / "recovery.txt"
    p.write_text("revision 0 中文\n", encoding="utf-8")
    for i in range(count + 1):
        if i:
            p.write_text(f"external {i}\n", encoding="utf-8")
        args = [exe] if i else [exe, p]
        proc = subprocess.Popen(args, env=dict(os.environ,FOLIO_HOME=str(profile),
                                FOLIO_RECOVERY_PROBE=str(i)),stdout=subprocess.PIPE,text=True)
        timeout = threading.Timer(15,proc.kill)
        timeout.start()
        try:
            assert proc.stdout.readline().strip()==f"ready {i}",i
            if i:
                assert p.read_text()==f"external {i}\n"
        finally:
            timeout.cancel()
            proc.kill()
            proc.wait()
        if i%10==0 or i==count:
            print(f"Recovered {i}/{count}",flush=True)
