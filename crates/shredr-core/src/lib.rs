mod evidence;
#[cfg(windows)]
mod file_info;
mod models;
mod rescan;
pub use rescan::ScanCache;
mod rules;
use chrono::Utc;
pub use models::*;
use rayon::prelude::*;
use rules::{Ecosystem, Rules};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

pub struct ScanOptions<'a> {
    pub stale_days: u32,
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(u64) + Sync),
}
struct Scanner<'a> {
    opts: ScanOptions<'a>,
    completed: &'a (dyn Fn(&ProjectItem) + Sync),
    cache: Option<&'a ScanCache>,
    reused: AtomicU64,
    rules: Rules,
    protected: Vec<PathBuf>,
    projects: Mutex<Vec<ProjectItem>>,
    warnings: Mutex<Vec<String>>,
    files: AtomicU64,
    dirs: AtomicU64,
    #[cfg(unix)]
    device: u64,
}
struct Context<'a> {
    workspace: Option<evidence::Workspace>,
    root: &'a Path,
    stacks: Vec<&'a Ecosystem>,
    names: HashSet<String>,
}
#[derive(Default, Clone)]
struct Stats {
    shared: bool,
    file_count: u64,
    dir_count: u64,
    stamp: u64,
    members: Vec<String>,
    bytes: u64,
    edit: Option<std::time::SystemTime>,
    artifacts: Vec<CleanableArtifact>,
    incomplete: bool,
    repository: bool,
    has_source: bool,
    issues: Diagnostics,
    only_bytecode: bool,
}
fn link(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        m.is_symlink()
    }
}
fn entry_stamp(path: &Path, m: &fs::Metadata) -> io::Result<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (path, m.is_dir(), m.len(), m.modified()?, m.created().ok()).hash(&mut h);
    Ok(h.finish())
}

// Directory listings can retain stale sizes for writes through a second NTFS name.
// Query current file information and always use a fresh handle for final validation.
#[cfg(windows)]
fn file_stamp(
    path: &Path,
    _metadata: &fs::Metadata,
    final_check: bool,
) -> io::Result<(u64, u64, bool)> {
    use std::{
        hash::{DefaultHasher, Hash, Hasher},
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
    let info = if !final_check && let Some(info) = file_info::query(path) {
        info
    } else {
        let mut options = fs::OpenOptions::new();
        options
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
        if final_check {
            options.share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0);
        } else {
            options.access_mode(0);
        }
        let file = options.open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The local File owns the handle for the entire query.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
        info
    };
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY).0 != 0
        || info.nNumberOfLinks == 0
    {
        return Err(io::Error::other(
            "File changed type or identity unavailable",
        ));
    }
    let bytes = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    let mut h = DefaultHasher::new();
    (
        path,
        bytes,
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.nNumberOfLinks,
        info.ftLastWriteTime.dwHighDateTime,
        info.ftLastWriteTime.dwLowDateTime,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime,
    )
        .hash(&mut h);
    Ok((h.finish(), bytes, info.nNumberOfLinks > 1))
}

#[cfg(not(windows))]
fn file_stamp(path: &Path, m: &fs::Metadata, _final_check: bool) -> io::Result<(u64, u64, bool)> {
    use std::os::unix::fs::MetadataExt;
    Ok((entry_stamp(path, m)?, m.len(), m.nlink() > 1))
}

/// Measure only this folder again, using the same metadata as the parallel scan.
pub fn unchanged(path: &Path, expected: &CleanableArtifact) -> io::Result<bool> {
    let root = fs::canonicalize(path)?;
    let meta = fs::symlink_metadata(path)?;
    if link(&meta) || !meta.is_dir() {
        return Ok(false);
    }
    let mut stamp = entry_stamp(&root, &meta)?;
    let mut pending = vec![root];
    let mut bytes = 0;
    while let Some(dir) = pending.pop() {
        let before = fs::symlink_metadata(&dir)?;
        if link(&before) || !before.is_dir() {
            return Ok(false);
        }
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let m = fs::symlink_metadata(&path)?;
            if link(&m) || entry.file_name() == ".git" || (!m.is_dir() && !m.is_file()) {
                return Ok(false);
            }
            if m.is_dir() {
                stamp ^= entry_stamp(&path, &m)?;
                pending.push(path)
            } else {
                let (identity, size, _) = file_stamp(&path, &m, true)?;
                stamp ^= identity;
                bytes += size;
            }
        }
        let after = fs::symlink_metadata(&dir)?;
        if link(&after) || before.modified()? != after.modified()? {
            return Ok(false);
        }
    }
    Ok(stamp == expected.metadata_stamp && bytes == expected.logical_bytes)
}

