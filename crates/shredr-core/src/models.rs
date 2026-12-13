use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    Safe,
    Caution,
    Blocked,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanableArtifact {
    pub diagnostics: Diagnostics,
    #[serde(skip)]
    pub metadata_stamp: u64,
    pub relative_path: String,
    pub ecosystem: String,
    pub logical_bytes: u64,
    pub risk: Risk,
    pub reason: String,
    pub restore: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectItem {
    pub revision: String,
    pub workspace_members: Vec<String>,
    pub path: String,
    pub ecosystems: Vec<String>,
    pub last_source_edit: Option<DateTime<Utc>>,
    pub days_inactive: Option<i64>,
    pub staleness: &'static str,
    pub artifacts: Vec<CleanableArtifact>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub reused_artifacts: u64,
    pub duration_ms: f64,
    pub files_per_second: f64,
    pub schema_version: u8,
    pub scan_id: String,
    pub status: &'static str,
    pub files_scanned: u64,
    pub directories_scanned: u64,
    pub safe_bytes: u64,
    pub caution_bytes: u64,
    pub stale_projects: usize,
    pub projects: Vec<ProjectItem>,
    pub warnings: Vec<String>,
}
#[derive(Default, Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub observed: Vec<String>,
    pub unverified: Vec<String>,
    pub issue_count: u64,
    pub examples: Vec<String>,
}
impl Diagnostics {
    pub(crate) fn example(&mut self, path: String) {
        self.issue_count += 1;
        self.examples.push(path);
        self.examples.sort_unstable();
        self.examples.truncate(3);
    }
    pub(crate) fn merge_paths(&mut self, child: Self) {
        self.issue_count += child.issue_count;
        self.examples.extend(child.examples);
        self.examples.sort_unstable();
        self.examples.truncate(3);
    }
    pub(crate) fn check(&mut self, ok: bool, pass: &str, fail: &str) -> bool {
        if ok {
            self.observed.push(pass.into())
        } else {
            self.unverified.push(fail.into())
        }
        ok
    }
}
