# shredr
Context-aware smart disk cleaner &amp; project radar for developers. Detect stale projects, clean regenerable build artifacts, and freeze inactive repos.

## DevClean CLI preview

The current build only scans. It cannot delete or archive files. With stable Rust and Cargo installed, run these commands from the repository root.

```sh
cargo run -- scan .
cargo run -- scan . --stale-days 180 --format json
cargo test --workspace
```

Replace `.` with one project directory or a parent containing multiple projects. Ctrl+C requests cancellation. JSON goes to stdout and interactive progress goes to stderr. A cancelled scan exits with code 130. Inspect the report status and warnings before using partial results.

The Rayon walker classifies sibling entries before descending. Cargo workspace roots aggregate source activity and artifacts from declared members, respecting exclusions and separate repositories. Member paths support literal segments and one wildcard per segment. Other nested projects report separately. Rules in `rules/rules.toml` are compiled into the binary. Artifact paths are project-relative except recursive Python bytecode caches.

Activity uses the newest recognized source modification time, including editable STM32 .ioc files. Missing activity stays unknown. The default stale threshold is over 90 full days. Text uses decimal sizes. JSON retains logical bytes and includes durationMs and filesPerSecond. Hard links can count more than once, so totals may exceed actual space freed.

Safe is a heuristic rating for Python bytecode caches, recognized Cargo outputs and npm installations with consistent manifest and lock metadata. DevClean does not hash installed files, verify remote availability or run restore commands. Review local edits before removing any files.
