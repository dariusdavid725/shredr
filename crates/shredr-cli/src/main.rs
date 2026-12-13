use clap::{Parser, ValueEnum};
use shredr_core::{ScanOptions, scan};
use std::{
    io::IsTerminal,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, ValueEnum)]
enum Format {
    Text,
    Json,
}

#[derive(Parser)]
#[command(version, about = "Read-only developer storage radar")]
enum Cli {
    /// Inspect a directory without modifying it
    Scan {
        root: PathBuf,
        #[arg(long, default_value_t = 90)]
        stale_days: u32,
        #[arg(long, value_enum, default_value = "text")]
        format: Format,
    },
}
fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KB", "MB", "GB", "TB", "PB", "EB"] {
        if value < 1000. {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{value:.2} {unit}")
            };
        }
        value /= 1000.;
    }
    unreachable!()
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Cli::Scan {
        root,
        stale_days,
        format,
    } = Cli::parse();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed))?;
    let progress = |n| {
        if std::io::stderr().is_terminal() {
            eprint!("\r{n} directories visited...")
        }
    };
    let report = scan(
        &root,
        ScanOptions {
            cancel: &cancel,
            stale_days,
            progress: &progress,
        },
    )?;
    if std::io::stderr().is_terminal() {
        eprintln!()
    }
    match format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&report)?),
        Format::Text => {
            for p in &report.projects {
                println!(
                    "{} [{}] {} | last source edit: {}",
                    p.path,
                    p.ecosystems.join(", "),
                    p.staleness,
                    p.last_source_edit
                        .map(|t| t.to_rfc3339())
                        .unwrap_or_else(|| "unknown".into())
                );
                for member in &p.workspace_members {
                    println!("  member: {member}")
                }
                for a in &p.artifacts {
                    println!(
                        "  {} | {} | {:?}: {} | {}",
                        a.relative_path,
                        size(a.logical_bytes),
                        a.risk,
                        a.reason,
                        a.restore
                    );
                    let d = &a.diagnostics;
                    for fact in &d.observed {
                        println!("    Observed: {fact}")
                    }
                    for gap in &d.unverified {
                        println!("    Unverified: {gap}")
                    }
                    if d.issue_count > 0 {
                        println!(
                            "    {} path findings, examples: {}",
                            d.issue_count,
                            d.examples.join(", ")
                        )
                    }
                }
            }
            for w in &report.warnings {
                eprintln!("Warning: {w}")
            }
            println!(
                "{} | {} projects ({} stale) | {} files | {} directories | {:.1} ms | {:.0} files/s\nLogical size: {} safe, {} caution, {} blocked",
                report.status,
                report.projects.len(),
                report.stale_projects,
                report.files_scanned,
                report.directories_scanned,
                report.duration_ms,
                report.files_per_second,
                size(report.safe_bytes),
                size(report.caution_bytes),
                size(
                    report
                        .projects
                        .iter()
                        .flat_map(|p| &p.artifacts)
                        .filter(|a| a.risk == shredr_core::Risk::Blocked)
                        .map(|a| a.logical_bytes)
                        .sum()
                )
            )
        }
    }
    if report.status == "cancelled" {
        std::process::exit(130)
    }
    Ok(())
}

#[test]
fn decimal_sizes() {
    assert_eq!(size(999), "999 B");
    assert_eq!(size(1000), "1.00 KB");
    assert_eq!(size(448451605), "448.45 MB");
    assert_eq!(size(1234567890), "1.23 GB");
}
