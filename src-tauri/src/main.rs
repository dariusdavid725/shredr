#![windows_subsystem = "windows"]
mod cleanup;
mod preview;
#[cfg(windows)]
mod recycle;
use cleanup::clean;
use shredr_core::{ProjectItem, ScanCache, ScanOptions, ScanReport, scan_live};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{State, ipc::Channel};

#[derive(Default)]
struct Session {
    cache: Arc<ScanCache>,
    running: Mutex<Option<(String, Arc<AtomicBool>)>>,
    report: Mutex<Option<(PathBuf, Arc<ScanReport>)>>,
    operation: tauri::async_runtime::Mutex<()>,
}

#[tauri::command]
async fn select_folder() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .pick_folder()
        .await?
        .path()
        .to_str()
        .map(String::from)
}

#[tauri::command]
fn cancel_scan(session: State<'_, Session>, request_id: String) {
    if let Some((id, flag)) = session.running.lock().unwrap().as_ref()
        && id == &request_id
    {
        flag.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    request_id: String,
    count: u64,
    projects: Vec<ProjectItem>,
}

#[tauri::command]
async fn start_scan(
    app: tauri::AppHandle,
    request_id: String,
    full: bool,
    session: State<'_, Session>,
    root: String,
    stale_days: u32,
    progress: Channel<Progress>,
) -> Result<Arc<ScanReport>, String> {
    let _guard = session
        .operation
        .try_lock()
        .map_err(|_| "Another operation is running")?;
    let path = PathBuf::from(&root);
    if !path.is_absolute() {
        return Err("Choose an absolute folder path".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = session.running.lock().unwrap();
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some((request_id.clone(), cancel.clone()));
    }
    let cache = session.cache.clone();
    if full
        || session
            .report
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|(last, _)| last != &path)
    {
        cache.clear();
    }
    let file = preview::location(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[derive(Default)]
        struct Pending {
            last: Option<Instant>,
            count: u64,
            projects: Vec<ProjectItem>,
            first_sent: bool,
        }
        let pending = Mutex::new(Pending::default());
        let emit = |count: u64, project: Option<&ProjectItem>, flush: bool| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let mut batch = pending.lock().unwrap();
            batch.count = batch.count.max(count);
            if let Some(p) = project {
                batch.projects.push(p.clone())
            }
            let first = !batch.first_sent && !batch.projects.is_empty();
            if flush && batch.projects.is_empty() {
                return;
            }
            if !flush
                && !first
                && batch.projects.len() < 128
                && batch
                    .last
                    .is_some_and(|last| last.elapsed() < Duration::from_millis(80))
            {
                return;
            }
            batch.first_sent |= first;
            batch.last = Some(Instant::now());
            let _ = progress.send(Progress {
                request_id: request_id.clone(),
                count: batch.count,
                projects: std::mem::take(&mut batch.projects),
            });
        };
        let mut report = scan_live(
            &path,
            ScanOptions {
                cancel: &cancel,
                stale_days,
                progress: &|count| emit(count, None, false),
            },
            &cache,
            &|p| emit(0, Some(p), false),
        )?;
        emit(report.directories_scanned, None, true);
        if cancel.load(Ordering::Relaxed) {
            report.status = "cancelled"
        }
        let staged = if report.status != "cancelled" {
            file.and_then(|path_on_disk| {
                preview::prepare(&path_on_disk, &path, stale_days, &report, || {
                    cancel.load(Ordering::Relaxed)
                })
            })
        } else {
            None
        };
        Ok::<_, std::io::Error>((report, staged))
    })
    .await;
    let mut active = session.running.lock().unwrap();
    let cancelled = active
        .take()
        .is_some_and(|(_, flag)| flag.load(Ordering::Relaxed));
    let (mut report, staged) = result
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    if cancelled {
        report.status = "cancelled"
    }
    if report.status == "cancelled" {
        session.cache.clear()
    }
    let report = Arc::new(report);
    if report.status != "cancelled" {
        if let Some(preview) = staged {
            let _ = preview.commit();
        }
        *session.report.lock().unwrap() = Some((root.into(), report.clone()))
    }
    Ok(report)
}

#[tauri::command]
async fn export_plan(plan: String) -> Result<bool, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_file_name("shredr-plan.json")
        .add_filter("JSON", &["json"])
        .save_file()
        .await
    else {
        return Ok(false);
    };
    let path = file.path().to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Write;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err("Choose a filename ending in .json".to_owned());
        }
        let mut output = std::fs::File::create_new(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "Choose a new filename to avoid overwriting existing files.".to_owned()
            } else {
                e.to_string()
            }
        })?;
        output
            .write_all(plan.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn main() {
    tauri::Builder::default()
        .manage(Session::default())
        .invoke_handler(tauri::generate_handler![
            select_folder,
            preview::load_preview,
            clean,
            export_plan,
            start_scan,
            cancel_scan
        ])
        .run(tauri::generate_context!())
        .expect("Shredr desktop runtime failed");
}
