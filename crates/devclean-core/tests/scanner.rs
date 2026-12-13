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
fn workspace_owns_member_activity_and_artifacts_once() {
    let root = fixture(&[
        "crates/a/Cargo.toml",
        "crates/a/src/view.rs",
        "crates/a/target/bin",
        "crates/b/Cargo.toml",
    ]);
    fs::write(
        root.path().join("Cargo.toml"),
        "[workspace]\nmembers=['crates/*']\nexclude=['crates/b']",
    )
    .unwrap();
    let r = run(&root, false);
    assert_eq!(r.projects.len(), 2);
    let p = &r.projects[0];
    assert_eq!(p.workspace_members, ["crates/a"]);
    assert_eq!(p.staleness, "active");
    assert_eq!(p.artifacts[0].relative_path, "crates/a/target");
    assert_eq!(r.caution_bytes, 3);
    assert!(r.duration_ms > 0. && r.files_per_second > 0.);
    assert!(!p.path.starts_with(r"\\?\"));
}
#[test]
fn distinguish_cargo_generated_sources() {
    let root = fixture(&["target/debug/build/serde/abcde01234567890/out/private.rs"]);
    for (name, data) in [
        ("Cargo.toml", "[workspace]"),
        (
            "target/CACHEDIR.TAG",
            "Signature: 8a477f597d28d172789f06886806bc55",
        ),
        ("target/.rustc_info.json", r#"{"rustc_fingerprint":1}"#),
    ] {
        fs::write(root.path().join(name), data).unwrap();
    }
    assert_eq!(run(&root, false).projects[0].artifacts[0].risk, Risk::Safe);
    fs::write(root.path().join("target/debug/manual.rs"), "source").unwrap();
    assert_eq!(
        run(&root, false).projects[0].artifacts[0].risk,
        Risk::Blocked
    );
}
#[test]
fn npm_requires_matching_installed_metadata() {
    let root = fixture(&[".next/BUILD_ID", "node_modules/demo/index.js"]);
    let manifest = r#"{"name":"app","dependencies":{"demo":"1"},"scripts":{"build":"next build"}}"#;
    let entry = format!(
        r#"{{"version":"1","integrity":"sha512-{}"}}"#,
        "A".repeat(88)
    );
    for (name, extra) in [
        ("package-lock.json", format!(r#""":{manifest},"#)),
        ("node_modules/.package-lock.json", String::new()),
    ] {
        fs::write(
            root.path().join(name),
            format!(r#"{{"lockfileVersion":3,"packages":{{{extra}"node_modules/demo":{entry}}}}}"#),
        )
        .unwrap();
    }
    let path = root.path().join("package.json");
    fs::write(&path, manifest).unwrap();
    let r = run(&root, false);
    assert_eq!(r.projects[0].artifacts[0].restore, "npm run build");
    assert_eq!(r.projects[0].artifacts[1].risk, Risk::Safe);
    fs::write(path, manifest.replace('1', "2")).unwrap();
    assert_eq!(
        run(&root, false).projects[0].artifacts[1].risk,
        Risk::Caution
    );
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
