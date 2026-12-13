use shredr_core::*;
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

#[test]
fn scoped_npm_checks_every_child() {
    let root = fixture(&[".next/BUILD_ID", "node_modules/@scope/demo/index.js"]);
    let manifest =
        r#"{"name":"app","dependencies":{"@scope/demo":"1"},"scripts":{"build":"next build"}}"#;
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
            format!(r#"{{"lockfileVersion":3,"packages":{{{extra}"node_modules/@scope/demo":{entry}}}}}"#),
        )
        .unwrap();
    }
    let path = root.path().join("package.json");
    fs::write(&path, manifest).unwrap();
    let r = run(&root, false);
    assert_eq!(r.projects[0].artifacts[0].restore, "npm run build");
    assert_eq!(r.projects[0].artifacts[1].risk, Risk::Safe);
    let local = root.path().join("node_modules/@scope/local");
    fs::create_dir(&local).unwrap();
    fs::write(local.join("work.ts"), "local").unwrap();
    fs::create_dir(root.path().join("node_modules/.vite-temp")).unwrap();
    let r = run(&root, false);
    let npm = &r.projects[0].artifacts[1];
    assert_eq!(npm.risk, Risk::Caution);
    assert_eq!(npm.diagnostics.examples, [".vite-temp", "@scope/local"]);
    assert!(
        npm.diagnostics
            .observed
            .iter()
            .any(|s| s.contains("integrity"))
    );
    assert!(
        npm.diagnostics
            .unverified
            .iter()
            .any(|s| s.contains("contents"))
    );
}
#[test]
fn ordinary_windows_folder_is_source() {
    let root = fixture(&["MyApp/package.json", "MyApp/Windows/src/app.ts"]);
    let r = run(&root, false);
    assert_eq!(r.status, "complete");
    assert!(r.projects[0].last_source_edit.is_some());
}
#[test]
fn dist_needs_build_evidence_and_never_becomes_an_artifact() {
    let root = fixture(&[
        "package.json",
        "src/source.ts",
        "dist/app.js",
        "dist/nested/Cargo.toml",
        "dist/nested/lib.rs",
    ]);
    fs::File::options()
        .write(true)
        .open(root.path().join("src/source.ts"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(200 * 86400))
        .unwrap();
    let pkg = root.path().join("package.json");
    fs::write(&pkg, "{}").unwrap();
    let manual = run(&root, false);
    assert_eq!(manual.stale_projects, 0);
    assert!(manual.projects[0].artifacts.is_empty());
    fs::write(&pkg, r#"{"scripts":{"build":"vite build"}}"#).unwrap();
    let built = run(&root, false);
    assert_eq!(built.projects.len(), 2);
    assert_eq!(built.projects[0].staleness, "stale");
    assert!(built.projects[0].artifacts.is_empty());
    assert!(built.projects[1].last_source_edit.is_some());
    fs::write(&pkg, "{}").unwrap();
    fs::write(
        root.path().join("tsconfig.json"),
        r#"{"compilerOptions":{"outDir":"./dist/"}}"#,
    )
    .unwrap();
    assert_eq!(run(&root, false).stale_projects, 1);
}

#[test]
fn tauri_sources_have_stable_bounded_examples() {
    let root = fixture(&[
        "Cargo.toml",
        "target/debug/build/serde/abcde01234567890/out/private.rs",
        "target/out/tauri-codegen-assets/z.js",
        "target/out/tauri-codegen-assets/b.css",
        "target/out/__global-api-script.js",
        "target/out/manual.rs",
    ]);
    for _ in 0..4 {
        let r = run(&root, false);
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["schemaVersion"], 2);
        let a = &json["projects"][0]["artifacts"][0];
        assert_eq!(a["risk"], "blocked");
        assert_eq!(a["diagnostics"]["issueCount"], 4);
        assert_eq!(
            a["diagnostics"]["examples"],
            serde_json::json!([
                "out/__global-api-script.js",
                "out/manual.rs",
                "out/tauri-codegen-assets/b.css"
            ])
        );
        assert!(a.get("metadataStamp").is_none());
    }
}

#[test]
fn live_results_match_full_scans_after_deep_edits_and_cache_loss() {
    let root = fixture(&[
        "a/package.json",
        "a/node_modules/pkg/nested/file.js",
        "b/requirements.txt",
        "b/__pycache__/x.pyc",
    ]);
    // Let Windows finish first-access metadata updates before the baseline.
    let _ = run(&root, false);
    let cache = ScanCache::default();
    let live = || {
        let seen = std::sync::Mutex::new(Vec::new());
        let r = scan_live(
            root.path(),
            ScanOptions {
                cancel: &false.into(),
                stale_days: 90,
                progress: &|_| {},
            },
            &cache,
            &|p| seen.lock().unwrap().push(p.path.clone()),
        )
        .unwrap();
        let mut paths = seen.into_inner().unwrap();
        paths.sort();
        assert_eq!(
            paths,
            r.projects
                .iter()
                .map(|p| p.path.clone())
                .collect::<Vec<_>>()
        );
        let snapshot = |report: &ScanReport| {
            let mut j = serde_json::to_value(report).unwrap();
            for key in ["durationMs", "filesPerSecond", "scanId", "reusedArtifacts"] {
                j.as_object_mut().unwrap().remove(key);
            }
            j
        };
        assert_eq!(snapshot(&r), snapshot(&run(&root, false)));
        r
    };
    let first = live();
    assert_eq!(first.reused_artifacts, 0);
    let unchanged = live();
    #[cfg(windows)]
    assert_eq!(unchanged.reused_artifacts, 2);
    let deep = root.path().join("a/node_modules/pkg/nested/file.js");
    fs::write(deep, "longer").unwrap();
    let changed = live();
    assert_ne!(unchanged.projects[0].revision, changed.projects[0].revision);
    assert!(changed.reused_artifacts < 2);
    cache.clear();
    assert_eq!(live().reused_artifacts, 0);
}
#[test]
fn empty_unity_markers_change_git_ecosystems() {
    let root = fixture(&[".git/config"]);
    let old = run(&root, false);
    for name in ["Assets", "ProjectSettings"] {
        fs::create_dir(root.path().join(name)).unwrap();
    }
    let new = run(&root, false);
    assert_eq!(old.projects[0].revision, new.projects[0].revision);
    assert!(new.projects[0].ecosystems.iter().any(|e| e == "unity"));
    assert_ne!(old.projects[0].ecosystems, new.projects[0].ecosystems);
}

#[cfg(windows)]
#[test]
fn windows_handle_sizes_and_identity() {
    use std::io::Write;
    for observation in ["live", "full", "unchanged"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let artifact = root.join("node_modules");
        let file = artifact.join("pkg/x.js");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(&file, b"x").unwrap();
        let alias = dir.path().join("alias");
        fs::hard_link(&file, &alias).unwrap();
        let cache = ScanCache::default();
        let cancel = false.into();
        let opts = || ScanOptions {
            cancel: &cancel,
            stale_days: 90,
            progress: &|_| {},
        };
        let live = || {
            scan_live(&root, opts(), &cache, &|_| {})
                .unwrap()
                .projects
                .remove(0)
                .artifacts
                .remove(0)
        };
        let original = live();
        assert_eq!(live().logical_bytes, 1);
        fs::write(&alias, [1u8; 18]).unwrap();
        match observation {
            "live" => assert_eq!(live().logical_bytes, 18),
            "full" => assert_eq!(
                scan(&root, opts()).unwrap().projects[0].artifacts[0].logical_bytes,
                18
            ),
            _ => assert!(!unchanged(&artifact, &original).unwrap()),
        }
        let after = live();
        let mut writer = fs::OpenOptions::new().append(true).open(&alias).unwrap();
        writer.write_all(b"12345").unwrap();
        assert_eq!(live().logical_bytes, 23);
        assert!(!unchanged(&artifact, &after).unwrap_or(false));
        drop(writer);
        let after = live();
        let renamed = file.with_extension("ts");
        fs::rename(&file, &renamed).unwrap();
        assert!(!unchanged(&artifact, &after).unwrap());
        let before_replace = live();
        fs::rename(&renamed, dir.path().join("old")).unwrap();
        fs::write(&renamed, [2u8; 23]).unwrap();
        assert!(!unchanged(&artifact, &before_replace).unwrap());
    }
}

#[cfg(windows)]
#[test]
fn cache_admits_new_paths_after_128_artifacts_disappear() {
    let root = fixture(&["old/requirements.txt"]);
    let old = root.path().join("old");
    for i in 0..128 {
        fs::create_dir_all(old.join(i.to_string()).join("__pycache__")).unwrap();
    }
    let cache = ScanCache::default();
    let live = || {
        scan_live(
            root.path(),
            ScanOptions {
                cancel: &false.into(),
                stale_days: 90,
                progress: &|_| {},
            },
            &cache,
            &|_| {},
        )
        .unwrap()
    };
    live();
    assert_eq!(live().reused_artifacts, 128);
    fs::create_dir_all(root.path().join("new/__pycache__")).unwrap();
    fs::rename(
        old.join("requirements.txt"),
        root.path().join("new/requirements.txt"),
    )
    .unwrap();
    assert_eq!(live().reused_artifacts, 0);
    assert_eq!(live().reused_artifacts, 1);
}

#[test]
fn three_hundred_fast_projects_are_complete_and_sorted() {
    let dir = tempfile::tempdir().unwrap();
    for i in (0..300).rev() {
        let p = dir.path().join(format!("project{i:03}"));
        fs::create_dir(&p).unwrap();
        fs::write(p.join("package.json"), "{}").unwrap();
    }
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let r = scan_live(
        dir.path(),
        ScanOptions {
            cancel: &false.into(),
            stale_days: 90,
            progress: &|_| {},
        },
        &ScanCache::default(),
        &|_| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        },
    )
    .unwrap();
    assert_eq!(calls.into_inner(), 300);
    assert_eq!(r.projects.len(), 300);
    assert!(r.projects.windows(2).all(|p| p[0].path < p[1].path));
}
