"""Read-only CLI comparison on disposable Windows fixtures. See docs/benchmarks.md."""
import argparse
import csv
import ctypes
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ["Shredr", "Kondo", "npkill"]


class Counters(ctypes.Structure):
    _fields_ = [("size", ctypes.c_uint32), ("faults", ctypes.c_uint32)] + [
        (field, ctypes.c_size_t) for field in
        ("peak", "current", "peak_paged", "paged", "peak_nonpaged",
         "nonpaged", "pagefile", "peak_pagefile")
    ]


def measure(command):
    start = time.perf_counter_ns()
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          stdin=subprocess.DEVNULL) as child:
        stdout, stderr = child.communicate()
        elapsed = (time.perf_counter_ns() - start) / 1e6
        if child.returncode:
            raise RuntimeError(stderr.decode(errors="replace"))
        mem = Counters()
        mem.size = ctypes.sizeof(mem)
        # CPython retains the Windows process handle until the Popen object is released.
        if not ctypes.windll.kernel32.K32GetProcessMemoryInfo(
                ctypes.c_void_p(int(child._handle)), ctypes.byref(mem), mem.size):
            raise ctypes.WinError()
    return stdout.decode("utf-8"), elapsed, mem.peak / 2**20


def fixture(root, mixed):
    expected = set()
    for i in range(24 if mixed else 8):
        rust = mixed and i % 2
        project = root / f"project{i:02}"
        project.mkdir()
        if rust:
            (project / "Cargo.toml").write_text(f"[package]\nname='app{i}'\nversion='0.1.0'\n")
            (project / "src").mkdir()
            (project / "src/main.rs").write_text("fn main() {}")
            target = project / "target"
        else:
            (project / "package.json").write_text(json.dumps({"name": f"app{i}"}))
            (project / "index.js").write_text("export default 1;")
            target = project / "node_modules"
        expected.add(target)
        for group in range(20 if mixed else 5):
            folder = (target / "debug" if rust else target) / f"pkg{group:02}"
            folder.mkdir(parents=True)
            for file in range(20 if mixed else 10):
                ext = "bin" if rust else "js"
                (folder / f"file{file:02}.{ext}").write_bytes(b"x" * 4096)
    return expected


def validate(tool, output, expected, bytes_per_target):
    if tool == "Shredr":
        data = json.loads(output)
        if data["status"] != "complete":
            raise ValueError(data["warnings"])
        found = [Path(p["path"]) / a["relativePath"] for p in data["projects"]
                 for a in p["artifacts"] if a["logicalBytes"] == bytes_per_target]
    elif tool == "npkill":
        found = [Path(r["path"]) for r in json.loads(output)["results"] if r["size"] > 0]
    else:
        found = []
        for parent, target in re.findall(
                r"(?m)^(.+?) (?:Cargo|Node) project [^\n]*\n[^\n]*? (target|node_modules) \([^)]+\)",
                output):
            found.append(Path(parent) / target)
    if set(found) != expected or len(found) != len(expected):
        raise ValueError(f"{tool}: expected {len(expected)} paths, got {len(found)}\n{output[:400]}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tools", type=Path, required=True, help="Local npm prefix and Cargo install root")
    parser.add_argument("--rounds", type=int, default=30)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if os.name != "nt" or args.rounds < 1:
        parser.error("Use Windows and at least one measured round")
    tools = args.tools.resolve()
    rows = []
    for case in ("node", "mixed"):
        with tempfile.TemporaryDirectory(prefix="shredr-cli-", dir=ROOT) as folder:
            root = Path(folder)
            expected = fixture(root, case == "mixed")
            commands = {
                "Shredr": [ROOT / "target/release/shredr-cli.exe", "scan", root, "--format", "json"],
                "Kondo": [tools / "bin/kondo.exe", "--dry-run", root],
                "npkill": ["node", tools / "node_modules/npkill/lib/cli.js", "--json",
                           "--dry-run", "-t", "node_modules,target", "-d", root],
            }
            for n in range(args.rounds + 1):
                for i in range(len(TOOLS)):
                    tool = TOOLS[(n + i) % len(TOOLS)]
                    out, ms, peak = measure(commands[tool])
                    validate(tool, out, expected, 4096 * (400 if case == "mixed" else 50))
                    rows.append(dict(case=case, run=n, tool=tool, targets=len(expected),
                                     wall_ms=round(ms, 4), peak_mib=round(peak, 4)))
            for tool in TOOLS:
                series = [r for r in rows if r["case"] == case and r["tool"] == tool]
                times = sorted(r["wall_ms"] for r in series[1:])
                print(case, tool, "first/median/p95 ms, max peak MiB:",
                      series[0]["wall_ms"], statistics.median(times),
                      times[math.ceil(0.95 * len(times)) - 1],
                      max(r["peak_mib"] for r in series[1:]), flush=True)
    with args.output.open("x", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    main()