#[cfg(windows)]
fn system_roots(path: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(volume) = path.ancestors().last() {
        for name in ["$Recycle.Bin", "System Volume Information"] {
            roots.push(volume.join(name));
        }
    }
    for key in [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "ProgramData",
    ] {
        if let Some(dir) = std::env::var_os(key).and_then(|v| fs::canonicalize(v).ok()) {
            roots.push(dir);
        }
    }
    roots
}

#[cfg(not(windows))]
fn system_roots(_: &Path) -> Vec<PathBuf> {
    [
        "/proc", "/sys", "/dev", "/run", "/boot", "/etc", "/usr", "/System", "/Library", "/private",
    ]
    .map(PathBuf::from)
    .into()
}

fn protected(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| {
        #[cfg(windows)]
        {
            let path = path.as_os_str().as_encoded_bytes();
            let root = root.as_os_str().as_encoded_bytes();
            path.get(..root.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(root))
                && matches!(path.get(root.len()), None | Some(b'\\'))
        }
        #[cfg(not(windows))]
        path.starts_with(root)
    })
}
fn artifact(ctx: &Context<'_>, rel: &str, stack: &Ecosystem, s: Stats) -> CleanableArtifact {
    let mut diagnostics = s.issues;
    diagnostics
        .observed
        .push(format!("{} artifact rule matched {}", stack.id, rel));
    diagnostics.unverified.push(
        "Restore command not executed. Local edits and dependency availability not verified."
            .into(),
    );
    let mut restore = stack.restore.clone();
    let mut risk = Risk::Caution;
    let mut reason = "Regeneration not verified";
    if stack.id == "nodejs" && matches!(rel, ".next" | ".nuxt") {
        let manager = if ctx.names.contains("pnpm-lock.yaml") {
            "pnpm"
        } else if ctx.names.contains("yarn.lock") {
            "yarn"
        } else {
            "npm"
        };
        restore = if evidence::build_script(ctx.root) {
            format!("{manager} run build")
        } else {
            "Review framework build instructions".into()
        };
    }
    if stack.id == "rust" && rel == "target" {
        let layout = evidence::cargo_output(ctx.root, &mut diagnostics);
        if diagnostics.issue_count > 0 {
            diagnostics
                .unverified
                .push("Source-like files outside recognized Cargo-generated Rust paths".into());
            risk = Risk::Blocked;
            reason = "Source files detected in Cargo output";
        } else if layout {
            risk = Risk::Safe;
            reason = "Cargo cache signature and build layout verified";
        }
    }
    if stack.id == "nodejs" && rel == "node_modules" {
        if !["pnpm-lock.yaml", "yarn.lock", "package-lock.json"]
            .iter()
            .any(|name| ctx.names.contains(*name))
        {
            diagnostics
                .unverified
                .push("No supported package manager lockfile found".into())
        }
        for (lock, command) in [
            ("pnpm-lock.yaml", "pnpm install"),
            ("yarn.lock", "yarn install"),
            ("package-lock.json", "npm ci"),
        ] {
            if ctx.names.contains(lock) {
                diagnostics.observed.push(format!("Detected {lock}"));
                restore = command.into();
                reason = "Lockfile present, dependency integrity unverified";
                if lock == "package-lock.json" && evidence::npm_matches(ctx.root, &mut diagnostics)
                {
                    risk = Risk::Safe;
                    reason = "Manifest and installed npm lock entries agree";
                }
                break;
            }
        }
    }
    if stack.id == "python" && ctx.names.contains("requirements.txt") {
        restore =
            "Recreate and activate environment, then run python -m pip install -r requirements.txt"
                .into()
    }
    if rel.ends_with("__pycache__") && s.only_bytecode && s.bytes > 0 {
        risk = Risk::Safe;
        reason = "Contains only compiled Python cache files";
        restore = "Run Python again".into()
    }
    if s.has_source
        && matches!(stack.id.as_str(), "stm32" | "cmake" | "python")
        && !matches!(rel, "venv" | ".venv")
    {
        risk = Risk::Blocked;
        reason = "Source files detected in artifact";
    }
    if s.incomplete || s.repository {
        risk = Risk::Blocked;
        reason = if s.repository {
            "Nested repository detected"
        } else {
            "Incomplete artifact inspection"
        };
        if s.incomplete {
            diagnostics
                .unverified
                .push("Skipped entries. Check scan warnings.".into())
        }
    }
    if s.shared {
        diagnostics
            .observed
            .push("Hard links detected. Logical bytes can be counted more than once.".into());
        diagnostics
            .unverified
            .push("Physical space released is unknown. Other links may keep the data.".into());
    }
    if risk == Risk::Caution && diagnostics.unverified.len() == 1 {
        diagnostics.unverified.push(reason.into())
    }
    CleanableArtifact {
        diagnostics,
        metadata_stamp: s.stamp,
        relative_path: rel.into(),
        ecosystem: stack.id.clone(),
        logical_bytes: s.bytes,
        risk,
        reason: reason.into(),
        restore,
    }
}
impl Scanner<'_> {
    fn warn(&self, p: &Path, e: impl std::fmt::Display) {
        self.warnings
            .lock()
            .unwrap()
            .push(format!("{}: {e}", display_path(p)))
    }
    fn walk(
        &self,
        p: &Path,
        parent: Option<&Context<'_>>,
        artifact_root: Option<&Path>,
        depth: usize,
    ) -> Stats {
        let measuring = artifact_root.is_some();
        let mut s = Stats {
            dir_count: 1,
            only_bytecode: true,
            ..Default::default()
        };
        if depth > 128 || self.opts.cancel.load(Relaxed) {
            if depth > 128 {
                self.warn(p, "depth limit")
            }
            s.incomplete = true;
            return s;
        }
        let count = self.dirs.fetch_add(1, Relaxed) + 1;
        if count.is_multiple_of(250) {
            (self.opts.progress)(count)
        }
        let entries = match fs::read_dir(p) {
            Ok(v) => v,
            Err(e) => {
                self.warn(p, e);
                s.incomplete = true;
                return s;
            }
        };
        let mut names = HashSet::new();
        let mut dirs = Vec::<PathBuf>::new();
        let mut files = 0;
        for entry in entries {
            if self.opts.cancel.load(Relaxed) {
                s.incomplete = true;
                break;
            }
            let entry = match entry {
                Ok(v) => v,
                Err(e) => {
                    self.warn(p, e);
                    s.incomplete = true;
                    continue;
                }
            };
            let path = entry.path();
            let m = match entry.metadata() {
                Ok(m) => m,
                Err(e) => {
                    self.warn(&path, e);
                    s.incomplete = true;
                    continue;
                }
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if m.dev() != self.device {
                    self.warn(&path, "mount skipped");
                    s.incomplete = true;
                    continue;
                }
            }
            if link(&m) || (!m.is_dir() && !m.is_file()) {
                self.warn(&path, "link or special file skipped");
                s.incomplete = true;
                continue;
            }
            if measuring && m.is_file() {
                match file_stamp(&path, &m, false) {
                    Ok((stamp, bytes, shared)) => {
                        s.stamp ^= stamp;
                        s.bytes += bytes;
                        s.shared |= shared;
                    }
                    Err(e) => {
                        self.warn(&path, format!("Size unknown: {e}"));
                        s.incomplete = true;
                    }
                }
            } else if measuring || m.is_file() {
                match entry_stamp(&path, &m) {
                    Ok(value) => s.stamp ^= value,
                    Err(e) => {
                        self.warn(&path, e);
                        s.incomplete = true;
                    }
                }
            }
            let name = path.file_name().expect("directory entry has a name");
            if name == ".git" {
                s.repository = true;
                names.insert(name.to_string_lossy().into_owned());
                continue;
            }
            if m.is_dir() {
                if protected(&path, &self.protected) {
                    self.warn(&path, "protected directory skipped");
                    s.incomplete = true;
                    continue;
                }
                if !measuring {
                    names.insert(name.to_string_lossy().into_owned());
                }
                dirs.push(path);
            } else {
                files += 1;
                if !measuring {
                    s.bytes += m.len();
                }
                let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
                if measuring {
                    let source = self
                        .rules
                        .sources
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(ext));
                    s.has_source |= source;
                    if source
                        && let Some(base) = artifact_root
                        && base.ends_with("target")
                        && !evidence::generated_rust(&path)
                    {
                        s.issues.example(
                            path.strip_prefix(base)
                                .unwrap()
                                .to_string_lossy()
                                .replace('\\', "/"),
                        );
                    }
                    s.only_bytecode &= ext == "pyc";
                    continue;
                }
                if self
                    .rules
                    .sources
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(ext))
                {
                    match m.modified() {
                        Ok(t) => s.edit = s.edit.max(Some(t)),
                        Err(e) => {
                            self.warn(&path, e);
                            s.incomplete = true
                        }
                    }
                }
                names.insert(name.to_string_lossy().into_owned());
            }
        }
        s.file_count = files;
        if files > 0 {
            self.files.fetch_add(files, Relaxed);
        }
        let local = if measuring {
            None
        } else {
            let stacks: Vec<_> = self
                .rules
                .ecosystems
                .iter()
                .filter(|e| e.detected(&names))
                .collect();
            (!stacks.is_empty()).then(|| Context {
                workspace: if names.contains("Cargo.toml") {
                    evidence::workspace(p)
                } else {
                    None
                },
                root: p,
                stacks,
                names,
            })
        };
        let ctx = local.as_ref().or(parent);
        if !dirs.is_empty() {
            s.only_bytecode = false
        }
        let children: Vec<_> = dirs
            .par_iter()
            .map(|dir| {
                if let Some(c) = ctx {
                    let rel = dir
                        .strip_prefix(c.root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    for stack in &c.stacks {
                        if stack.id == "nodejs"
                            && stack.activity_outputs.contains(&rel)
                            && evidence::node_output(c.root, &rel)
                        {
                            // Continue discovery, including nested projects. Only ignore activity propagated to this owner.
                            let mut child = self.walk(dir, ctx, None, depth + 1);
                            child.edit = None;
                            return child;
                        }
                        if stack.artifacts.iter().any(|a| {
                            rules::matches(a, &rel) || (a == "__pycache__" && dir.ends_with(a))
                        }) {
                            let measure = || self.walk(dir, None, Some(dir), depth + 1);
                            let mut result = if let Some(cache) = self.cache {
                                let (stats, reused) = cache.measure(dir, depth + 1, measure);
                                if reused {
                                    self.files.fetch_add(stats.file_count, Relaxed);
                                    self.dirs.fetch_add(stats.dir_count, Relaxed);
                                    self.reused.fetch_add(1, Relaxed);
                                }
                                stats
                            } else {
                                measure()
                            };
                            match fs::symlink_metadata(dir).and_then(|m| entry_stamp(dir, &m)) {
                                Ok(root_stamp) => result.stamp ^= root_stamp,
                                Err(e) => {
                                    self.warn(dir, e);
                                    result.incomplete = true;
                                }
                            }
                            return Stats {
                                artifacts: vec![artifact(c, &rel, stack, result)],
                                ..Default::default()
                            };
                        }
                    }
                }
                self.walk(dir, ctx, artifact_root, depth + 1)
            })
            .collect();
        for child in children {
            s.shared |= child.shared;
            s.file_count += child.file_count;
            s.dir_count += child.dir_count;
            s.stamp ^= child.stamp;
            s.bytes += child.bytes;
            s.edit = s.edit.max(child.edit);
            s.incomplete |= child.incomplete;
            s.repository |= child.repository;
            s.has_source |= child.has_source;
            s.issues.merge_paths(child.issues);
            s.artifacts.extend(child.artifacts);
            s.members.extend(child.members);
        }
        if let Some(c) = local {
            if let Some(owner) = parent
                && let Some(ws) = &owner.workspace
                && c.workspace.is_none()
                && !s.repository
                && c.stacks.iter().any(|e| e.id == "rust")
            {
                let rel = p
                    .strip_prefix(owner.root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if ws.includes(&rel) {
                    for a in &mut s.artifacts {
                        a.relative_path = format!("{rel}/{}", a.relative_path)
                    }
                    s.members.push(rel);
                    return s;
                }
            }
            s.members.sort();
            let edit = s.edit.map(chrono::DateTime::<Utc>::from);
            let days = edit.map(|t| (Utc::now() - t).num_days().max(0));
            let staleness = match days {
                _ if s.incomplete => "unknown",
                None => "unknown",
                Some(d) if d > self.opts.stale_days as i64 => {
                    if d > 365 {
                        "dormant"
                    } else {
                        "stale"
                    }
                }
                Some(d) if d > 30 => "recent",
                _ => "active",
            };
            s.artifacts
                .sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
            for artifact in &s.artifacts {
                s.stamp ^= artifact.metadata_stamp;
            }
            let project = ProjectItem {
                revision: format!("{:016x}", s.stamp),
                workspace_members: s.members,
                path: display_path(p),
                ecosystems: c.stacks.iter().map(|e| e.id.clone()).collect(),
                last_source_edit: edit,
                days_inactive: days,
                staleness,
                artifacts: s.artifacts,
            };
            (self.completed)(&project);
            self.projects.lock().unwrap().push(project);
            return Stats::default();
        }
        s
    }
}

