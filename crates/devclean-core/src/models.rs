use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    Safe,
    Caution,
    Blocked,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanableArtifact {
    pub relative_path: String,
    pub ecosystem: String,
    pub logical_bytes: u64,
    pub risk: Risk,
    pub reason: String,
    pub restore: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectItem {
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
