use devclean_core::*;
use std::{
    fs,
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime},
};
fn fixture(paths: &[&str]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for path in paths {
        let file = root.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, b"abc").unwrap();
    }
    root
}
fn run(root: &tempfile::TempDir, cancel: bool) -> ScanReport {
    scan(
        root.path(),
        ScanOptions {
            cancel: &AtomicBool::new(cancel),
            stale_days: 90,
            progress: &|_| {},
        },
    )
    .unwrap()
}
#[test]
fn dependencies_do_not_create_projects_or_refresh_activity() {
    let root = fixture(&[
        "package.json",
        "src/a.ts",
        "node_modules/demo/package.json",
        "node_modules/demo/index.js",
        "child/Cargo.toml",
        "child/main.rs",
        "child/target/x",
    ]);
    fs::File::options()
        .write(true)
        .open(root.path().join("src/a.ts"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(150 * 86400))
        .unwrap();
    let r = run(&root, false);
    assert_eq!(r.projects.len(), 2);
    assert_eq!(r.stale_projects, 1);
    assert_eq!(r.projects[0].staleness, "stale");
    assert_eq!(r.projects[0].artifacts[0].logical_bytes, 6);
    assert_eq!(r.caution_bytes, 9);
    assert!(root.path().join("child/target/x").exists());
}
#[test]
fn reject_ambiguous_embedded_output() {
    // Use a metadata marker because .ioc itself counts as editable source.
    let root = fixture(&[".cproject", "Debug/source.c", "Release/vendor/.git/config"]);
    let r = run(&root, false);
    assert_eq!(r.projects[0].artifacts.len(), 2);
    assert!(
        r.projects[0]
            .artifacts
            .iter()
            .all(|a| a.risk == Risk::Blocked)
    );
    assert_eq!(r.projects[0].staleness, "unknown");
}
#[test]
fn cache_classification() {
    let root = fixture(&[
        "pyproject.toml",
        "src/__pycache__/x.pyc",
        "other/__pycache__/x.py",
    ]);
    let r = run(&root, false);
    assert_eq!(r.safe_bytes, 3);
    assert_eq!(r.caution_bytes, 0);
}
#[test]
fn cancellation() {
    assert_eq!(run(&fixture(&["Cargo.toml"]), true).status, "cancelled")
}
#[test]
fn unrelated_build_is_ignored() {
    assert!(run(&fixture(&["build/demo.c"]), false).projects.is_empty())
}
#[test]
fn nested_platformio_output() {
    let r = run(
        &fixture(&["platformio.ini", ".pio/build/env/main.o", "src/main.cpp"]),
        false,
    );
    assert_eq!(r.caution_bytes, 3);
    assert_eq!(r.projects[0].staleness, "active");
}
#[cfg(unix)]
#[test]
fn skip_cycle() {
    let root = fixture(&["Cargo.toml", "target/x"]);
    std::os::unix::fs::symlink(root.path(), root.path().join("target/link")).unwrap();
    let r = run(&root, false);
    assert_eq!(r.status, "partial");
    assert_eq!(r.projects[0].artifacts[0].risk, Risk::Blocked);
}
