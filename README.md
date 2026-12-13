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

The Rayon walker classifies sibling entries before descending. Each nested project owns its own artifacts and source activity. Rules in `rules/rules.toml` are compiled into the binary. Markers support one wildcard matching one or more characters. Artifact paths are project-relative except recursive Python bytecode caches.

Activity uses the newest recognized source modification time, including editable STM32 .ioc files. Missing activity stays unknown. The default stale threshold is over 90 full days. Results show logical bytes, which can count hard-linked files more than once. They do not predict actual disk space freed. Restore hints are informational. Only Python bytecode-only caches currently receive a safe rating. Dependency manifests and lockfiles have not been verified for reproducibility.