fn display_path(p: &Path) -> String {
    let text = p.to_string_lossy();
    #[cfg(windows)]
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if let Some(share) = rest.strip_prefix(r"UNC\") {
            return format!(r"\\{share}");
        }
        if rest.as_bytes().get(1) == Some(&b':') {
            return rest.into();
        }
    }
    text.into_owned()
}

pub fn scan(root: &Path, opts: ScanOptions<'_>) -> io::Result<ScanReport> {
    scan_with_roots(root, opts, system_roots, None, &|_| {})
}

pub fn scan_live(
    root: &Path,
    opts: ScanOptions<'_>,
    cache: &ScanCache,
    completed: &(dyn Fn(&ProjectItem) + Sync),
) -> io::Result<ScanReport> {
    scan_with_roots(root, opts, system_roots, Some(cache), completed)
}
fn scan_with_roots(
    root: &Path,
    opts: ScanOptions<'_>,
    roots: impl FnOnce(&Path) -> Vec<PathBuf>,
    cache: Option<&ScanCache>,
    completed: &(dyn Fn(&ProjectItem) + Sync),
) -> io::Result<ScanReport> {
    let start = std::time::Instant::now();
    let m = fs::symlink_metadata(root)?;
    let path = fs::canonicalize(root)?;
    let excluded = roots(&path);
    if link(&m) || !m.is_dir() || protected(&path, &excluded) {
        return Err(io::Error::other(
            "Choose a non-protected directory without a link at its root",
        ));
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let scanner = Scanner {
        opts,
        cache,
        completed,
        reused: AtomicU64::default(),
        rules: rules::load()?,
        protected: excluded,
        projects: Mutex::default(),
        warnings: Mutex::default(),
        files: AtomicU64::default(),
        dirs: AtomicU64::default(),
        #[cfg(unix)]
        device: m.dev(),
    };
    // Reuse the same workers for desktop rescans and cleanup validation.
    static POOL: std::sync::LazyLock<Result<rayon::ThreadPool, rayon::ThreadPoolBuildError>> =
        std::sync::LazyLock::new(|| {
            rayon::ThreadPoolBuilder::new()
                .stack_size(16 * 1024 * 1024)
                .build()
        });
    POOL.as_ref()
        .map_err(|e| io::Error::other(e.to_string()))?
        .install(|| scanner.walk(&path, None, None, 0));
    if let Some(cache) = cache {
        cache.finish_scan(start);
    }
    let mut projects = scanner.projects.into_inner().unwrap();
    projects.sort_by(|a, b| a.path.cmp(&b.path));
    let mut warnings = scanner.warnings.into_inner().unwrap();
    warnings.sort();
    let status = if scanner.opts.cancel.load(Relaxed) {
        "cancelled"
    } else if warnings.is_empty() {
        "complete"
    } else {
        "partial"
    };
    let bytes = |risk| {
        projects
            .iter()
            .flat_map(|p| &p.artifacts)
            .filter(|a| a.risk == risk)
            .map(|a| a.logical_bytes)
            .sum()
    };
    let seconds = start.elapsed().as_secs_f64().max(1e-9);
    Ok(ScanReport {
        reused_artifacts: scanner.reused.into_inner(),
        duration_ms: seconds * 1000.,
        files_per_second: scanner.files.load(Relaxed) as f64 / seconds,
        schema_version: 2,
        scan_id: uuid::Uuid::new_v4().to_string(),
        status,
        files_scanned: scanner.files.into_inner(),
        directories_scanned: scanner.dirs.into_inner(),
        safe_bytes: bytes(Risk::Safe),
        caution_bytes: bytes(Risk::Caution),
        stale_projects: projects
            .iter()
            .filter(|p| matches!(p.staleness, "stale" | "dormant"))
            .count(),
        projects,
        warnings,
    })
}

#[cfg(test)]
mod protected_tests {
    use super::*;
    fn simulated(relative: &str) -> ScanReport {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("package.json"), "{}").unwrap();
        fs::create_dir_all(dir.path().join(relative)).unwrap();
        let r = scan_with_roots(
            dir.path(),
            ScanOptions {
                cancel: &AtomicBool::new(false),
                stale_days: 90,
                progress: &|_| {},
            },
            |root| vec![root.join(relative)],
            None,
            &|_| {},
        )
        .unwrap();
        assert_eq!(r.status, "partial");
        assert!(
            r.warnings
                .iter()
                .any(|w| w.contains("protected directory skipped") && w.contains("PrivateFolder"))
        );
        r
    }
    #[test]
    fn protected_source_marks_partial() {
        assert_eq!(simulated("PrivateFolder").projects[0].staleness, "unknown");
    }
    #[test]
    fn protected_artifact_marks_partial() {
        assert_eq!(
            simulated("node_modules/PrivateFolder").projects[0].artifacts[0].risk,
            Risk::Blocked
        );
    }
}
