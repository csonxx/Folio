"""Repeat the desktop read probe or soak an isolated workspace. macOS and Linux."""
import argparse
from collections import defaultdict
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile
import time


def run(cmd, env, seconds, interval, prefix):
    rss = []
    start = time.monotonic()
    # Keep structured samples separate from concurrent worker diagnostics.
    with prefix.with_suffix(".log").open("x") as log, prefix.with_suffix(".tsv").open("x") as out, \
            prefix.with_suffix(".metrics").open("x") as metrics:
        p = subprocess.Popen(cmd, env=env, stdout=log, stderr=metrics)
        try:
            while p.poll() is None:
                elapsed = time.monotonic() - start
                if elapsed > seconds:
                    raise TimeoutError(prefix)
                data = subprocess.run(["ps", "-p", str(p.pid), "-o", "rss=,pcpu="],
                                      capture_output=True, text=True).stdout.split()
                if len(data) == 2 and int(data[0]) > 0:
                    rss.append(int(data[0]))
                    print(round(elapsed, 3), *data, sep="\t", file=out, flush=True)
                time.sleep(interval)
            if p.returncode:
                raise RuntimeError(f"exit {p.returncode}, see {prefix}.log")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    text = prefix.with_suffix(".log").read_text(errors="replace")
    text += "\n" + prefix.with_suffix(".metrics").read_text(errors="replace")
    return text, {"peak_mib": round(max(rss)/1024, 2), "end_mib": round(rss[-1]/1024, 2)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--soak", type=int, help="duration in seconds")
    parser.add_argument("--read", nargs=3, metavar=("ROOT", "FILE", "SYMBOL"))
    parser.add_argument("--cold", type=int, default=1)
    parser.add_argument("--repeat", type=int, default=0)
    parser.add_argument("--symbols-first", action="store_true", help="run symbol queries before text queries")
    parser.add_argument("--hidden", action="store_true", help="model timings only, without focus or window presentation")
    parser.add_argument("--idle", type=int, default=30)
    args = parser.parse_args()
    if bool(args.soak) == bool(args.read) or not (0 <= args.repeat <= 1000 and args.cold > 0):
        parser.error("use --soak SECONDS or --read ROOT FILE SYMBOL")
    binary = args.binary.resolve()
    args.output.mkdir(parents=True, exist_ok=True)
    groups = defaultdict(list)
    stats = []
    positions = {}
    for index in range(1 if args.soak else args.cold):
        prefix = args.output / f"run-{index:03d}"
        with tempfile.TemporaryDirectory() as home:
            env = {k:v for k,v in os.environ.items() if not k.startswith("FOLIO_")}
            env["FOLIO_HOME"] = home
            if args.soak:
                env["FOLIO_SOAK_SECONDS"] = str(args.soak)
                log, mem = run([binary, "--smoke"], env, args.soak+120, min(10, args.soak/10), prefix)
                assert "Folio soak OK" in log, prefix
            else:
                if args.symbols_first:
                    env["FOLIO_SYMBOLS_FIRST"]="1"
                if args.hidden:
                    env["FOLIO_PROBE_HIDDEN"]="1"
                env.update(FOLIO_METRICS="1", FOLIO_PROBE_IDLE=str(args.idle),
                           FOLIO_PROBE_REPEATS=str(args.repeat))
                log, mem = run([binary, "--read-probe", *args.read], env,
                               600 + args.repeat*90 + args.idle, .2, prefix)
                rows = [json.loads(s[7:]) for s in log.splitlines() if s.startswith("sample ")]
                assert len(rows) == 11+3*args.repeat, prefix
                counts = {}
                for row in rows:
                    key = row["mode"] + ("-all" if row["all"] else "-local")
                    if row["limited"] or row["changed"]:
                        raise RuntimeError(f"incomplete sample {key}, see {prefix}.log")
                    if key in counts and counts[key] != row["count"]:
                        raise RuntimeError(f"inconsistent hit count {key}")
                    if row.get("positions") and positions.setdefault(key, row["positions"]) != row["positions"]:
                        raise RuntimeError(f"result locations changed for {key}")
                    phase = "-repeat" if key in counts else "-first"
                    counts[key] = row["count"]
                    for field in ["first_us", "total_us"]:
                        if row[field] is not None:
                            groups[key+phase+"-"+field].append(row[field])
                mem["counts"] = counts
                mem["scan_errors"] = sum(int(s.split("errors=")[1]) for s in log.splitlines()
                                         if s.startswith("folio.search ") and "errors=" in s)
                if mem["scan_errors"]:
                    raise RuntimeError(f"unreadable files in {prefix}.log")
        stats.append(mem)
        print(json.dumps(mem), flush=True)
        summary = {}
        for key, data in sorted(groups.items()):
            data.sort()
            n = len(data)
            summary[key] = dict(n=n, p50=data[math.ceil(n*.5)-1], p95=data[math.ceil(n*.95)-1], max=data[-1])
        (args.output/"summary.json").write_text(json.dumps({"trials": stats, "times": summary, "positions": positions}, indent=2))


if __name__ == "__main__":
    main()
