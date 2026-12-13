use super::Session;
use shredr_core::{CleanableArtifact, Risk, ScanOptions, ScanReport, scan};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tauri::State;

#[derive(serde::Serialize)]
pub(crate) struct Outcome {
    path: String,
    bytes: u64,
    error: Option<String>,
}

type Selection<'a> = Vec<(&'a str, &'a CleanableArtifact)>;

fn select<'a>(
    report: &'a ScanReport,
    id: &str,
    indices: Vec<usize>,
) -> Result<Selection<'a>, String> {
    if report.scan_id != id || indices.is_empty() {
        return Err("Select items from the latest scan".into());
    }
    let mut wanted: HashSet<_> = indices.iter().copied().collect();
    let mut selected = vec![];
    for (i, (project, a)) in report
        .projects
        .iter()
        .flat_map(|p| p.artifacts.iter().map(move |a| (p.path.as_str(), a)))
        .enumerate()
    {
        if wanted.remove(&i) && a.risk != Risk::Blocked {
            selected.push((project, a));
        }
    }
    if selected.len() != indices.len() {
        return Err("Invalid, duplicate or blocked selection".into());
    }
    Ok(selected)
}

fn validate(project: &str, a: &CleanableArtifact) -> Result<PathBuf, String> {
    let rel = Path::new(&a.relative_path);
    let path: PathBuf = Path::new(project).join(rel).components().collect();
    if !path.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
        || rel.as_os_str().is_empty()
        || path.to_string_lossy().contains('\u{fffd}')
    {
        return Err("Invalid artifact path".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        {
            return Err("Only local drive paths are supported".into());
        }
        for parent in path.ancestors() {
            let m = std::fs::symlink_metadata(parent).map_err(|e| e.to_string())?;
            if !m.is_dir() || m.file_attributes() & 0x400 != 0 {
                return Err("Link or changed folder".into());
            }
        }
        if std::fs::canonicalize(&path)
            .map_err(|e| e.to_string())?
            .to_str()
            .and_then(|s| s.strip_prefix(r"\\?\"))
            .map(Path::new)
            != Some(path.as_path())
        {
            return Err("Folder resolves to another path".into());
        }
    }
    Ok(path)
}

fn execute(
    root: &Path,
    selection: Selection,
    recycle: impl Fn(&Path, &CleanableArtifact) -> Result<(), String>,
) -> Result<Vec<Outcome>, String> {
    let fresh = scan(
        root,
        ScanOptions {
            cancel: &AtomicBool::new(false),
            stale_days: 90,
            progress: &|_| {},
        },
    )
    .map_err(|e| e.to_string())?;
    let index: HashMap<_, _> = fresh
        .projects
        .iter()
        .flat_map(|p| {
            p.artifacts
                .iter()
                .map(move |a| ((p.path.as_str(), a.relative_path.as_str()), a))
        })
        .collect();
    Ok(selection
        .into_iter()
        .map(|(project, a)| {
            let error = if index.get(&(project, a.relative_path.as_str())).copied() != Some(a) {
                Some("Missing or changed since scan. Scan again.".into())
            } else {
                validate(project, a)
                    .and_then(|p| match shredr_core::unchanged(&p, a) {
                        Ok(true) => recycle(&p, a),
                        Ok(false) => Err("Folder changed during cleanup. Scan again.".into()),
                        Err(e) => Err(format!("Cannot recheck folder: {e}")),
                    })
                    .err()
            };
            Outcome {
                path: Path::new(project)
                    .join(&a.relative_path)
                    .display()
                    .to_string(),
                bytes: a.logical_bytes,
                error,
            }
        })
        .collect())
}

#[cfg(not(windows))]
fn recycle(_: &Path, _: &CleanableArtifact) -> Result<(), String> {
    Err("Windows required".into())
}
#[cfg(windows)]
use crate::recycle::recycle;

#[tauri::command]
pub(crate) async fn clean(
    app: tauri::AppHandle,
    session: State<'_, Session>,
    scan_id: String,
    indices: Vec<usize>,
) -> Result<Option<Vec<Outcome>>, String> {
    let _guard = session
        .operation
        .try_lock()
        .map_err(|_| "Another operation is running")?;
    let (root, report) = session
        .report
        .lock()
        .unwrap()
        .clone()
        .ok_or("Scan again first")?;
    let selected = select(&report, &scan_id, indices.clone())?;
    let caution = selected
        .iter()
        .filter(|(_, a)| a.risk == Risk::Caution)
        .count();
    let answer=rfd::AsyncMessageDialog::new().set_title("Confirm cleanup").set_level(rfd::MessageLevel::Warning)
        .set_description(format!("Move {} folders to the Recycle Bin?\nScan root: {}\nCaution items: {}\n\nLocal edits may be lost. Close builds first. Space remains occupied until the bin is emptied.",selected.len(),root.display(),caution))
        .set_buttons(rfd::MessageButtons::YesNo).show().await;
    if answer != rfd::MessageDialogResult::Yes {
        return Ok(None);
    }
    session.cache.clear();
    if let Some(file) = crate::preview::location(&app) {
        let _ = std::fs::remove_file(file);
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        execute(&root, select(&report, &scan_id, indices)?, recycle)
    })
    .await;
    session.report.lock().unwrap().take();
    result.map_err(|e| e.to_string())?.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> (tempfile::TempDir, ScanReport) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("requirements.txt"), "").unwrap();
        for name in ["a", "b", "c"] {
            let cache = root.join(name).join("__pycache__");
            fs::create_dir_all(&cache).unwrap();
            fs::write(cache.join("test.pyc"), "abc").unwrap();
        }
        let report = scan(
            root,
            ScanOptions {
                cancel: &AtomicBool::new(false),
                stale_days: 90,
                progress: &|_| {},
            },
        )
        .unwrap();
        (dir, report)
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Uses the Windows Shell with a temporary test directory"]
    fn shell_rejects_late_changes() {
        let (dir, r) = fixture();
        let result = execute(
            dir.path(),
            select(&r, &r.scan_id, vec![0]).unwrap(),
            |p, a| {
                fs::write(p.join("late.ts"), "keep").unwrap();
                recycle(p, a)
            },
        )
        .unwrap();
        assert!(result[0].error.as_ref().unwrap().contains("changed"));
        assert_eq!(
            fs::read_to_string(dir.path().join("a/__pycache__/late.ts")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn rejects_invalid_selection() {
        let (_dir, mut r) = fixture();
        for ids in [vec![], vec![0, 0], vec![8]] {
            assert!(select(&r, &r.scan_id, ids).is_err());
        }
        assert!(select(&r, "old", vec![0]).is_err());
        r.projects[0].artifacts[0].risk = Risk::Blocked;
        assert!(select(&r, &r.scan_id, vec![0]).is_err());
    }

    #[test]
    fn skips_changes_and_continues_after_failure() {
        let (dir, r) = fixture();
        let cache = dir.path().join("a/__pycache__");
        fs::rename(cache.join("test.pyc"), cache.join("other.pyc")).unwrap();
        let result = execute(
            dir.path(),
            select(&r, &r.scan_id, vec![0, 1, 2]).unwrap(),
            |p, _| {
                assert!(!p.ends_with("a/__pycache__"));
                if p.ends_with("b/__pycache__") {
                    Err("busy".into())
                } else {
                    Ok(())
                }
            },
        )
        .unwrap();
        assert!(result[0].error.is_some());
        assert_eq!(result[1].error.as_deref(), Some("busy"));
        assert_eq!(result[2].error, None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Moves a temporary test directory to the Windows Recycle Bin"]
    fn recycle_smoke() {
        let (dir, r) = fixture();
        let result = execute(
            dir.path(),
            select(&r, &r.scan_id, vec![0]).unwrap(),
            recycle,
        )
        .unwrap();
        assert_eq!(result[0].error, None);
        assert!(!dir.path().join("a/__pycache__").exists());
        assert!(dir.path().join("b/__pycache__/test.pyc").exists());
    }

    #[test]
    fn rechecks_before_each_move() {
        let (dir, r) = fixture();
        let result = execute(
            dir.path(),
            select(&r, &r.scan_id, vec![0, 1]).unwrap(),
            |p, _| {
                assert!(p.ends_with("a/__pycache__"));
                fs::write(dir.path().join("b/__pycache__/new.pyc"), "new").unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(result[0].error, None);
        assert!(result[1].error.as_ref().unwrap().contains("changed"));
    }
}
