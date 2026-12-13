use serde_json::{Value, json};
use shredr_core::ScanReport;
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::Manager;

const LIMIT: u64 = 16 * 1024 * 1024;
pub fn location(app: &tauri::AppHandle) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if std::env::var_os("SHREDR_TEST_PROFILE").is_some() {
        return Some(
            app.path()
                .app_cache_dir()
                .ok()?
                .join(format!("test-preview-{}.json", std::process::id())),
        );
    }
    Some(
        app.path()
            .app_cache_dir()
            .ok()?
            .join("scan-preview-v1.json"),
    )
}

fn signature(root: &Path, report: &Value) -> Option<String> {
    let mut hash = DefaultHasher::new();
    env!("CARGO_PKG_VERSION").hash(&mut hash);
    include_bytes!("../../rules/rules.toml").hash(&mut hash);
    let canonical = root.canonicalize().ok()?;
    canonical.hash(&mut hash);
    let mut dirs = std::collections::BTreeSet::from([canonical.clone()]);
    for project in report["projects"].as_array()? {
        let dir = PathBuf::from(project["path"].as_str()?);
        for member in project["workspaceMembers"].as_array()? {
            dirs.insert(dir.join(member.as_str()?).canonicalize().ok()?);
        }
        dirs.insert(dir.canonicalize().ok()?);
    }
    for dir in dirs {
        if !dir.starts_with(&canonical) {
            return None;
        }
        dir.hash(&mut hash);
        let mut files = vec![];
        for entry in fs::read_dir(&dir).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            if matches!(
                name.as_str(),
                "Cargo.toml"
                    | "Cargo.lock"
                    | "package.json"
                    | "package-lock.json"
                    | "yarn.lock"
                    | "pnpm-lock.yaml"
                    | "tsconfig.json"
                    | "platformio.ini"
                    | ".cproject"
                    | "requirements.txt"
                    | "pyproject.toml"
                    | "setup.py"
                    | "Pipfile"
                    | "CMakeLists.txt"
                    | "pom.xml"
                    | "build.gradle"
                    | "build.gradle.kts"
                    | "go.mod"
                    | "Dockerfile"
                    | "compose.yaml"
                    | "docker-compose.yml"
            ) || name.ends_with(".ioc")
                || name.ends_with(".csproj")
                || name.ends_with(".sln")
                || name.starts_with("vite.config.")
            {
                files.push(entry.path());
            }
        }
        files.sort();
        for path in files {
            let meta = fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || meta.len() > LIMIT {
                return None;
            }
            path.hash(&mut hash);
            fs::read(path).ok()?.hash(&mut hash);
        }
    }
    Some(format!("{:016x}", hash.finish()))
}

fn checksum(payload: &str) -> String {
    let mut h = DefaultHasher::new();
    payload.hash(&mut h);
    format!("{:016x}", h.finish())
}

pub struct PendingPreview {
    file: tempfile::NamedTempFile,
    path: PathBuf,
}
impl PendingPreview {
    pub fn commit(self) -> std::io::Result<()> {
        self.file.persist(self.path)?;
        Ok(())
    }
}
pub fn prepare(
    path: &Path,
    root: &Path,
    days: u32,
    report: &ScanReport,
    cancelled: impl FnOnce() -> bool,
) -> Option<PendingPreview> {
    use std::io::Write;
    let report = serde_json::to_value(report).ok()?;
    let signature = signature(root, &report)?;
    let saved = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    let payload =
        json!({"report":report,"root":root,"days":days,"saved":saved,"signature":signature})
            .to_string();
    let data = format!("{}\n{}", checksum(&payload), payload);
    if data.len() as u64 > LIMIT {
        return None;
    }
    fs::create_dir_all(path.parent()?).ok()?;
    let mut file = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
    file.write_all(data.as_bytes()).ok()?;
    if cancelled() {
        return None;
    }
    Some(PendingPreview {
        file,
        path: path.into(),
    })
}

fn read(path: &Path, root: &Path, days: u32) -> Option<Value> {
    if fs::metadata(path).ok()?.len() > LIMIT {
        return None;
    }
    let data = fs::read_to_string(path).ok()?;
    let (check, payload) = data.split_once('\n')?;
    if check != checksum(payload) {
        return None;
    }
    let v: Value = serde_json::from_str(payload).ok()?;
    if v["root"] != root.to_str()?
        || v["days"] != days
        || v["report"]["schemaVersion"] != 2
        || v["signature"] != signature(root, &v["report"])?
    {
        return None;
    }
    Some(v)
}

#[tauri::command]
pub async fn load_preview(app: tauri::AppHandle, root: String, days: u32) -> Option<Value> {
    let file = location(&app)?;
    tauri::async_runtime::spawn_blocking(move || read(&file, Path::new(&root), days))
        .await
        .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_is_bound_to_root_settings_and_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let manifest = root.join("package.json");
        fs::write(&manifest, "{}").unwrap();
        let report = shredr_core::scan(
            root,
            shredr_core::ScanOptions {
                cancel: &false.into(),
                stale_days: 90,
                progress: &|_| {},
            },
        )
        .unwrap();
        let cache = root.join("test.json");
        prepare(&cache, root, 90, &report, || false)
            .unwrap()
            .commit()
            .unwrap();
        let prior = fs::read(&cache).unwrap();
        assert!(prepare(&cache, root, 30, &report, || true).is_none());
        assert_eq!(prior, fs::read(&cache).unwrap());
        drop(prepare(&cache, root, 30, &report, || false).unwrap());
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _guard = fs::File::options()
                .read(true)
                .share_mode(0)
                .open(&manifest)
                .unwrap();
            assert!(read(&cache, root, 90).is_none());
            assert!(prepare(&cache, root, 90, &report, || false).is_none());
            assert_eq!(prior, fs::read(&cache).unwrap());
        }
        assert!(read(&cache, root, 90).is_some());
        assert!(read(&cache, root, 30).is_none());
        assert!(read(&cache, root.parent().unwrap(), 90).is_none());
        fs::write(&manifest, "[]").unwrap();
        assert!(read(&cache, root, 90).is_none());
        fs::write(&cache, "broken").unwrap();
        assert!(read(&cache, root, 90).is_none());
    }
}
