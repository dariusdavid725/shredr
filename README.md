# Shredr
Shredr finds inactive projects and helps developers review and recycle build artifacts.

## Benchmarks

On a Windows 11 SSD, **Shredr had the lowest median scan time** in both tests. Kondo used the least memory and had the lowest p95 on the larger workload. All three tools found every expected artifact directory in every run.

### CLI speed and memory

Each run starts a new process, finds the target directories and reports their sizes. Times include process startup, scanning and output, including Node.js startup for npkill. Each row summarizes 30 runs after a separate first run. Lower is better for time and memory.

| Workload | Tool | Targets found | Median | p95 | Peak memory |
| --- | --- | ---: | ---: | ---: | ---: |
| 8 Node.js projects | **Shredr 0.3.1** | 8/8 | **14.0 ms** | **27.4 ms** | 8.0 MiB |
| | [Kondo 0.9.0](https://github.com/tbillington/kondo) | 8/8 | 25.4 ms | 47.4 ms | **6.8 MiB** |
| | [npkill 1.0.0](https://github.com/voidcosmos/npkill) | 8/8 | 439.8 ms | 602.0 ms | 242.0 MiB |
| 12 Node.js + 12 Rust projects | **Shredr 0.3.1** | 24/24 | **115.7 ms** | 226.7 ms | 9.0 MiB |
| | Kondo 0.9.0 | 24/24 | 149.3 ms | **187.2 ms** | **6.8 MiB** |
| | npkill 1.0.0 | 24/24 | 581.4 ms | 777.9 ms | 287.4 MiB |

The fixtures contain 400 and 9,600 artifact files respectively. Peak memory is the largest child-process working set observed across measured runs. These are synthetic, read-only tests on one machine. Different size definitions, validation rules and output formats affect the results. Detection here measures matching paths only. It says nothing about whether a folder is safe to remove.

[Methodology and first-run results](docs/benchmarks.md) · [Raw samples](docs/cli-windows.csv) · [Reproduction script](scripts/compare-tools.py)

### Shredr rescan performance

On a separate, unchanged tree of 9,263 files, Shredr 0.3.1 reduced median engine time by **91.3%** when both monitored artifact folders could be reused. This test runs inside one process and excludes startup, report persistence and desktop rendering.

| Shredr engine | Full scan median | Rescan median | Full scan p95 | Rescan p95 |
| --- | ---: | ---: | ---: | ---: |
| [0.3.0](docs/review-0.3.0.md) | 13.37 ms | 2.25 ms | 16.24 ms | 4.38 ms |
| [0.3.1](docs/review-0.3.1.md) | 64.51 ms | 5.62 ms | 77.12 ms | 6.31 ms |

Both operations took longer in 0.3.1. The release added Windows file identity and size checks after tests exposed stale sizes when files were edited through hard links. The percentage compares two scan modes within 0.3.1.

## Which tool fits your workflow?

| Tool | Example workflow | What to look for |
| --- | --- | --- |
| Shredr | Review inactive projects before recycling build outputs | Source activity, risk explanations, restore commands and a JSON plan |
| [Kondo](https://github.com/tbillington/kondo) | Find older projects from a terminal | Project detection and an age cutoff such as `--older 3M` |
| [npkill](https://github.com/voidcosmos/npkill) | Select several dependency or cache folders interactively | Built-in and custom profiles, explicit target names and multi-select |
| [WizTree](https://diskanalyzer.com/) | Identify large files anywhere on a Windows drive | A visual treemap and direct NTFS Master File Table scanning |

WizTree is included for workflow context only. A volume inventory answers a different question from locating project artifacts, so it has no timing row above.

## Shredr 0.3.1

Editing the folder or inactivity threshold makes the last report read-only. Choose **Return to report** to restore its folder, threshold and selection, or complete a scan with the new settings. A cancelled or failed scan keeps the previous selection. A project counts as changed once when its files, artifacts, ecosystem membership, workspace membership or activity category change. Changing the threshold alone only affects the count when it reclassifies a project.

Windows queries current artifact file sizes and identities. Known hard-linked trees bypass reuse. Reused, partial and saved sizes are estimates. Use **Full scan** to refresh measurements. Cleanup checks each file through a fresh handle and skips folders it cannot verify. Space still referenced by another link cannot be reclaimed by removing one path.

See [0.3.1 review notes](docs/review-0.3.1.md) for measurements and limitations.

## Shredr 0.3.0

**Project Radar** filters the list by activity. Use All to clear the activity filter. The byte totals cover selected or eligible artifacts and exclude project sources. The activity counts cover the entire scan.

**Progressive results** show completed projects while scanning. The preview is read-only. Cancelling preserves the previous report and selection. On reopening Shredr, a dated preview may appear for the last directory. Scan to enable selection.

**Rescan** measures sources again and reviews project metadata. Windows can reuse measurements for unchanged artifact trees monitored in this session. **Full scan** discards those measurements. The changed count includes new, removed and modified projects. The reused count covers artifact folders. Cleanup still runs an independent full scan and checks each folder again.

The desktop stores one local report with paths and diagnostics in the application cache directory. It is never loaded into the cleanup session. See [0.3.0 review notes and measurements](docs/review-0.3.0.md).

## Shredr 0.2.0

Open a project or review a selection to inspect the observed evidence, outstanding checks and up to three sorted paths per artifact. Paths are relative to the artifact. The CLI and JSON exports include the same findings. JSON schema 2 adds `diagnostics` with `observed`, `unverified`, `issueCount` and `examples`. The count describes path findings, not every outstanding check. Matching npm integrity fields do not verify installed file contents. Tauri assets and .vite-temp have no blanket exemption.

The Windows application identifier is now `app.shredr.desktop`. A new WebView2 profile may start with default preferences. See [scan measurements](docs/scan-0.2.0.md) for the diagnostic cost and parallelism experiments.

## Shredr desktop preview

The desktop app combines Tauri 2, React and the same Rust engine as the CLI. Install Node.js 22.16 or newer, stable Rust and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/). From the repository root run

```sh
npm ci
npm run tauri dev
```

For a standalone debug executable run `npm run desktop`. On Windows launch `target\debug\Shredr.exe` with WebView2 installed. The Vite page by itself lacks the native folder picker and scanner.

Browse for a directory or paste an absolute path, then start a scan. The last directory and inactivity threshold are saved locally. Cancelling leaves the previous report on screen. Select a row to inspect artifacts and copy restore instructions. Filters narrow the project list. The header checkbox toggles safe artifacts in matching projects. A project checkbox includes caution items too. Blocked artifacts cannot be selected. Selection only calculates a logical size.

Open **Review selection** to inspect selected artifacts across all filters. Exclude individual entries or all caution items, then use **Export JSON** with a new filename. The plan includes local project paths, scan warnings, logical bytes and restore instructions. Export never runs cleanup or overwrites an existing file.

### Cleanup on Windows

Stop builds, check local edits, then choose **Move to Recycle Bin** in the review panel. Confirm the folder count and scan root in the Windows dialog. Shredr rescans the original root and skips missing, blocked or changed items. It rechecks each selected folder immediately before recycling. It compares scan evidence and file metadata, without hashing file contents or locking folders against concurrent writes. Cleanup requires a fixed local drive. The report lists each result. Scan again to refresh totals.

Restore items through the Windows Recycle Bin. Logical bytes moved still occupy space while in the bin. Shredr does not empty it. If Windows offers permanent deletion, cancel.

## Shredr CLI preview

The CLI only scans. With stable Rust and Cargo installed, run these commands from the repository root.

```sh
cargo run -- scan .
cargo run -- scan . --stale-days 180 --format json
cargo test --workspace
```

Replace `.` with one project directory or a parent containing multiple projects. Ctrl+C requests cancellation. JSON goes to stdout and interactive progress goes to stderr. A cancelled scan exits with code 130. Inspect the report status and warnings before using partial results.

The Rayon walker classifies sibling entries before descending. Cargo workspace roots aggregate source activity and artifacts from declared members, respecting exclusions and separate repositories. Member paths support literal segments and one wildcard per segment. Other nested projects report separately. Rules in `rules/rules.toml` are compiled into the binary. Artifact paths are project-relative except recursive Python bytecode caches.

Activity uses the newest recognized source modification time, including editable STM32 .ioc files. Missing activity stays unknown. The default stale threshold is over 90 full days. Text uses decimal sizes. JSON retains logical bytes and includes durationMs and filesPerSecond. Hard links can count more than once, so totals may exceed actual space freed.

Safe is a heuristic rating for Python bytecode caches, recognized Cargo outputs and npm installations with consistent manifest and lock metadata. Shredr does not hash installed files, verify remote availability or run restore commands. Review local edits before removing any files.

## Verification

Run `npm test`, `npm run build`, `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings`. The Windows recycle smoke test is opt-in because it moves a temporary fixture to the bin. For repeated read-only measurements build with `cargo build --locked -p shredr-cli`, then run `./scripts/measure.ps1 -Roots @('C:\Projects','D:\Projects') -Runs 5` with existing directories.

Node projects ignore activity from dist when supported by a TypeScript outDir or a recognized Vite or tsc build command. Nested project discovery continues. This activity rule never selects dist for cleanup. npm scopes with unknown entries are excluded from bulk safe selection. The Windows application is Shredr.exe. The separate terminal command is shredr-cli.

### Windows desktop test

Build with `cargo build --locked -p shredr-desktop --features custom-protocol` after `npm run build`, then run `npm run test:desktop` in an interactive Windows session with WebView2. The test uses an isolated profile, scans two disposable projects, cancels and confirms native dialogs, checks a partial cleanup, rescans and restores the temporary cache from the Recycle Bin. The Shell checks folder metadata again in PreDeleteItem. There is still a small interval between the callback and the filesystem move.
