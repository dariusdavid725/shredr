# Windows CLI benchmark

Measured on 13 December 2026 using Shredr [83a3b8f](https://github.com/dariusdavid725/shredr/commit/83a3b8f), Kondo 0.9.0 and npkill 1.0.0. The comparison asks how long it takes to launch a CLI, locate a known set of generated directories and print a size report. No files are selected for deletion.

## Environment

- Windows 11 Education, build 26300, NTFS on SSD, standard user
- Intel Core i7-14650HX, 24 logical processors, default worker settings
- Cargo 1.100.1, release builds for Shredr and Kondo
- Node.js 22.16.0 running the installed npkill CLI directly, without npx
- CPython 3.13.17 for fixture generation, timing and result validation

## Reproduce

From the repository root in PowerShell, with Cargo, Node.js and CPython available, run the following. Choose a working directory outside AppData and other sensitive folders that npkill excludes. The output path must be new.

```powershell
$tools = Join-Path $env:TEMP ("shredr-tools-" + [guid]::NewGuid())
cargo build --locked --release -p shredr-cli
cargo install --locked kondo --version 0.9.0 --root $tools
npm.cmd install --prefix $tools npkill@1.0.0 --ignore-scripts --no-audit --no-fund
python scripts/compare-tools.py --tools $tools --output my-results.csv
```

The [runner](../scripts/compare-tools.py) creates a disposable directory inside the checkout for each workload. Only that directory is scanned. It is removed when the workload finishes. The runner does not scan your real projects.

| Tool | Invocation, with ROOT standing for the fixture path |
| --- | --- |
| Shredr | `shredr-cli scan ROOT --format json` |
| [Kondo](https://github.com/tbillington/kondo) | `kondo --dry-run ROOT` |
| [npkill](https://github.com/voidcosmos/npkill) | `node node_modules/npkill/lib/cli.js --json --dry-run -t node_modules,target -d ROOT` |

## Workloads

Every project has a manifest and one source file outside the target. Each artifact file contains 4,096 bytes. Node projects have JavaScript files under `node_modules/pkgNN`. Rust projects have binary files under `target/debug/pkgNN`.

| Fixture | Projects | Folders per target | Files per folder | Total files including sources and manifests | Logical artifact bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Node | 8 Node | 5 | 10 | 416 | 1,638,400 |
| Mixed | 12 Node, 12 Rust | 20 | 20 | 9,648 | 39,321,600 |

The harness checks the exact target paths and count on every invocation, including the first. It checks logical bytes for Shredr, positive sizes for npkill and a printed size field for Kondo. Only the paths are scored across tools. The tools differ in project discovery, metadata checks, size semantics and formatting. No conclusions about size accuracy, false positives on unrelated trees, safety ratings or recovered disk space follow from this fixture.

## Timing and memory

Each workload runs once per tool before 30 measured rounds. The starting tool rotates each round. Each invocation gets a new process. The monotonic timer starts before launching it and stops when the process has exited and its output has been collected. Parsing, path checks and fixture creation happen outside the timer. The filesystem cache is not flushed. The first observation therefore does not represent a controlled cold start.

| Fixture | Tool | First run | Median | p95 | Maximum peak working set |
| --- | --- | ---: | ---: | ---: | ---: |
| Node | Shredr | 15.65 ms | 14.00 ms | 27.40 ms | 7.99 MiB |
| Node | Kondo | 21.83 ms | 25.40 ms | 47.40 ms | 6.79 MiB |
| Node | npkill | 411.54 ms | 439.78 ms | 602.05 ms | 241.96 MiB |
| Mixed | Shredr | 136.98 ms | 115.67 ms | 226.72 ms | 9.00 MiB |
| Mixed | Kondo | 171.05 ms | 149.27 ms | 187.18 ms | 6.80 MiB |
| Mixed | npkill | 646.78 ms | 581.44 ms | 777.91 ms | 287.38 MiB |

In the [raw CSV](cli-windows.csv), run 0 is the first run. The median averages the 15th and 16th sorted durations for runs 1–30. The nearest-rank p95 is the 29th. Windows K32GetProcessMemoryInfo supplies PeakWorkingSetSize for each direct child process. The table reports the maximum of the 30 measured peaks in MiB. It excludes the Python harness and any separate descendant processes.

The [in-process rescan benchmark](../crates/shredr-core/examples/rescan.rs) uses a separate dataset and timer. Comparing its times with fresh CLI processes would mix two different operations.
