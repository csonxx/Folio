"""Exercise the packaged desktop. Writes only in its isolated smoke directory."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

exe = Path(sys.argv[1] if len(sys.argv)>1 else "dist/Folio.app/Contents/MacOS/Folio").resolve()
env = dict(os.environ, FOLIO_EDIT_TEST="1")
proc = subprocess.Popen([exe,"--smoke"], env=env, text=True, stdout=subprocess.PIPE)
ok = False
try:
    for line in proc.stdout:
        print(line, end="", flush=True)
        if line.startswith("fixture "):
            root = Path(line.rstrip()[8:]).resolve()
            assert root.name=="sample" and root.parent.parent==Path(tempfile.gettempdir()).resolve()
            file = root/"outside.txt"
            moved = root/"renamed.txt"
            other = root/"nested"/"created.go"
            (root/"windows.txt").write_bytes(b"markerXYZ\r\n")
            (root/"unix.txt").write_bytes(b"markerXYZ\n")
            file.write_bytes(b"alpha\r\n")
        if line.startswith("external "):
            step=line.split()[1]
            if step=="overwrite":
                assert file.read_bytes()=="本地 alpha\r\n".encode()
                file.write_bytes(b"bravo\r\n")
            elif step=="atomic":
                tmp = root/"swap"
                tmp.write_bytes(b"delta\r\n")
                tmp.replace(file)
            elif step=="rename":
                file.rename(moved)
            elif step=="recreate":
                file.write_bytes(b"clean\n")
            elif step=="revert":
                file.write_bytes(b"clean\n")
            elif step=="conflict":
                file.write_bytes(b"other\n")
            elif step=="delete":
                assert file.read_bytes()==b"other\n"
                file.unlink()
            elif step=="nested":
                other.write_text("package nested\nfunc ExternalNeedle() {}\n")
            elif step=="remove_nested":
                other.unlink()
        ok |= "Folio editing OK" in line
    assert proc.wait(timeout=15)==0 and ok
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=10)
