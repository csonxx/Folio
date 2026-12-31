"""Time cold and warm index passes in a fresh profile. No project writes."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

def million(root):
    root.mkdir()
    for i in range(1000):
        with (root / f"set{i:04}.go").open("w") as f:
            f.write("package perf\n\n")
            for j in range(166):
                f.write(f"func Transform{i:04}{j:03}(x int) int {{\n"
                        "    if x < 0 {\n        return -x\n    }\n"
                        f"    return x + {j}\n}}\n")
            f.write(f"\nconst Set{i:04} = {i}\n")

def main():
    p=argparse.ArgumentParser()
    p.add_argument("roots", type=Path, nargs="*")
    p.add_argument("--binary",type=Path,default=Path("target/release/folio"))
    p.add_argument("--million",action="store_true")
    args=p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        if args.million:
            fixture=Path(tmp)/"million"
            million(fixture)
            args.roots.append(fixture)
        for i,root in enumerate(args.roots):
            env=dict(os.environ,FOLIO_HOME=str(Path(tmp)/str(i)))
            raw=subprocess.check_output([str(args.binary.resolve()),"--bench",str(root)],env=env)
            metrics=json.loads(raw)
            print(i,metrics,flush=True)
            assert metrics["warm_updated"]==0, "Files changed during run"

if __name__=="__main__":
    main()
