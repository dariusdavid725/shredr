mod evidence;
mod models;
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
    rules: Rules,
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
#[derive(Default)]
struct Stats {
    members: Vec<String>,
    bytes: u64,
    edit: Option<std::time::SystemTime>,
    artifacts: Vec<CleanableArtifact>,
    incomplete: bool,
    repository: bool,
    has_source: bool,
    unexpected_cargo_source: bool,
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
fn protected(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.components().any(|c| {
            matches!(
                c.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "windows"
                    | "program files"
                    | "program files (x86)"
                    | "programdata"
                    | "system volume information"
                    | "$recycle.bin"
            )
        })
    }
    #[cfg(not(windows))]
    {
        [
            "/proc", "/sys", "/dev", "/run", "/boot", "/etc", "/usr", "/System", "/Library",
            "/private",
        ]
        .iter()
        .any(|p| path.starts_with(p))
    }
}
fn artifact(ctx: &Context<'_>, rel: &str, stack: &Ecosystem, s: Stats) -> CleanableArtifact {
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
        if s.unexpected_cargo_source {
            risk = Risk::Blocked;
            reason = "Source files detected in Cargo output";
        } else if evidence::cargo_output(ctx.root) {
            risk = Risk::Safe;
            reason = "Cargo cache signature and build layout verified";
        }
    }
    if stack.id == "nodejs" && rel == "node_modules" {
        for (lock, command) in [
            ("pnpm-lock.yaml", "pnpm install"),
            ("yarn.lock", "yarn install"),
            ("package-lock.json", "npm ci"),
        ] {
            if ctx.names.contains(lock) {
                restore = command.into();
                reason = "Lockfile present, dependency integrity unverified";
                if lock == "package-lock.json" && evidence::npm_matches(ctx.root) {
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
        reason = "Skipped entries or nested repository"
    }
    CleanableArtifact {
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
    fn walk(&self, p: &Path, parent: Option<&Context<'_>>, measuring: bool, depth: usize) -> Stats {
        let mut s = Stats {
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
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                s.repository = true;
                names.insert(name);
                continue;
            }
            if m.is_dir() {
                if protected(&path) {
                    s.incomplete = true;
                    continue;
                }
                if !measuring {
                    names.insert(name);
                }
                dirs.push(path);
            } else {
                self.files.fetch_add(1, Relaxed);
                s.bytes += m.len();
                let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
                if measuring {
                    let source = self
                        .rules
                        .sources
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(ext));
                    s.has_source |= source;
                    s.unexpected_cargo_source |= source && !evidence::generated_rust(&path);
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
                names.insert(name);
            }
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
                        if stack.artifacts.iter().any(|a| {
                            rules::matches(a, &rel) || (a == "__pycache__" && dir.ends_with(a))
                        }) {
                            let result = self.walk(dir, None, true, depth + 1);
                            return Stats {
                                artifacts: vec![artifact(c, &rel, stack, result)],
                                ..Default::default()
                            };
                        }
                    }
                }
                self.walk(dir, ctx, measuring, depth + 1)
            })
            .collect();
        for child in children {
            s.bytes += child.bytes;
            s.edit = s.edit.max(child.edit);
            s.incomplete |= child.incomplete;
            s.repository |= child.repository;
            s.has_source |= child.has_source;
            s.unexpected_cargo_source |= child.unexpected_cargo_source;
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
            self.projects.lock().unwrap().push(ProjectItem {
                workspace_members: s.members,
                path: display_path(p),
                ecosystems: c.stacks.iter().map(|e| e.id.clone()).collect(),
                last_source_edit: edit,
                days_inactive: days,
                staleness,
                artifacts: s.artifacts,
            });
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
    let start = std::time::Instant::now();
    let m = fs::symlink_metadata(root)?;
    let path = fs::canonicalize(root)?;
    if link(&m) || !m.is_dir() || protected(&path) {
        return Err(io::Error::other(
            "Choose a non-protected directory without a link at its root",
        ));
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let scanner = Scanner {
        opts,
        rules: rules::load()?,
        projects: Mutex::default(),
        warnings: Mutex::default(),
        files: AtomicU64::default(),
        dirs: AtomicU64::default(),
        #[cfg(unix)]
        device: m.dev(),
    };
    rayon::ThreadPoolBuilder::new()
        .stack_size(16 * 1024 * 1024)
        .build()
        .map_err(io::Error::other)?
        .install(|| scanner.walk(&path, None, false, 0));
    let mut projects = scanner.projects.into_inner().unwrap();
    projects.sort_by(|a, b| a.path.cmp(&b.path));
    let warnings = scanner.warnings.into_inner().unwrap();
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
        duration_ms: seconds * 1000.,
        files_per_second: scanner.files.load(Relaxed) as f64 / seconds,
        schema_version: 1,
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
