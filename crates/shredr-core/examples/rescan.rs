//! Run with cargo run --release -p shredr-core --example rescan -- <stable directory>
use shredr_core::{ScanCache, ScanOptions, ScanReport, scan, scan_live};
use std::path::PathBuf;

fn snapshot(report: &ScanReport) -> serde_json::Value {
    let mut json = serde_json::to_value(report).unwrap();
    for field in ["durationMs", "filesPerSecond", "scanId", "reusedArtifacts"] {
        json.as_object_mut().unwrap().remove(field);
    }
    json
}

fn main() -> std::io::Result<()> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .expect("Pass a stable directory outside the build tree"),
    );
    let cache = ScanCache::default();
    let cancel = false.into();
    let opts = || ScanOptions {
        cancel: &cancel,
        stale_days: 90,
        progress: &|_| {},
    };
    let baseline = scan(&root, opts())?;
    assert_eq!(baseline.status, "complete");
    let reference = snapshot(&baseline);
    let mut times = [Vec::new(), Vec::new()];
    let mut reused = 0;
    for round in 0..=30 {
        for offset in 0..2 {
            let mode = (round + offset) % 2;
            let report = if mode == 0 {
                scan(&root, opts())?
            } else {
                scan_live(&root, opts(), &cache, &|_| {})?
            };
            assert!(
                snapshot(&report) == reference,
                "Report changed. Retry with a stable fixture."
            );
            if round > 0 {
                times[mode].push(report.duration_ms);
                reused += report.reused_artifacts;
            }
        }
    }
    println!(
        "{} files, {} directories, {} reused artifact measurements in 30 rescans",
        baseline.files_scanned, baseline.directories_scanned, reused
    );
    for (name, mut sample) in ["full", "incremental"].into_iter().zip(times) {
        sample.sort_by(f64::total_cmp);
        println!(
            "{name}: median {:.3} ms, p95 {:.3} ms",
            (sample[14] + sample[15]) / 2.,
            sample[28]
        );
    }
    Ok(())
}
